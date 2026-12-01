//! Tom Seddon's 6502 tests (https://github.com/tom-seddon/6502-tests, GPL-3.0,
//! so fetched by `scripts/fetch_tests.sh` and never committed).
//!
//! On the NMOS chip they check the undocumented opcodes whose behaviour is
//! the same on every chip (`anc`, `arr`, `asr`, `dcp`, `isb`, `lax`, `rla`,
//! `rra`, `sax`, `slo`, `sre`, `usbc` and so on) and `ADC`/`SBC` in decimal mode
//! with operands that are not valid BCD; on the 65C02, decimal `ADC`/`SBC`. Each
//! result is compared with a simulation of the instruction built from
//! documented instructions, over every combination of the inputs. The tests
//! detect which kind of CPU they are running on.
//!
//! We run the "generic" build, which is loaded at $2000 and calls back into a
//! table of 8-byte slots at the start of the image. We overwrite those with
//! snippets that store to registers at $FFF0-$FFF6, which `Machine` watches.

mod common;

use std::path::PathBuf;

use m6502::{Bus, Cpu, Mos65SC02, Nmos, RamBus, Rockwell65C02, Synertek65C02, Variant, Wdc65C02};

const LOAD: usize = 0x2000;
const MAX_CYCLES: u64 = 20_000_000_000;

/// RAM, plus the registers the patched callbacks write to.
struct Machine {
    ram: RamBus,
    output: String,
    /// The name of the test being run, and the failures (name, three 6-byte states).
    current: String,
    failures: Vec<(String, [u8; 18])>,
    tests: u32,
    finished: bool,
    x: u8,
}

impl Machine {
    fn string_at(&self, addr: usize) -> String {
        self.ram.memory[addr..]
            .iter()
            .take_while(|&&b| b != 0)
            .map(|&b| b as char)
            .collect()
    }
}

impl Bus for Machine {
    fn read(&mut self, addr: u16) -> u8 {
        self.ram.read(addr)
    }

    fn write(&mut self, addr: u16, value: u8) {
        match addr {
            0xFFF0 => self.output.push(value as char),
            0xFFF2 => self.x = value,
            // The failing state's address is in $FFF2 (low) and here (high).
            0xFFF3 => {
                let at = usize::from(u16::from_le_bytes([self.x, value]));
                let mut state = [0; 18];
                state.copy_from_slice(&self.ram.memory[at..at + 18]);
                self.failures.push((self.current.clone(), state));
            }
            0xFFF5 => self.x = value,
            0xFFF6 => {
                let at = usize::from(u16::from_le_bytes([self.x, value]));
                self.current = self.string_at(at);
                self.tests += 1;
            }
            0xFFF4 => self.finished = true,
            _ => self.ram.write(addr, value),
        }
    }
}

fn image() -> Option<Vec<u8>> {
    let dir = PathBuf::from(common::TEST_DATA).join("tom_seddon/releases");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("6502-tests-generic") && n.ends_with(".dat"))
        })
        .collect();
    files.sort(); // the names end in a timestamp: the last is the newest
    std::fs::read(files.pop()?).ok()
}

fn run<V: Variant>() {
    let Some(image) = image() else {
        common::skipped("testdata/tom_seddon not found. Run scripts/fetch_tests.sh first.");
        return;
    };
    let mut bus = Machine {
        ram: RamBus::new(),
        output: String::new(),
        current: String::new(),
        failures: Vec::new(),
        tests: 0,
        finished: false,
        x: 0,
    };
    bus.ram.memory[LOAD..LOAD + image.len()].copy_from_slice(&image);
    let patch = |memory: &mut [u8; 0x10000], at: usize, code: &[u8]| {
        memory[at..at + code.len()].copy_from_slice(code);
    };
    let m = &mut bus.ram.memory;
    // test_begin_callback (X/Y = the name): remember it, and run the test (sec; rts)
    patch(m, 0x200B, &[0x8E, 0xF5, 0xFF, 0x8C, 0xF6, 0xFF, 0x38, 0x60]);
    // test_fail_callback (X/Y = the state): remember it, and print it (sec; rts)
    patch(m, 0x2013, &[0x8E, 0xF2, 0xFF, 0x8C, 0xF3, 0xFF, 0x38, 0x60]);
    // finish_callback: say so, and stop
    patch(m, 0x202B, &[0x8D, 0xF4, 0xFF, 0x4C, 0x2E, 0x20]);
    // print_char: capture it
    patch(m, 0x2033, &[0x8D, 0xF0, 0xFF, 0x60]);

    let mut cpu = Cpu::<V>::default();
    cpu.regs.pc = LOAD as u16;
    while !bus.finished && cpu.cycles < MAX_CYCLES {
        cpu.step(&mut bus);
    }
    assert!(
        bus.finished,
        "the tests never finished; output:\n{}",
        bus.output
    );
    assert!(bus.tests > 0, "no tests ran");
    let mut names: Vec<&str> = bus.failures.iter().map(|(n, _)| n.as_str()).collect();
    names.dedup();
    assert!(
        bus.failures.is_empty(),
        "{} failing cases in {} tests, in: {names:?}\n{}",
        bus.failures.len(),
        bus.tests,
        bus.output
    );
    eprintln!("{} tests passed in {} cycles", bus.tests, cpu.cycles);
}

/// The NMOS chip (the 6510 has the same instructions, so it is not run again;
/// this one is 1.9 billion cycles).
#[test]
fn nmos_6502() {
    run::<Nmos>();
}

#[test]
fn cmos_65c02() {
    run::<Wdc65C02>();
    run::<Rockwell65C02>();
    run::<Synertek65C02>();
    run::<Mos65SC02>();
}
