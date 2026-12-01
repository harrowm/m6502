//! Runs the SingleStepTests suite (https://github.com/SingleStepTests/65x02)
//! against the CPU core.
//!
//! Each test gives the full processor and memory state before and after ONE
//! instruction, plus the exact bus activity of every cycle. We check all
//! three, so this verifies cycle-accuracy and not just final results.
//!
//! Get the data with `scripts/fetch_tests.sh`. To run a single opcode:
//!
//! ```text
//! OPCODE=a9 cargo test --test single_step -- --nocapture
//! ```

mod common;

use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use m6502::{
    Bus, Cpu, Mos65SC02, Mos6510, Nmos, NmosRevA, Ricoh2A03, Rockwell65C02, Synertek65C02, Variant,
    Wdc65C02,
};
use serde::Deserialize;

const NMOS_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/testdata/65x02/6502/v1");
const WDC_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/testdata/65x02/wdc65c02/v1");
const ROCKWELL_DIR: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/testdata/65x02/rockwell65c02/v1"
);
const SYNERTEK_DIR: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/testdata/65x02/synertek65c02/v1"
);
const NES_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/testdata/65x02/nes6502/v1");

/// The processor/memory state as stored in the JSON files.
#[derive(Deserialize)]
struct State {
    pc: u16,
    s: u8,
    a: u8,
    x: u8,
    y: u8,
    p: u8,
    ram: Vec<(u16, u8)>,
}

#[derive(Deserialize)]
struct TestCase {
    name: String,
    initial: State,
    #[serde(rename = "final")]
    expected: State,
    /// `(address, value, "read" | "write")` for every cycle.
    cycles: Vec<(u16, u8, String)>,
}

/// 64 KiB of RAM that records every bus access.
struct RecordingBus {
    memory: Vec<u8>,
    log: Vec<(u16, u8, &'static str)>,
}

impl Bus for RecordingBus {
    fn read(&mut self, addr: u16) -> u8 {
        let value = self.memory[addr as usize];
        self.log.push((addr, value, "read"));
        value
    }

    fn write(&mut self, addr: u16, value: u8) {
        self.memory[addr as usize] = value;
        self.log.push((addr, value, "write"));
    }
}

/// Run one test case; `Err` describes the first difference found.
fn run_case<V: Variant>(bus: &mut RecordingBus, case: &TestCase) -> Result<(), String> {
    let initial = &case.initial;
    for &(addr, value) in &initial.ram {
        bus.memory[addr as usize] = value;
    }
    bus.log.clear();

    let mut cpu = Cpu::<V>::default();
    cpu.regs.pc = initial.pc;
    cpu.regs.sp = initial.s;
    cpu.regs.a = initial.a;
    cpu.regs.x = initial.x;
    cpu.regs.y = initial.y;
    cpu.regs.p = initial.p;
    cpu.step(bus);

    let result = compare(&cpu, bus, case);

    // Put memory back to all zeroes for the next case.
    for &(addr, _) in initial.ram.iter().chain(&case.expected.ram) {
        bus.memory[addr as usize] = 0;
    }
    for &(addr, _, _) in &bus.log {
        bus.memory[addr as usize] = 0;
    }
    result
}

fn compare<V: Variant>(cpu: &Cpu<V>, bus: &RecordingBus, case: &TestCase) -> Result<(), String> {
    let r = &cpu.regs;
    let e = &case.expected;
    let actual = (r.pc, r.sp, r.a, r.x, r.y, r.p);
    let wanted = (e.pc, e.s, e.a, e.x, e.y, e.p);
    if actual != wanted {
        return Err(format!(
            "registers (pc,s,a,x,y,p): got {actual:?}, want {wanted:?}"
        ));
    }
    for &(addr, value) in &e.ram {
        if bus.memory[addr as usize] != value {
            return Err(format!(
                "memory[{addr:#06x}]: got {:#04x}, want {value:#04x}",
                bus.memory[addr as usize]
            ));
        }
    }
    let wanted_cycles: Vec<_> = case
        .cycles
        .iter()
        .map(|(a, v, kind)| (*a, *v, kind.as_str()))
        .collect();
    if bus.log != wanted_cycles {
        return Err(format!(
            "bus cycles:\n    got  {:?}\n    want {wanted_cycles:?}",
            bus.log
        ));
    }
    Ok(())
}

/// Run every case in one opcode's file. Returns (passed, first failure message).
fn run_opcode<V: Variant>(dir: &str, opcode: u8) -> (usize, Option<String>) {
    let path = Path::new(dir).join(format!("{opcode:02x}.json"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
    if text.trim().is_empty() {
        // WAI and STP have no tests: they cannot be tested one instruction at a time.
        return (0, None);
    }
    let cases: Vec<TestCase> = serde_json::from_str(&text).expect("valid JSON");

    let mut bus = RecordingBus {
        memory: vec![0; 0x10000],
        log: Vec::new(),
    };
    let mut passed = 0;
    let mut first_failure = None;
    for case in &cases {
        match run_case::<V>(&mut bus, case) {
            Ok(()) => passed += 1,
            Err(why) => {
                first_failure.get_or_insert(format!("  {}: {why}", case.name));
            }
        }
    }
    (passed, first_failure)
}

/// Run every opcode's file in `dir` against the chip `V`.
fn run_suite<V: Variant>(dir: &str) {
    run_suite_except::<V>(dir, &[]);
}

/// The same, leaving out the opcodes in `skip`.
fn run_suite_except<V: Variant>(dir: &str, skip: &[u8]) {
    if !Path::new(dir).exists() {
        common::skipped(format!(
            "{dir} not found. Run scripts/fetch_tests.sh first."
        ));
        return;
    }

    let opcodes: Vec<u8> = match std::env::var("OPCODE") {
        Ok(hex) => vec![u8::from_str_radix(&hex, 16).expect("OPCODE must be hex, e.g. a9")],
        Err(_) => (0..=255).filter(|op| !skip.contains(op)).collect(),
    };

    // One thread per CPU core, each taking the next unclaimed opcode.
    let next = AtomicUsize::new(0);
    let cases_run = AtomicUsize::new(0);
    let failures = Mutex::new(Vec::new());
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                while let Some(&opcode) = opcodes.get(next.fetch_add(1, Ordering::SeqCst)) {
                    let (passed, first_failure) = run_opcode::<V>(dir, opcode);
                    cases_run.fetch_add(passed, Ordering::SeqCst);
                    if let Some(message) = first_failure {
                        let summary = format!("opcode {opcode:02x}: {passed} passed\n{message}");
                        failures.lock().unwrap().push((opcode, summary));
                    }
                }
            });
        }
    });

    let mut failures = failures.into_inner().unwrap();
    failures.sort();
    for (_, summary) in &failures {
        eprintln!("{summary}");
    }
    assert!(
        failures.is_empty(),
        "{} of {} opcodes failed",
        failures.len(),
        opcodes.len()
    );

    // CI shows the number of cases on its badge (one test here is millions of
    // cases): when CASE_COUNT_FILE is set, add this suite's count to the file.
    if let Ok(path) = std::env::var("CASE_COUNT_FILE") {
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        writeln!(file, "{}", cases_run.load(Ordering::SeqCst)).unwrap();
    }
}

