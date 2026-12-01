//! The Hudson HuC6280 against the SingleStepTests data generated with Mesen
//! (https://github.com/SingleStepTests/huc6280): per opcode, 2,500 cases that
//! give the registers, the eight memory-mapping registers and the memory
//! before and after one instruction, and every bus cycle (read, write, or no
//! bus access at all). The data is only as accurate as Mesen, and RAM is a flat
//! 2 MiB of physical memory. At most 500 cycles of an instruction are recorded
//! (the block transfers run to hundreds of thousands), so for those we compare
//! the first 500 and the total.
//!
//! Get the data with `scripts/fetch_tests.sh`. `OPCODE=73 cargo test --release
//! --test huc6280 -- --nocapture` runs one opcode and prints the first failure.

mod common;

use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use m6502::{Bus, Cpu, Huc6280};

const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/testdata/huc6280/v1");
const MAX_CYCLES: usize = 500;

#[derive(Clone, Debug, PartialEq)]
struct State {
    a: u8,
    x: u8,
    y: u8,
    s: u8,
    p: u8,
    pc: u16,
    mpr: [u8; 8],
    ram: Vec<(u32, u8)>,
}

/// One bus cycle: physical address, data, and "r", "w" or "-" (no access).
type Cycle = (u32, u8, char);

struct Case {
    opcode: u8,
    name: String,
    initial: State,
    last: State,
    num_cycles: u32,
    cycles: Vec<Cycle>,
}

struct Reader<'a> {
    buf: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn u8(&mut self) -> u8 {
        self.at += 1;
        self.buf[self.at - 1]
    }
    fn u16(&mut self) -> u16 {
        u16::from_le_bytes([self.u8(), self.u8()])
    }
    fn u32(&mut self) -> u32 {
        u32::from_le_bytes([self.u8(), self.u8(), self.u8(), self.u8()])
    }
    fn state(&mut self) -> State {
        let _size = self.u32();
        let (a, x, y, s, p) = (self.u8(), self.u8(), self.u8(), self.u8(), self.u8());
        let pc = self.u16();
        let mut mpr = [0; 8];
        for m in &mut mpr {
            *m = self.u8();
        }
        let count = self.u32();
        let ram = (0..count).map(|_| (self.u32(), self.u8())).collect();
        State {
            a,
            x,
            y,
            s,
            p,
            pc,
            mpr,
            ram,
        }
    }
}

