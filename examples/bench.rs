//! How fast is the core? Runs a small program that uses most addressing modes,
//! branches, calls and a read-modify-write, for 200 million emulated cycles on
//! each chip, and says how many times faster than the real chip that is.
//!
//! ```text
//! cargo run --release --example bench
//! cargo run --release --example bench -- --chip 65c02 --lines --runs 10
//! ```
//!
//! Options: `--chip nmos|6510|2a03|65c02` (default: all four), `--lines` (a bus
//! whose IRQ and NMI lines are real fields, so the interrupt checks cannot be
//! optimised away: closer to a real machine), `--runs N` (default 3). One chip
//! with many runs makes a good target for a profiler (see the notes in
//! `CLAUDE.md`).
//!
//! Each chip is run three times and the fastest run is reported, to leave out
//! the noise of a busy machine.
//!
//! Only the CPU is measured: the bus is plain RAM (or RAM and two interrupt
//! lines), so a real machine, which has to do its video, sound and timers on
//! every cycle, will be slower.

use std::time::Instant;

use m6502::{Bus, Cpu, Mos6510, Nmos, RamBus, Ricoh2A03, Variant, Wdc65C02};

const CYCLES: u64 = 200_000_000;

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

/// What the benchmark needs of a bus.
trait BenchBus: Bus {
    fn new() -> Self;
    fn ram(&mut self) -> &mut RamBus;
}

/// Plain RAM: the default interrupt methods, which the compiler can remove.
struct Plain(RamBus);

impl Bus for Plain {
    fn read(&mut self, addr: u16) -> u8 {
        self.0.read(addr)
    }
    fn write(&mut self, addr: u16, value: u8) {
        self.0.write(addr, value)
    }
}

impl BenchBus for Plain {
    fn new() -> Self {
        Plain(RamBus::new())
    }
    fn ram(&mut self) -> &mut RamBus {
        &mut self.0
    }
}

/// RAM with IRQ and NMI lines that are real fields, so nothing about them can
/// be optimised away.
struct WithLines {
    ram: RamBus,
    irq: bool,
    nmi: bool,
}

impl Bus for WithLines {
    fn read(&mut self, addr: u16) -> u8 {
        self.ram.read(addr)
    }
    fn write(&mut self, addr: u16, value: u8) {
        self.ram.write(addr, value)
    }
    fn irq_asserted(&mut self) -> bool {
        std::hint::black_box(self.irq)
    }
    fn take_nmi_edge(&mut self) -> bool {
        std::mem::take(&mut self.nmi)
    }
}

impl BenchBus for WithLines {
    fn new() -> Self {
        WithLines {
            ram: RamBus::new(),
            irq: false,
            nmi: false,
        }
    }
    fn ram(&mut self) -> &mut RamBus {
        &mut self.ram
    }
}

/// Million emulated cycles a second, from one run of `CYCLES` cycles.
fn one_run<V: Variant, B: BenchBus>() -> f64 {
    let mut bus = B::new();
    bus.ram().memory[0x0200..0x0200 + PROGRAM.len()].copy_from_slice(&PROGRAM);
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

fn run<V: Variant, B: BenchBus>(name: &str, runs: usize) {
    let megahertz = (0..runs).map(|_| one_run::<V, B>()).fold(0.0, f64::max);
    println!(
        "{name:<12} {megahertz:6.0} million cycles a second: {:5.0}x a 1 MHz chip, {:5.0}x a 2 MHz one",
        megahertz,
        megahertz / 2.0
    );
}

fn run_chips<B: BenchBus>(chip: &str, runs: usize) {
    let all = chip == "all";
    if all || chip == "nmos" {
        run::<Nmos, B>("NMOS 6502", runs);
    }
    if all || chip == "6510" {
        run::<Mos6510, B>("6510", runs);
    }
    if all || chip == "2a03" {
        run::<Ricoh2A03, B>("Ricoh 2A03", runs);
    }
    if all || chip == "65c02" {
        run::<Wdc65C02, B>("WDC 65C02", runs);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1))
    };
    let chip = value("--chip").map_or("all".to_string(), |c| c.to_lowercase());
    let runs: usize = value("--runs").map_or(3, |r| r.parse().expect("--runs needs a number"));
    let lines = args.iter().any(|a| a == "--lines");
    println!(
        "{CYCLES} cycles of a mixed program on each chip, best of {runs} ({}):",
        if lines {
            "RAM and IRQ/NMI lines, no other devices"
        } else {
            "RAM only, no devices"
        }
    );
    if lines {
        run_chips::<WithLines>(&chip, runs);
    } else {
        run_chips::<Plain>(&chip, runs);
    }
}
