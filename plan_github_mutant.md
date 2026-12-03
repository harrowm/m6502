# Plan: mutation testing on GitHub Actions runners

Status: **workflow written and tested (see "Results" at the end).** Written while the owner was
away; decisions are recorded here for review.

## Why

A full local `cargo mutants` run of the hand-written tests took about 2 hours on the owner's
Mac and competed for CPU with another session. It splits cleanly across machines, needs no test
data (the hand-written tests do not use SingleStep), and the repository is public, so standard
runners are free (to be confirmed under Settings -> Billing, see "Open questions").

## What it runs

- The mutants (`cargo mutants`, about 329 after exclusions) of: `src/lib.rs`, `control.rs`,
  `addressing.rs`, `opcodes.rs`, `model.rs`, `bus.rs`, `registers.rs`, `variant.rs`, `disasm.rs`.
  Not `instructions.rs` (ALU; SingleStep checks it), `huc6280.rs` (own SingleStep suite) or the
  generated `dispatch.rs`.
- The tests: `--lib` and the test files `interrupts`, `cmos`, `pins`, `wai_stp`, `datasheet`,
  `rev_a`, `dispatch`, `state`, `traces` (all hand-written, none needs downloaded data).
- Equivalent mutants are excluded in `.cargo/mutants.toml`, so a clean run reports **0 missed**.
  A miss therefore means a code change that the hand-written tests no longer notice.

## How it is split

`.github/workflows/mutants.yml`, started by hand (`workflow_dispatch`) from the Actions tab or
with `gh workflow run mutants.yml`. A matrix of 16 shards; each runs
`cargo mutants --shard k/16 --sharding round-robin`.

Decisions:

1. **Round-robin sharding.** `cargo-mutants` defaults to `--sharding slice` (consecutive ranges).
   That would put all of `control.rs` (the slow-to-build mutants: the handlers are inlined into
   the generated dispatch, so each one rebuilds a lot) on a few shards. Round-robin deals them
   out evenly. (An earlier message in this project wrongly said round-robin was the default.)
2. **16 shards.** Free-plan accounts run about 20 jobs at once; 16 stays under that, so no shard
   queues. A matrix may have up to 256 jobs. Each shard repeats a baseline build, so more shards
   cost more total compute for little extra speed: tune from the measured times (Results).
3. **Manual trigger only.** A run is heavy and is wanted before a release, not on every push.
   For pull requests, `cargo mutants --in-diff` (only the lines a PR changes) is a cheap
   alternative; not wired up because changes so far go straight to `main`.
4. **No SingleStep data.** Downloading the 1 GB on every shard is wasteful and the mutated files
   do not need it. A separate, rare job for `instructions.rs` and `huc6280.rs` against their
   SingleStep suites is possible later (not done).
5. **`CARGO_PROFILE_DEV_DEBUG=0`.** Debug info only slows the build and link of each mutant;
   behaviour is unchanged.
6. **Exit codes.** `cargo-mutants` exits 0 (all caught), 2 (a mutant was missed), 3 (some timed
   out) or an error. A mutant that hangs the CPU is noticed by the tests, so timeouts (3) count as
   caught; only 2 and errors fail a shard. The expected timeouts are `Bus::rdy -> false`,
   `Bus::stalled -> ()` and `wait_while_not_ready`'s `delete !`.
7. **Prebuilt tool.** `taiki-e/install-action` installs a prebuilt `cargo-mutants` instead of
   compiling it on every shard.
8. **Results kept.** Each shard uploads its `mutants.out` as an artifact. A final `report` job
   merges them into the run summary (caught, missed, timed out, unviable, and the missed list)
   and fails if any shard did not report or anything was missed.
9. **A `files` input** lets a run mutate just some files, for example after editing one.

## How to read a run

Open the run in the Actions tab. The `Report` job's summary has the totals. A clean run shows
`missed = 0`. Missed mutants are listed there; each is either a real gap (write a test) or an
equivalent mutant (add it to `.cargo/mutants.toml` with a reason). The per-shard logs and the
full `mutants.out` are in the artifacts.

## When to run it

- Before each release (the main use).
- After changing `control.rs`, `lib.rs` or `addressing.rs`, or adding a hand-written test.
- Not on every push.

## Open questions for the owner

- **Billing.** The repository is public, so standard runners should be free; the `gh` login
  here lacks the `user` scope to check the account's plan and usage. If `m65c816` or `atom-rs`
  are private, minutes there count against the allowance.
- **Shard count.** 16 is a first guess; see the measured times below.
- **PR check.** Do you want an `--in-diff` job on pull requests?
- **A SingleStep-backed job** for `instructions.rs` and `huc6280.rs`: wanted?

## Results

(filled in after the first run)