fn load(path: &Path) -> Vec<Case> {
    let buf = std::fs::read(path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
    let mut r = Reader { buf: &buf, at: 0 };
    let count = r.u32();
    (0..count)
        .map(|_| {
            let start = r.at;
            let size = r.u32() as usize;
            let name_bytes = &r.buf[r.at..r.at + 50];
            let name = String::from_utf8_lossy(name_bytes)
                .trim_matches(|c: char| c == '\0' || c == ' ')
                .to_string();
            r.at += 50;
            let opcode = r.u32() as u8;
            let initial = r.state();
            let last = r.state();
            let num_cycles = r.u32();
            let recorded = r.u32();
            let cycles = (0..recorded)
                .map(|_| {
                    let word = r.u32();
                    let kind = if word & 1 != 0 {
                        'r'
                    } else if word & 2 != 0 {
                        'w'
                    } else {
                        '-'
                    };
                    if kind == '-' {
                        (0, 0, '-')
                    } else {
                        ((word >> 3) & 0x1F_FFFF, (word >> 24) as u8, kind)
                    }
                })
                .collect();
            r.at = start + size;
            Case {
                opcode,
                name,
                initial,
                last,
                num_cycles,
                cycles,
            }
        })
        .collect()
}

/// 2 MiB of flat physical RAM that records the first cycles.
struct Machine {
    ram: Vec<u8>,
    touched: Vec<u32>,
    log: Vec<Cycle>,
    /// Is the instruction under test `ST0`, `ST1` or `ST2`?
    store_to_vdc: bool,
}

impl Machine {
    fn note(&mut self, cycle: Cycle) {
        if self.log.len() < MAX_CYCLES {
            self.log.push(cycle);
        }
    }
}

impl Bus for Machine {
    fn read(&mut self, _: u16) -> u8 {
        unreachable!("the HuC6280 reads through read_physical")
    }
    fn write(&mut self, _: u16, _: u8) {
        unreachable!("the HuC6280 writes through write_physical")
    }
    fn read_physical(&mut self, addr: u32) -> u8 {
        let value = self.ram[addr as usize];
        self.note((addr, value, 'r'));
        value
    }
    fn write_physical(&mut self, addr: u32, value: u8) {
        // The test data does not record writes to the VDC (`ST0`..`ST2`), the
        // only hardware the instructions reach without the mapping registers.
        if self.store_to_vdc && (0x1F_E000..0x1F_E004).contains(&addr) {
            self.note((0, 0, '-'));
            return;
        }
        self.note((addr, value, 'w'));
        self.ram[addr as usize] = value;
        self.touched.push(addr);
    }
    fn internal_cycle(&mut self) {
        self.note((0, 0, '-'));
    }
}

fn run_case(bus: &mut Machine, case: &Case) -> Result<(), String> {
    // `TMA` with a mask of zero loads A with something the data shows to be
    // arbitrary (the leftover on the bus); it is undefined, so not tested.
    if case.opcode == 0x43 && case.cycles.get(1).is_some_and(|c| c.1 == 0) {
        return Ok(());
    }
    for &(addr, value) in &case.initial.ram {
        bus.ram[addr as usize] = value;
        bus.touched.push(addr);
    }
    bus.log.clear();
    let mut cpu = Cpu::<Huc6280>::default();
    let s = &case.initial;
    cpu.regs.a = s.a;
    cpu.regs.x = s.x;
    cpu.regs.y = s.y;
    cpu.regs.sp = s.s;
    cpu.regs.p = s.p;
    cpu.regs.pc = s.pc;
    cpu.set_mpr(s.mpr);
    let cycles = cpu.step(bus);

    let result = (|| {
        let f = &case.last;
        let got = State {
            a: cpu.regs.a,
            x: cpu.regs.x,
            y: cpu.regs.y,
            s: cpu.regs.sp,
            p: cpu.regs.p,
            pc: cpu.regs.pc,
            mpr: cpu.mpr(),
            ram: f
                .ram
                .iter()
                .map(|&(a, _)| (a, bus.ram[a as usize]))
                .collect(),
        };
        if cycles != u64::from(case.num_cycles) {
            return Err(format!("{cycles} cycles, expected {}", case.num_cycles));
        }
        let n = case.cycles.len().min(bus.log.len());
        if let Some(i) = (0..n).find(|&i| bus.log[i] != case.cycles[i]) {
            return Err(format!(
                "cycle {i}: got {:?}, expected {:?}\n    got  {:?}\n    want {:?}",
                bus.log[i],
                case.cycles[i],
                &bus.log[..n.min(i + 3)],
                &case.cycles[..n.min(i + 3)],
            ));
        }
        if bus.log.len() < case.cycles.len() {
            return Err(format!("only {} cycles recorded", bus.log.len()));
        }
        let unrecorded_all = case.num_cycles as usize > MAX_CYCLES;
        let masked = |s: &State| State {
            a: if unrecorded_all { 0 } else { s.a },
            x: if unrecorded_all { 0 } else { s.x },
            y: if unrecorded_all { 0 } else { s.y },
            ram: if unrecorded_all {
                Vec::new()
            } else {
                s.ram.clone()
            },
            ..s.clone()
        };
        if masked(&got) != masked(f) {
            let mut what = Vec::new();
            // A block transfer longer than the 500 recorded cycles reads
            // source bytes the data does not give, and may copy over the
            // stack the registers are restored from, so only the registers
            // that do not depend on that are checked.
            let unrecorded = case.num_cycles as usize > MAX_CYCLES;
            for (name, g, w) in [
                ("A", got.a, f.a),
                ("X", got.x, f.x),
                ("Y", got.y, f.y),
                ("S", got.s, f.s),
                ("P", got.p, f.p),
            ]
            .into_iter()
            .filter(|(name, ..)| !(unrecorded && matches!(*name, "A" | "X" | "Y")))
            {
                if g != w {
                    what.push(format!("{name} got {g:#04x} want {w:#04x}"));
                }
            }
            if got.pc != f.pc {
                what.push(format!("PC got {:#06x} want {:#06x}", got.pc, f.pc));
            }
            if got.mpr != f.mpr {
                what.push(format!("MPR got {:?} want {:?}", got.mpr, f.mpr));
            }
            for (g, w) in got.ram.iter().zip(&f.ram) {
                if g != w && !unrecorded {
                    what.push(format!(
                        "RAM[{:#x}] got {:#04x} want {:#04x}",
                        w.0, g.1, w.1
                    ));
                }
            }
            what.truncate(12);
            return Err(format!("final state: {}", what.join(", ")));
        }
        Ok(())
    })();

    for addr in bus.touched.drain(..) {
        bus.ram[addr as usize] = 0xFF;
    }
    result
}

fn run_opcode(opcode: u8) -> (usize, Option<String>) {
    let path = Path::new(DIR).join(format!("{opcode:02x}.json.bin"));
    let cases = load(&path);
    let mut bus = Machine {
        ram: vec![0xFF; 1 << 21],
        touched: Vec::new(),
        log: Vec::new(),
        store_to_vdc: matches!(opcode, 0x03 | 0x13 | 0x23),
    };
    let mut passed = 0;
    let mut first = None;
    for case in &cases {
        match run_case(&mut bus, case) {
            Ok(()) => passed += 1,
            Err(why) => {
                first.get_or_insert(format!("  {}: {why}", case.name));
            }
        }
    }
    (passed, first)
}

#[test]
fn single_step_tests_huc6280() {
    if !Path::new(DIR).exists() {
        common::skipped(format!(
            "{DIR} not found. Run scripts/fetch_tests.sh first."
        ));
        return;
    }
    let opcodes: Vec<u8> = match std::env::var("OPCODE") {
        Ok(hex) => vec![u8::from_str_radix(&hex, 16).expect("OPCODE must be hex")],
        Err(_) => (0..=255).collect(),
    };
    let next = AtomicUsize::new(0);
    let cases_run = AtomicUsize::new(0);
    let failures = Mutex::new(Vec::new());
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                while let Some(&opcode) = opcodes.get(next.fetch_add(1, Ordering::SeqCst)) {
                    let (passed, first) = run_opcode(opcode);
                    cases_run.fetch_add(passed, Ordering::SeqCst);
                    if let Some(message) = first {
                        failures.lock().unwrap().push((
                            opcode,
                            format!("opcode {opcode:02x}: {passed} passed\n{message}"),
                        ));
                    }
                }
            });
        }
    });
    let mut failures = failures.into_inner().unwrap();
    failures.sort();
    let summary: Vec<String> = failures.iter().map(|(op, _)| format!("{op:02x}")).collect();
    if std::env::var("OPCODE").is_ok() || std::env::var("VERBOSE").is_ok() {
        for (_, text) in &failures {
            eprintln!("{text}");
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} opcodes failed: {}",
        failures.len(),
        opcodes.len(),
        summary.join(" ")
    );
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
