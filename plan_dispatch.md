# Plan: generated opcode dispatch (speed-up experiment)

Status: **proposal for review, nothing implemented.** Origin: the m65c816 session replaced its
runtime `match mnemonic` with a generated 256-arm `match opcode` and measured 1.65x. This plan
asks whether m6502 gets a worthwhile share of that. Only the dispatch topic of the other
session's review is covered here (the start of the paste was cut off, so this is based on its
tail plus a read of both code bases).

## 1. How m6502 dispatches today

`Cpu::execute_next_instruction` (src/lib.rs:282):

1. `fetch_opcode`
2. `V::decode(opcode)` is a lookup into a 256-entry `(Mnemonic, Mode)` table (`OPCODES`,
   `WDC_OPCODES`, `ROCKWELL_OPCODES`, `SYNERTEK_OPCODES`; the HuC6280 has its own path and is
   left alone).
3. `changes_i_late = matches!(mnemonic, CLI | SEI | PLP)`.
4. `execute(mnemonic, mode)`: a first `match mnemonic` for the special cases, then
   `match mode` to reach `register_op` or `memory_op`. Those do a second `match` on the mnemonic
   (`access()`, ALU op, ...) with `mnemonic`/`mode` as run-time values.

So each instruction pays for a table load plus two or three data-dependent branches or jump
tables (mnemonic, mode, mnemonic again) before its first bus cycle. None of that is known to
the compiler, because the values come from memory.

## 2. What m65c816 did (reference: `~/m65C816/scripts/gen_dispatch.py`, `src/dispatch.rs`)

- A script reads the opcode table and writes `src/dispatch.rs`: one `match opcode` with 256 arms,
  each a call such as `self.read_op(bus, Mnemonic::ORA, Mode::Direct)` with **literal** arguments.
- The handlers (`read_op`, `write_op`, `modify_op`, `register_op`, `stack_op`, ...) are
  `#[inline(always)]`, so after inlining the compiler constant-folds their internal matches:
  one specialised copy of the code per opcode, and no mnemonic/mode decoding at run time.
- `changes_i_late` becomes a test on the opcode byte (`0x58 | 0x78 | 0x28 ...`).
- It tried branchless tricks and fat LTO; neither helped. Result 1.65x.

## 3. Expectation for m6502

Smaller win than 1.65x is likely: m6502's handlers are lighter than the 65816's (no M/X width
logic), and the CPU is already `Cpu<V>`-monomorphised. The other session's go/no-go bar is
**>= 1.3x** (clearly above noise); I'd keep that bar, applied to the bench's mixed program.
If the gain is under it, we drop the branch, with no loss.

Baseline taken today (quiet-ish Mac, `bench --chip 65c02 --lines --runs 3`): **536 M
cycles/s**. CLAUDE.md quotes 1,000-1,400 M on a quiet machine, so this number is noisy. Step 0
below must be re-measured properly before comparing.

## 4. Design

### 4.1 One generated function per table, selected by the variant

- New `src/dispatch.rs`, GENERATED, with `execute_nmos`, `execute_wdc`, `execute_rockwell`,
  `execute_synertek`. Each is `fn execute_X<V: Variant>(cpu: &mut Cpu<V>, bus: &mut impl Bus,
  opcode: u8)` containing the 256-arm match for that table.
- `Variant` gets a hidden method `fn execute_opcode(cpu: &mut Cpu<Self>, bus: &mut impl Bus,
  opcode: u8)`, replacing `decode` for execution. Each variant forwards to the function for the
  table it uses today (so Rockwell65C02 and Mos65SC02/Synertek share exactly as the tables do).
  The trait is sealed, so this is not a breaking change.
- `decode` stays: the disassembler (src/disasm.rs:48) and the HuC6280 (src/huc6280.rs:32) still
  use it.
- Because the arms are generic over `V`, `V::CMOS` etc. remain compile-time constants inside
  each arm, so the chip-specific branches fold away too (a free extra over today).
- Which variant uses which table must be copied from variant.rs, not assumed.

### 4.2 Binary size and `AnyCpu`

