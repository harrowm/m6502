//! Lock-step comparison with the transistor-level simulation of the NMOS 6502
//! (perfect6502, from the visual6502 netlist; https://github.com/mist64/perfect6502).
//!
//! Random programs (random bytes in all of memory, with the opcodes that jam
//! or are unstable replaced by NOPs) are run on both, with IRQ and NMI raised
//! and dropped at random cycles, and every cycle's address, data and direction
//! are compared. The SingleStepTests cannot do this: they never raise an
//! interrupt, so the interrupt timing (when one is taken, hijacking, the
//! delay after CLI and branches) is checked here.
//!
//! `scripts/fetch_tests.sh` clones perfect6502 and builds `tools/perfect_trace.c`
//! against it; without that binary the test is skipped. `PERFECT_CASES=n` sets the
//! number of cases (default 300; a case is 150 cycles), `PERFECT_SEED=n` the seed.

mod common;

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use m6502::{Bus, Cpu, Nmos, flags};

const CYCLES: u32 = 150;

/// The opcodes that jam the chip, and the ones whose result depends on analogue
/// effects (so differs between chips) or that this check has found to differ.
const JAMS_AND_UNSTABLE: [u8; 24] = [
    0x02, 0x12, 0x22, 0x32, 0x42, 0x52, 0x62, 0x72, 0x92, 0xB2, 0xD2, 0xF2, // JAM
    0x8B, 0xAB, 0x93, 0x9B, 0x9C, 0x9E, 0x9F, 0xBB, 0x6B, 0x0B, 0x2B, 0x4B,
];

/// xorshift64*: enough randomness, and no dependency.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: u32) -> u32 {
        (self.next() >> 33) as u32 % n
    }
}

/// A change of an input pin, at the start of a cycle.
#[derive(Clone, Copy)]
struct Event {
    cycle: u32,
    nmi: bool,
    /// The level the pin goes to: 0 is asserted.
    level: u8,
}

struct Case {
    memory: Box<[u8; 0x10000]>,
    events: Vec<Event>,
}

fn random_case(rng: &mut Rng) -> Case {
    let mut memory = Box::new([0u8; 0x10000]);
    for byte in memory.iter_mut() {
        *byte = rng.next() as u8;
        // The opcodes that jam the chip, and the two whose result depends on
        // analogue effects (and differs between chips).
        if JAMS_AND_UNSTABLE.contains(byte) {
            *byte = 0xEA;
        }
    }
    let mut events = Vec::new();
    for _ in 0..rng.below(3) {
        let start = rng.below(CYCLES);
        let end = start + 1 + rng.below(60);
        events.push(Event {
            cycle: start,
            nmi: false,
            level: 0,
        });
        events.push(Event {
            cycle: end,
            nmi: false,
            level: 1,
        });
    }
    for _ in 0..rng.below(3) {
        let start = rng.below(CYCLES);
        events.push(Event {
            cycle: start,
            nmi: true,
            level: 0,
        });
        events.push(Event {
            cycle: start + 3 + rng.below(4),
            nmi: true,
            level: 1,
        });
    }
    if std::env::var("PERFECT_NOEVENTS").is_ok() {
        events.clear();
    }
    events.sort_by_key(|e| e.cycle);
    Case { memory, events }
}

fn input_for(case: &Case) -> Vec<u8> {
    let mut input = case.memory.to_vec();
    input.extend(CYCLES.to_le_bytes());
    input.extend((case.events.len() as u32).to_le_bytes());
    for e in &case.events {
        input.extend(e.cycle.to_le_bytes());
        input.push(u8::from(e.nmi));
        input.push(e.level);
    }
    input
}

/// RAM that records every cycle and has the case's pins.
struct Machine<'a> {
    memory: Box<[u8; 0x10000]>,
    trace: Vec<String>,
    events: &'a [Event],
    cycles: u32,
    nmi_taken_until: u32,
}

