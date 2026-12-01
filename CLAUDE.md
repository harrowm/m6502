# m6502: notes for Claude

Cycle-accurate 6502-family CPU core in Rust, `no_std` (+alloc), no `unsafe`, optional `serde`.
Licence MIT OR Apache-2.0 (MIT is the one GPL-2.0-only users such as atom-rs rely on).
GitHub: harrowm/m6502. crates.io: `m6502` (0.3.0 published; 0.4.0 adds the HuC6280). Used by `~/atom-rs`; intended for
a future Acorn Electron emulator and a BBC emulator.

## Design

- `Cpu<V: Variant = Nmos>`; sealed `Variant` marker types: Nmos, NmosRevA, Mos6510,
  Ricoh2A03, Huc6280, Wdc65C02, Rockwell65C02, Synertek65C02, Mos65SC02. `Model` enum + `AnyCpu` for run-time
  choice (`new` panics / `try_new` returns Err for chips not here: Wdc65C816/Wdc65C802, which
  are meant for a separate `m65C816` crate).
- `Bus` trait: each `read`/`write` is exactly one clock cycle (so the machine ticks inside it).
  Optional pins with do-nothing defaults: `read_opcode` (SYNC), `rdy`/`stalled` (RDY), `take_so_edge` (SO),
  plus `irq_asserted`, `take_nmi_edge`.
- Pin decisions: SYNC only on opcode fetches; NMOS waits on RDY only before reads, 65C02 also
  before writes; reset ignores RDY; stalled cycles count as clock cycles and the default
  `stalled` repeats the read (so time still advances).
- Interrupts: each instruction polls IRQ/NMI once, just before its last bus cycle (the `*_last`
  helpers in lib.rs; branches poll before the operand fetch and again before the page-fix cycle),
  and `step` acts on that poll when the instruction ends. One handler instruction always runs
  after an entry; NMI hijacks BRK/IRQ if seen before the P push; an NMI edge during an NMI entry
  (up to the vector low byte) is lost. Applied to all chips (65C02 unverified). SingleStep does
  not test this; tests/interrupts.rs (incl. a "every opcode polls" sweep), the NES blargg ROMs
  (tests/nes_roms.rs, tests/nes/) and perfect6502 do. `Cpu::set_magic` sets the XAA/LXA constant
  (default $EE for SingleStep; the blargg ROMs want $FF). A new instruction path must end with a
  `*_last` bus cycle or the sweep test fails.
- tests/perfect6502.rs compares random programs + random IRQ/NMI with the visual6502 netlist
  simulation (needs `cc`; PERFECT_CASES/PERFECT_SEED/PERFECT_DEBUG/PERFECT_SWEEP env vars).
  NMI test pulses are >= 3 cycles: the chip loses 1-cycle pulses that arrive in cycles 5-6 of
  an interrupt entry, which the edge-only Bus API cannot express.
- Huc6280 (src/huc6280.rs) is its own instruction implementation (its timing differs for
  every instruction; internal cycles use no bus) built on the shared helpers; `V::HUC` routes
  to it. All its accesses go through `Cpu::mpr` to `Bus::read_physical/write_physical`; zero
  page/stack are logical $2000/$2100; vectors via the Variant consts and `Bus::irq_vector`.
  Tested by tests/huc6280.rs against SingleStepTests/huc6280 (Mesen-made, 640k cases).
  Quirks found from the data: V unchanged by decimal ADC/SBC; decimal SBC uses the NMOS
  algorithm; TSB/TRB set N and V; TMA ORs the selected MPRs; PLP/RTI clear B.
  No public datasheet exists. T flag, power-up, interrupt entry (pushes T as is, handler
  starts with T clear) follow Charles MacDonald's real-console notes (credited in the
  README; his file asks not to be republished or linked, so credit by name only). MAME and
  Mednafen cores agree on timings; they disagree with the data on TMA multi-bit (highest
  bit wins), TSB/TRB Z (new value) and CSH/CSL clearing T: we follow the Mesen data.
- Where the real chip and the WDC datasheet disagree, tests follow the chip (opcode 5C = 4
  cycles, INC/DEC abs,X = 7 cycles within page). 65SC02 shares the Synertek table/data.

## Commands

cargo is not on PATH in the Bash tool:
`export PATH="$HOME/.rustup/toolchains/stable-aarch64-apple-darwin/bin:$PATH"`.

```sh
./scripts/fetch_tests.sh                       # ~5.8 GB into ./testdata (git-ignored; already present on the owner's Mac); also builds tools/perfect_trace.c (needs `cc`)
REQUIRE_TEST_DATA=1 cargo test --all-features  # ~110 tests = ~17.9M SingleStep cases + Dormann, NES ROMs (nestest, blargg), Tom Seddon, perfect6502
cargo clippy --all-targets --all-features -- -D warnings
cargo build --no-default-features --target thumbv7em-none-eabi   # no_std check
cargo run --release --example bench -- --chip 65c02 --lines --runs 6   # options: --chip, --lines (real IRQ/NMI fields), --runs
scripts/profile.sh --chip 65c02 --lines --runs 12   # samply profile by source line (needs samply + `samply setup`; macOS)
cargo run --release --example bench            # ~1,000-1,400 M cycles/s on a quiet Apple Silicon Mac (0.2.0 is ~1-8% slower than 0.1.2 on a bus with real IRQ lines)
cargo llvm-cov --all-features --no-report && ./scripts/check_coverage.sh   # floor 95 (measures ~95.6)
```

The decimal tests (NMOS and 65C02) need `ca65` (`brew install cc65`); the perfect6502 comparison needs a C compiler. `CASE_COUNT_FILE=path` makes the
SingleStep suites append their case count (CI uses it for the badge).

## Releasing

Bump `version`, commit, push (CI must be green; CI commits badges to `main`, so
`git pull --rebase` first), `cargo publish`, then `git tag vX.Y.Z && git push origin vX.Y.Z`.
**Publishing cannot be undone: only publish when the owner asks.** The crates.io token is
saved in `~/.cargo/credentials.toml` (the owner should rotate it: it was pasted into a chat).
Log in with `echo TOKEN | cargo login` (cargo ignores a token given as an argument).
`gh` needs the `workflow` scope to push `.github/workflows` changes (already granted).

## Working agreements with the owner

- Commit/push/publish only when asked. Never send the owner's email to external services.
- End commits with `Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>`; use
  `git commit -F file` (backticks in `-m` are executed by the shell). They/them for people
  whose pronouns are unstated. Document decisions made while the owner is away.