- A fixed `Cpu<Nmos>` only instantiates its own table's function; the linker drops the rest
  (the dispatch functions are reachable only through the chosen variant's trait method).
- `AnyCpu` instantiates every variant, so it pays for all four tables' worth of specialised
  code. Variants sharing a table share the *source*, but each `Cpu<V>` still gets its own
  monomorphised copy because the function is generic over `V`. Accept that, but **measure** it
  (section 6). If it is big, the fallback is to keep `AnyCpu` on the old table path (a cargo
  feature `fast-dispatch`, default on, off for size-sensitive embedded use).

### 4.3 Generator

- `scripts/gen_dispatch.py` as in m65c816, for consistency. It must rebuild the four tables:
  parse `OPCODES` and `WDC_OPCODES` from opcodes.rs, and re-implement `without()` (the NOP
  substitutions at $CB/$DB and the $x7/$xF columns) in Python. That duplication is the main
  fragility, so add a CI check (see 5) that the committed file equals the regenerated one.
- Alternative that avoids the duplication: a `#[ignore]`d Rust test (or `examples/`) that prints
  the dispatch from the real const tables via a `#[doc(hidden)] pub` accessor. Slightly more
  plumbing, no second copy of `without()`. **Decision for the owner:** Python (matches the
  816 crate) or Rust (single source of truth). I lean Rust.
- The arm for each (mnemonic, mode) mirrors `execute()` today:
  - branches, `BRA` -> `branch`; `BBR/BBS(bit)` -> `branch_on_bit`; `RMB/SMB(bit)` ->
    `modify_bit`; `WAI`, `STP`, `NOP1`, `NOP3`, `NOP3Short`, `BRK`, `JSR`, `RTS`, `RTI`, `JMP`,
    `JAM`;
  - stack mnemonics -> `stack_op`;
  - Implied/Accumulator -> `register_op`; everything else -> `memory_op`.
  - The generator should fail loudly on any mnemonic it has no rule for (the enum is
    `#[non_exhaustive]`).
- The `BBR(bit)`-style mnemonics carry the bit as data; the generator emits the literal.

### 4.4 Handlers

- Mark `register_op`, `memory_op`, `stack_op`, `branch`, `operand` (addressing.rs) and the small
  helpers they call `#[inline(always)]`.
- Leave large, rare paths `#[inline(never)]` or plain: `brk`, `enter_interrupt`, `wait`, `stop`,
  `jam`, `rti`, decimal ADC/SBC bodies if they bloat the arms. Keep the poll-before-last-cycle
  structure untouched.
- `execute_next_instruction` becomes: fetch opcode, `changes_i_late = matches!(opcode, 0x58 |
  0x78 | 0x28)`, `V::execute_opcode(...)`, same `irq_disable_at_poll` logic. The generator
  asserts that on all four tables those three opcodes are exactly CLI/SEI/PLP and nothing else
  decodes to those mnemonics, so the opcode test equals the mnemonic test.

## 5. Safety net (behaviour must be bit-for-bit identical)

No timing logic changes, only how the handler is reached, so the existing suites are the
oracle: SingleStep (all chips, ~17.9M cases), Dormann, `tests/interrupts.rs` (including the
"every opcode polls" sweep), NES ROMs, Tom Seddon, perfect6502. Also:

- `cargo clippy --all-targets --all-features -- -D warnings`
- no_std build: `cargo build --no-default-features --target thumbv7em-none-eabi`
- coverage floor (`scripts/check_coverage.sh`, floor 95): generated code adds many lines; make
  sure the floor does not drop, or exclude `src/dispatch.rs` from the measure if it does.
- CI step: run the generator and `git diff --exit-code src/dispatch.rs`.
- Add a small test that, for every variant and opcode, the generated dispatch reaches the same
  handler as `decode` would. Cheapest: the generator also emits the expected `(mnemonic, mode)`
  per arm as a comment, and the drift check covers it.

## 6. Steps and measurements

0. **Baseline.** On a quiet machine: `cargo run --release --example bench -- --chip <c> --lines
   --runs 12` for nmos, 65c02 and 2a03 (also without `--lines`). Record the numbers, the
   `thumbv7em` release `.text` size of a `Cpu<Nmos>` example, and the size of a host binary using
   `AnyCpu`. Record the git SHA.
1. Branch `fast-dispatch`. Add the generator and `src/dispatch.rs`, the `Variant` hook, and the
   `#[inline(always)]` attributes. Run the full test suite.
2. Re-run the step 0 measurements. Report speed ratio per chip and size deltas (fixed `Cpu<V>`
   and `AnyCpu`).
3. Try the cheap variants if the gain is marginal: more/less `inline(always)`; moving the
   `irq_disable_at_poll` handling into the arms. Stop after two tries.
4. Decision: keep if >= 1.3x on the mixed bench and size growth is acceptable (suggest: fixed
   `Cpu<V>` <= +20 % `.text`; `AnyCpu` growth stated but not a blocker, with the feature-flag
   fallback in 4.2 if it is large). Otherwise delete the branch.
5. If kept: update CLAUDE.md (Speed note, the regenerate command, "a new opcode needs the
   generator re-run"), the bench figures, and note it in the changelog/version notes. Releasing
   is the owner's call, as usual.

## 7. Risks

- **Code size / I-cache:** 256 specialised arms per variant. Could even be slower on small
  caches; the bench will show it, and the embedded size check covers the flash cost.
- **Generated file in git:** about 270 near-identical lines per table (1,000+ lines in total).
  Mitigated by the drift check and a "GENERATED" header.
- **Generator drift from `without()`** if tables change (see 4.3).
- **Compile time:** more monomorphised code per `Cpu<V>`; check `cargo build --release` and
  test build times do not grow noticeably.
- **Cycle-timing regressions:** unlikely since handlers are unchanged, and the test suite is
  exhaustive for timing. A new instruction path still needs a `*_last` cycle.

## 8. Questions for the owner

1. Python generator (like m65c816) or Rust (no duplicated `without()`)? I lean Rust.
2. Is a 1.3x bar right for you, given m6502's handlers are lighter?
3. If `AnyCpu` grows a lot, is a `fast-dispatch` feature (default on) acceptable?
4. Should the HuC6280 be left out entirely? I assume yes: its own timing code, and it is not in
   the other crate's scope.