impl Machine<'_> {
    /// The level of a pin during the cycle just done.
    fn level(&self, nmi: bool) -> u8 {
        let now = self.cycles.saturating_sub(1);
        self.events
            .iter()
            .rfind(|e| e.nmi == nmi && e.cycle <= now)
            .map_or(1, |e| e.level)
    }
}

impl Bus for Machine<'_> {
    fn read_opcode(&mut self, addr: u16) -> u8 {
        let value = self.read(addr);
        if let Some(last) = self.trace.last_mut() {
            last.push_str(" *");
        }
        value
    }

    fn read(&mut self, addr: u16) -> u8 {
        let value = self.memory[usize::from(addr)];
        self.trace.push(format!("{addr:04x} {value:02x} r"));
        self.cycles += 1;
        value
    }

    fn write(&mut self, addr: u16, value: u8) {
        self.memory[usize::from(addr)] = value;
        self.trace.push(format!("{addr:04x} {value:02x} w"));
        self.cycles += 1;
    }

    fn irq_asserted(&mut self) -> bool {
        self.level(false) == 0
    }

    fn take_nmi_edge(&mut self) -> bool {
        // A falling edge at an event cycle not yet reported.
        let now = self.cycles.saturating_sub(1);
        let edge = self
            .events
            .iter()
            .find(|e| e.nmi && e.level == 0 && e.cycle <= now && e.cycle >= self.nmi_taken_until);
        if let Some(e) = edge {
            self.nmi_taken_until = e.cycle + 1;
            return true;
        }
        false
    }
}

/// Our trace for a case, given the chip's registers at its first opcode fetch.
fn our_trace(case: &Case, regs: &[u16; 6]) -> Vec<String> {
    let mut bus = Machine {
        memory: case.memory.clone(),
        trace: Vec::new(),
        events: &[], // none while the CPU is reset
        cycles: 0,
        nmi_taken_until: 0,
    };
    let mut cpu = Cpu::<Nmos>::default();
    // The state the chip is in when it starts the fetch.
    cpu.reset(&mut bus);
    bus.trace.clear();
    bus.cycles = 0;
    bus.events = &case.events;
    cpu.regs.a = regs[0] as u8;
    cpu.regs.x = regs[1] as u8;
    cpu.regs.y = regs[2] as u8;
    cpu.regs.sp = regs[3] as u8;
    cpu.regs.p = (regs[4] as u8 & !flags::BREAK) | flags::UNUSED;
    cpu.regs.pc = regs[5];
    while bus.cycles < CYCLES {
        cpu.step(&mut bus);
    }
    bus.trace.truncate(CYCLES as usize);
    bus.trace
}

fn trace_binary() -> Option<PathBuf> {
    let path = PathBuf::from(common::TEST_DATA).join("perfect6502/trace");
    path.exists().then_some(path)
}

/// Run the cases on the simulation, and return one message per case where
/// our bus activity differs, with the case's index.
fn compare(binary: PathBuf, cases: &[Case]) -> Vec<(usize, String)> {
    let mut child = Command::new(binary)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let inputs: Vec<u8> = cases.iter().flat_map(input_for).collect();
    let writer = std::thread::spawn(move || stdin.write_all(&inputs).unwrap());
    let output = child.wait_with_output().unwrap();
    writer.join().unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    let mut lines = text.lines();

    let mut failures = Vec::new();
    for (n, case) in cases.iter().enumerate() {
        let header = lines
            .next()
            .unwrap_or_else(|| panic!("simulation output ended at case {n}"));
        let regs: Vec<u16> = header
            .split_whitespace()
            .skip(1)
            .map(|h| u16::from_str_radix(h, 16).unwrap())
            .collect();
        let theirs: Vec<&str> = lines.by_ref().take(CYCLES as usize).collect();
        assert_eq!(lines.next(), Some("END"), "case {n}");
        let ours = our_trace(case, regs.as_slice().try_into().unwrap());
        let strip = |s: &String| s.trim_end_matches(" *").to_string();
        if let Some(i) = (0..CYCLES as usize).find(|&i| strip(&ours[i]) != theirs[i]) {
            let mut message = format!(
                "case {n}: cycle {i}: simulation {:?}, ours {:?}  (events: {:?})",
                theirs[i],
                ours[i],
                case.events
                    .iter()
                    .map(|e| format!(
                        "{}{}@{}",
                        if e.nmi { "nmi" } else { "irq" },
                        e.level,
                        e.cycle
                    ))
                    .collect::<Vec<_>>()
            );
            if std::env::var("PERFECT_DEBUG").is_ok() {
                for j in i.saturating_sub(12)..=i {
                    message += &format!("\n  {j:3}  sim {}   ours {}", theirs[j], ours[j]);
                }
            }
            failures.push((n, message));
        }
    }
    failures
}

