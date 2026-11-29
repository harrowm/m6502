//! How fast is the core? Runs a small program that uses most addressing modes,
//! branches, calls and a read-modify-write, for 200 million emulated cycles on
//! each chip, and says how many times faster than the real chip that is.
//!
//! ```text
//! cargo run --release -p m6502 --example bench
//! ```
//!
//! Each chip is run three times and the fastest run is reported, to leave out
//! the noise of a busy machine.
//!
//! Only the CPU is measured: the bus is plain RAM, so a real machine, which has
//! to do its video, sound and timers on every cycle, will be slower.

use std::time::Instant;

use m6502::{Bus, Cpu, Mos6510, Nmos, RamBus, Ricoh2A03, Variant, Wdc65C02};

const CYCLES: u64 = 200_000_000;
const RUNS: usize = 3;

/// The program, at $0200. It never stops.
///
/// ```text
///         LDX #$00
/// loop:   LDA $10,X        ; zero page indexed
///         ADC #$01         ; immediate
///         STA $0300,X      ; absolute indexed (store)
///         EOR ($20),Y      ; indirect indexed
///         INC $30          ; read-modify-write
///         INX
///         BNE loop         ; a taken branch 255 times in 256
///         JSR sub          ; a call...
///         JMP loop
/// sub:    DEY
///         RTS              ; ...and a return
/// ```
const PROGRAM: [u8; 25] = [
    0xA2, 0x00, // LDX #$00
    0xB5, 0x10, // loop: LDA $10,X
    0x69, 0x01, // ADC #$01
    0x9D, 0x00, 0x03, // STA $0300,X
    0x51, 0x20, // EOR ($20),Y
    0xE6, 0x30, // INC $30
    0xE8, // INX
    0xD0, 0xF2, // BNE loop
    0x20, 0x16, 0x02, // JSR sub
    0x4C, 0x02, 0x02, // JMP loop
    0x88, // sub: DEY
    0x60, // RTS
    0xEA, // (padding)
];

/// Million emulated cycles a second, from one run of `CYCLES` cycles.
fn one_run<V: Variant>() -> f64 {
    let mut bus = RamBus::new();
    bus.memory[0x0200..0x0200 + PROGRAM.len()].copy_from_slice(&PROGRAM);
    bus.write(0xFFFC, 0x00);
    bus.write(0xFFFD, 0x02);
    let mut cpu = Cpu::<V>::default();
    cpu.reset(&mut bus);

    let start = Instant::now();
    while cpu.cycles < CYCLES {
        cpu.step(&mut bus);
    }
    cpu.cycles as f64 / start.elapsed().as_secs_f64() / 1e6
}

fn run<V: Variant>(name: &str) {
    let megahertz = (0..RUNS).map(|_| one_run::<V>()).fold(0.0, f64::max);
    println!(
        "{name:<12} {megahertz:6.0} million cycles a second: {:5.0}x a 1 MHz chip, {:5.0}x a 2 MHz one",
        megahertz,
        megahertz / 2.0
    );
}

fn main() {
    println!(
        "{CYCLES} cycles of a mixed program on each chip, best of {RUNS} (RAM only, no devices):"
    );
    run::<Nmos>("NMOS 6502");
    run::<Mos6510>("6510");
    run::<Ricoh2A03>("Ricoh 2A03");
    run::<Wdc65C02>("WDC 65C02");
}
