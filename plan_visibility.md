# Plan: making m6502 easier to find and trust

Status: **proposal for review, nothing changed.** Based on the pasted feedback, checked against
the current README (0.4.1), Cargo.toml and what we have measured.

## 1. Review of the feedback

| Suggestion | Verdict | Notes |
|---|---|---|
| A1 "At a glance" table under the title | **Agree, with changes** | The README already opens with six bullets, but each is a dense paragraph. A compact table would scan faster. Do not claim "the only Rust 6502 crate verified against..." unless we check the other crates first (see 3.1). Say what we do, not what others lack. |
| A2 keywords and description | **Agree** | `retro` and `cpu` are weak search terms; chip names are what people type. Details in 2.1. |
| A3 move the code example up | **Partly wrong** | "A first program" is already the first section after one bullet list, not after six paragraphs. The fix is to shorten the bullets, not to move code. |
| B4 reference emulator / WASM demo | **Agree, but we already have one** | `atom-rs` (Acorn Atom, uses this crate) is real proof and is barely mentioned. Link it prominently. A small in-repo demo is optional (2.3). |
| B5 put the benchmark number in the intro | **Agree, but use our numbers** | The reviewer's ">1.2 GHz" is higher than we measure now. See 2.2. |

## 2. Proposed changes

### 2.1 Crate metadata (Cargo.toml, the cheapest high-impact item)

- `keywords` (max 5): `6502`, `emulator`, `nes`, `65c02`, `huc6280`. (`no_std` is already a
  category, so `no_std` and `retro` can go.) Alternative: keep `retro`, drop `nes`. Your call.
- `description`: put the chip names and the proof in it, for example "Cycle-accurate no_std
  6502, 6510, 2A03, 65C02 and HuC6280 CPU core, tested against SingleStepTests and a
  transistor-level simulation". Keep it under the crates.io length limit.
- Also set the GitHub repository description and topics to the same terms (`6502`, `emulator`,
  `nes`, `pc-engine`, `rust`, `no-std`); that is what GitHub search uses.
- Needs a version bump to reach crates.io (a metadata-only 0.4.2), so batch it with 2.2 and 2.3.

### 2.2 README top

- Replace the six paragraph-bullets with a short intro (2 sentences) plus a "At a glance" table,
  one row each: accuracy (every bus access, dummy cycles included), chips, tests (17.9 million
  SingleStep cases plus Dormann, NES ROMs and perfect6502; the number comes from the badge, not
  a hand-written figure), interrupts (NMI hijacking, CLI/SEI/PLP delay), `no_std`/no `unsafe`,
  speed. The long prose stays lower down, where it already is.
- Speed row, using the figures we have measured (0.4.1, M4, best of many runs): "about 1,000 to
  1,100 million cycles a second, 1,000x a 1 MHz chip, on a plain RAM bus; about 900 million
  with real IRQ/NMI lines. A real machine's bus will be slower (atom-rs runs at about 200 MHz
  emulated)." Keep the caveat: hard numbers get quoted, and a bare figure invites a
  rebuttal. Do not use 1.2 GHz.
- Add a one-line "Used by" under the intro: atom-rs (link), and the future Electron/BBC
  emulators once they exist. Add a "See also" for the sister crate `m65c816` once it is linked
  from here (it is published).
- Move the three badges that matter (crates.io, docs.rs, CI) first; the test-count badge could
  say how many cases, not how many tests.

### 2.3 Proof of work (optional, bigger)

In order of value for effort:

1. **`examples/trace.rs`**: run a tiny program and print every bus cycle (address, value,
   read/write). This shows the main selling point (cycle-exact dummy reads) in one screen and
   is cheap. Link it from the README.
2. **A showcase of atom-rs** in the README: a screenshot or GIF of it running. Needs no new
   code from us.
3. **WASM playground** (type a program, see registers and the bus trace): the most shareable
   thing, but a separate small project to host and maintain. Only worth it if 1 and 2 do not
   bring any traffic. A runnable Apple-1/Wozmon demo would need a ROM, which has licensing
   questions; skip unless a freely licensed one is used.

### 2.4 Getting it seen (no code)

- Post (when the README is updated): r/rust and r/EmuDev, the 6502.org forum, the nesdev forum
  (the NES blargg results are a good hook), and a "Show HN" if the demo exists.
- Submit to "This Week in Rust" (a PR to its repository) and the `awesome-rust` / emulator
  lists, where the licence and category rules allow.
- Ask atom-rs to link here ("powered by m6502") and add the crate to its README's credits.
- A short CHANGELOG.md so release pages and crates.io show what each version added.
- docs.rs: check the crate-level docs (the `//!` in `lib.rs`) show the same table and a code
  sample, since many people land on docs.rs first.

## 3. Things to check before we publish claims

1. **Comparisons with other crates.** Before any wording like "unlike ...", read their READMEs
   and tests (mos6502, r6502 and others named in the feedback). If we compare, name features
   that are true and checkable ("SingleStepTests for every chip"), not absolutes.
2. **"Transistor-level verified"** is accurate only for the NMOS 6502 (perfect6502); say so.
   The 65C02 is checked by SingleStepTests, Dormann and the datasheet, and the HuC6280 by
   SingleStep data made by Mesen. Avoid blanket wording.
3. **The 2.5 million figure** is per chip; use it with that wording or use the total.
4. **Measurements** in the table should be re-run on a quiet machine before each release.

## 4. Suggested order

1. 2.1 and 2.2 together (metadata plus README top) as 0.4.2; small, testable, no code risk.
2. 2.3 item 1 (`examples/trace.rs`) and the atom-rs link.
3. 2.4 announcements once 0.4.2 is on crates.io (so the page people land on is the new one).
4. Reassess a WASM playground only after seeing what 1 to 3 achieved.

## 5. Questions for the owner

1. Keywords: drop `retro`/`no_std` for `nes`/`65c02`/`huc6280`?
2. Is a table the right format, or do you prefer a shorter bullet list?
3. Happy to name competing crates in the README, or keep to our own claims? (I recommend our
   own claims only.)
4. Are you willing to post to the forums yourself? I can draft the text.
5. Is a WASM playground something you want to host and maintain?