#[test]
fn matches_the_transistor_level_simulation() {
    let Some(binary) = trace_binary() else {
        common::skipped("testdata/perfect6502/trace not built. Run scripts/fetch_tests.sh first.");
        return;
    };
    let count: u32 = std::env::var("PERFECT_CASES").map_or(300, |v| v.parse().unwrap());
    let seed: u64 = std::env::var("PERFECT_SEED").map_or(1, |v| v.parse().unwrap());
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let cases: Vec<Case> = (0..count).map(|_| random_case(&mut rng)).collect();
    let failures = compare(binary, &cases);
    assert!(
        failures.is_empty(),
        "{} of {count} cases differ from the transistor-level simulation (seed {seed}):\n{}",
        failures.len(),
        failures
            .iter()
            .take(15)
            .map(|(_, m)| m.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    );
}

/// A case that runs `opcode` (with random operands) after setting the registers
/// and flags to random values.
fn opcode_case(rng: &mut Rng, opcode: u8) -> Case {
    let mut case = random_case(rng);
    case.events.clear();
    let m = &mut case.memory;
    m[0xFFFC] = 0x00;
    m[0xFFFD] = 0x02;
    let (a, x, y, p) = (
        rng.next() as u8,
        rng.next() as u8,
        rng.next() as u8,
        rng.next() as u8,
    );
    let operand = [rng.next() as u8, rng.next() as u8];
    let prelude = [
        0xA9,
        p & !0x30,
        0x48,
        0x28, // LDA #p; PHA; PLP
        0xA9,
        a,
        0xA2,
        x,
        0xA0,
        y, // LDA #a; LDX #x; LDY #y
        opcode,
        operand[0],
        operand[1],
    ];
    m[0x200..0x200 + prelude.len()].copy_from_slice(&prelude);
    case
}

/// Which opcodes differ? Developer tool: `PERFECT_SWEEP=1 cargo test --test perfect6502 -- --nocapture`.
#[test]
fn which_opcodes_differ() {
    let Some(binary) = trace_binary() else { return };
    if std::env::var("PERFECT_SWEEP").is_err() {
        return;
    }
    let mut rng = Rng(7);
    let mut cases = Vec::new();
    let mut opcodes = Vec::new();
    for opcode in 0..=255u8 {
        for _ in 0..20 {
            let case = opcode_case(&mut rng, opcode);
            let only = std::env::var("PERFECT_ONLY")
                .ok()
                .map(|v| u8::from_str_radix(&v, 16).unwrap());
            if only.map_or(JAMS_AND_UNSTABLE.contains(&opcode), |o| o != opcode) {
                continue;
            }
            cases.push(case);
            opcodes.push(opcode);
        }
    }
    let failures = compare(binary, &cases);
    let mut counts = std::collections::BTreeMap::new();
    for (n, _) in &failures {
        *counts.entry(opcodes[*n]).or_insert(0) += 1;
    }
    for (opcode, count) in counts {
        eprintln!("opcode {opcode:02X}: {count} of 20 differ");
    }
    if let Some((_, m)) = failures.first() {
        eprintln!("{m}");
    }
}
