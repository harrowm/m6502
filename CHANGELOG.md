# Changelog

## 0.4.2

- Crate description and keywords now name the chips (HuC6280, 2A03, 65C02) and the test suites.
- README: an at-a-glance table, and the benchmark figures.
- New `trace` example: prints every bus cycle of a few instructions, dummy cycles included.
- README: the BBC Master's 65C12 is now listed under `Mos65SC02` (it was wrongly under the WDC
  chip), and the 65C816 text links to the `m65c816` crate.
- New hand-written tests (`tests/state.rs`, `tests/traces.rs`), found by checking the tests with
  mutation testing (`cargo-mutants`). Every mutant the hand-written tests are meant to catch is
  now caught; the ones that cannot change behaviour are listed in `.cargo/mutants.toml`.

## 0.4.1

- Faster: each chip decodes opcodes through a generated 256-arm `match`, so the benchmark runs
  1.3 to 1.6 times faster. Behaviour and cycle timing are unchanged.

## 0.4.0

- The Hudson HuC6280 (PC Engine / TurboGrafx-16 / SuperGrafx).
- `Model::Wdc65C816` and `Model::Wdc65C802` exist as models that are refused (they live in the
  separate `m65c816` crate).

## 0.3.0

- The earliest NMOS 6502 revision (no working `ROR`).

## 0.2.1

- Two small speed-ups, bench options and a profiling script.

## 0.2.0

- Interrupts are polled once per instruction, just before its last cycle.

## 0.1.2, 0.1.1

- Early releases.