/// The NMOS 6502.
#[test]
fn single_step_tests() {
    run_suite::<Nmos>(NMOS_DIR);
}

/// The earliest 6502, with no working `ROR`, is the plain NMOS 6502 in every
/// other way, so it must pass the NMOS data for every opcode that does not
/// rotate right: not `ROR` ($66 $6A $6E $76 $7E), nor `RRA`, which has a `ROR`
/// inside it ($63 $67 $6F $73 $77 $7B $7F). `tests/rev_a.rs` covers those.
#[test]
fn single_step_tests_nmos_rev_a() {
    const ROTATE_RIGHT: [u8; 12] = [
        0x66, 0x6A, 0x6E, 0x76, 0x7E, 0x63, 0x67, 0x6F, 0x73, 0x77, 0x7B, 0x7F,
    ];
    run_suite_except::<NmosRevA>(NMOS_DIR, &ROTATE_RIGHT);
}

/// The 6510 of the Commodore 64 has the 6502's core.
#[test]
fn single_step_tests_6510() {
    run_suite::<Mos6510>(NMOS_DIR);
}

/// The NES's Ricoh 2A03: a 6502 without decimal mode, with its own test data.
#[test]
fn single_step_tests_ricoh_2a03() {
    run_suite::<Ricoh2A03>(NES_DIR);
}

/// The WDC 65C02, the CMOS 6502 with every extra instruction.
#[test]
fn single_step_tests_wdc_65c02() {
    run_suite::<Wdc65C02>(WDC_DIR);
}

/// The Rockwell 65C02: the WDC chip without `WAI` and `STP`.
#[test]
fn single_step_tests_rockwell_65c02() {
    run_suite::<Rockwell65C02>(ROCKWELL_DIR);
}

/// The Synertek 65C02: no bit instructions and no `WAI` or `STP`.
#[test]
fn single_step_tests_synertek_65c02() {
    run_suite::<Synertek65C02>(SYNERTEK_DIR);
}

/// The 65SC02 has the Synertek chip's instruction set (and no data of its own).
#[test]
fn single_step_tests_65sc02() {
    run_suite::<Mos65SC02>(SYNERTEK_DIR);
}
