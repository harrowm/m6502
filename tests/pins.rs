//! The optional control pins of the bus: SYNC (`read_opcode`), RDY (`rdy` and
//! `stalled`) and SO (`take_so_edge`).
//!
//! The test bus keeps a clock that ticks once for every cycle the processor
//! spends, so that "RDY is low on cycles 1 and 2" can be said exactly.

use m6502::{Bus, Cpu, Mos6510, Nmos, RamBus, Ricoh2A03, Variant, Wdc65C02, flags};

const START: u16 = 0x0200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Event {
    Read(u16),
    Opcode(u16),
    Write(u16, u8),
    Stall(u16, bool),
}

/// RAM that logs everything and has RDY, SO and NMI under the test's control.
struct Pins {
    ram: RamBus,
    log: Vec<Event>,
    clock: usize,
    /// RDY is low on these clock values (the cycle about to start).
    rdy_low: Vec<usize>,
    rdy_always_low: bool,
    /// An SO falling edge arrives once the clock reaches this.
    so_at: Option<usize>,
    /// When true, `stalled` only logs, so that it is not also a read.
    override_stalled: bool,
    nmi_at: Option<usize>,
}

impl Pins {
    fn new(program: &[u8]) -> Self {
        let mut ram = RamBus::new();
        ram.memory[START as usize..START as usize + program.len()].copy_from_slice(program);
        ram.memory[0xFFFA..0xFFFC].copy_from_slice(&0x4000u16.to_le_bytes());
        ram.memory[0xFFFC..0xFFFE].copy_from_slice(&START.to_le_bytes());
        Pins {
            ram,
            log: Vec::new(),
            clock: 0,
            rdy_low: Vec::new(),
            rdy_always_low: false,
            so_at: None,
            override_stalled: false,
            nmi_at: None,
        }
    }
}

impl Bus for Pins {
    fn read(&mut self, addr: u16) -> u8 {
        self.clock += 1;
        self.log.push(Event::Read(addr));
        self.ram.read(addr)
    }
    fn read_opcode(&mut self, addr: u16) -> u8 {
        self.clock += 1;
        self.log.push(Event::Opcode(addr));
        self.ram.read(addr)
    }
    fn write(&mut self, addr: u16, value: u8) {
        self.clock += 1;
        self.log.push(Event::Write(addr, value));
        self.ram.write(addr, value);
    }
    fn rdy(&mut self) -> bool {
        !self.rdy_always_low && !self.rdy_low.contains(&self.clock)
    }
    fn stalled(&mut self, addr: u16, write: bool) {
        if self.override_stalled {
            self.clock += 1;
            self.log.push(Event::Stall(addr, write));
        } else {
            // The default behaviour: the cycle repeats as a read.
            self.clock += 1;
            self.log.push(Event::Stall(addr, write));
            self.log.push(Event::Read(addr));
        }
    }
    fn take_so_edge(&mut self) -> bool {
        match self.so_at {
            Some(at) if self.clock >= at => {
                self.so_at = None;
                true
            }
            _ => false,
        }
    }
    fn take_nmi_edge(&mut self) -> bool {
        match self.nmi_at {
            Some(at) if self.clock >= at => {
                self.nmi_at = None;
                true
            }
            _ => false,
        }
    }
}

fn start<V: Variant>(bus: &mut Pins) -> Cpu<V> {
    let mut cpu = Cpu::<V>::default();
    cpu.regs.pc = START;
    cpu.regs.sp = 0xFF;
    let _ = bus;
    cpu
}

// ---- SYNC --------------------------------------------------------------------------

fn opcode_fetches<V: Variant>() -> Vec<u16> {
    // LDA #$01 / STA $10 / JMP $0200
    let mut bus = Pins::new(&[0xA9, 0x01, 0x85, 0x10, 0x4C, 0x00, 0x02]);
    let mut cpu = start::<V>(&mut bus);
    for _ in 0..5 {
        cpu.step(&mut bus);
    }
    bus.log
        .iter()
        .filter_map(|e| match e {
            Event::Opcode(addr) => Some(*addr),
            _ => None,
        })
        .collect()
}

#[test]
fn sync_marks_exactly_the_opcode_fetches_on_every_chip() {
    let want = [0x200, 0x202, 0x204, 0x200, 0x202];
    assert_eq!(opcode_fetches::<Nmos>(), want);
    assert_eq!(opcode_fetches::<Mos6510>(), want);
    assert_eq!(opcode_fetches::<Ricoh2A03>(), want);
    assert_eq!(opcode_fetches::<Wdc65C02>(), want);
}

#[test]
fn operand_bytes_and_data_are_not_sync_cycles() {
    let mut bus = Pins::new(&[0xAD, 0x34, 0x12]); // LDA $1234
    let mut cpu = start::<Nmos>(&mut bus);
    cpu.step(&mut bus);
    assert_eq!(
        bus.log,
        [
            Event::Opcode(0x200),
            Event::Read(0x201),
            Event::Read(0x202),
            Event::Read(0x1234)
        ]
    );
}

#[test]
fn starting_an_interrupt_is_not_a_sync_cycle_but_the_handlers_first_opcode_is() {
    let mut bus = Pins::new(&[0xEA, 0xEA]);
    bus.ram.memory[0x4000] = 0xEA; // NMI handler: NOP
    bus.nmi_at = Some(0);
    let mut cpu = start::<Nmos>(&mut bus);
    cpu.step(&mut bus); // NOP, during which the NMI edge arrives
    bus.log.clear();
    cpu.step(&mut bus); // takes the NMI
    assert!(cpu.took_interrupt());
    assert!(!bus.log.iter().any(|e| matches!(e, Event::Opcode(_))));
    cpu.step(&mut bus);
    assert!(bus.log.contains(&Event::Opcode(0x4000)));
}

#[test]
fn without_an_override_an_opcode_fetch_is_an_ordinary_read() {
    // A bus that knows nothing about SYNC still sees every opcode as a read.
    struct Plain(RamBus, Vec<u16>);
    impl Bus for Plain {
        fn read(&mut self, addr: u16) -> u8 {
            self.1.push(addr);
            self.0.read(addr)
        }
        fn write(&mut self, addr: u16, value: u8) {
            self.0.write(addr, value)
        }
    }
    let mut bus = Plain(RamBus::new(), Vec::new());
    bus.0.memory[0x200] = 0xEA;
    let mut cpu = Cpu::new();
    cpu.regs.pc = 0x200;
    cpu.step(&mut bus);
    assert_eq!(bus.1[0], 0x200);
}

// ---- RDY -----------------------------------------------------------------------------

#[test]
fn rdy_low_makes_the_processor_wait_and_each_wait_is_a_cycle() {
    // LDA $1234 takes 4 cycles. RDY is low for the second and third cycles'
    // starts, so the operand fetch is delayed by two clocks.
    let mut bus = Pins::new(&[0xAD, 0x34, 0x12]);
    bus.rdy_low = vec![1, 2];
    let mut cpu = start::<Nmos>(&mut bus);
    let cycles = cpu.step(&mut bus);
    assert_eq!(cycles, 6);
    assert_eq!(cpu.cycles, bus.clock as u64);
    assert_eq!(
        bus.log,
        [
            Event::Opcode(0x200),
            // Waiting to fetch the operand at $0201: the read repeats each cycle.
            Event::Stall(0x201, false),
            Event::Read(0x201),
            Event::Stall(0x201, false),
            Event::Read(0x201),
            Event::Read(0x201),
            Event::Read(0x202),
            Event::Read(0x1234),
        ]
    );
    assert_eq!(cpu.regs.pc, 0x203);
}

#[test]
fn a_bus_can_take_over_the_stalled_cycles() {
    let mut bus = Pins::new(&[0xAD, 0x34, 0x12]);
    bus.rdy_low = vec![1, 2];
    bus.override_stalled = true;
    let mut cpu = start::<Nmos>(&mut bus);
    cpu.step(&mut bus);
    assert_eq!(
        bus.log,
        [
            Event::Opcode(0x200),
            Event::Stall(0x201, false),
            Event::Stall(0x201, false),
            Event::Read(0x201),
            Event::Read(0x202),
            Event::Read(0x1234),
        ],
        "with `stalled` overridden the waits are not also reads"
    );
}

/// STA $10: opcode, operand, then the write. RDY is low as the write starts.
fn store_with_rdy_low<V: Variant>() -> (u64, Vec<Event>) {
    let mut bus = Pins::new(&[0x85, 0x10]);
    bus.rdy_low = vec![2, 3, 4];
    bus.override_stalled = true;
    let mut cpu = start::<V>(&mut bus);
    cpu.regs.a = 0x77;
    let cycles = cpu.step(&mut bus);
    (cycles, bus.log)
}

#[test]
fn the_nmos_chips_do_not_wait_before_a_write_but_the_65c02_does() {
    // Datasheet (W65C02S, RDY): the 65C02 stops "during write operations" too.
    for (cycles, log) in [
        store_with_rdy_low::<Nmos>(),
        store_with_rdy_low::<Mos6510>(),
        store_with_rdy_low::<Ricoh2A03>(),
    ] {
        assert_eq!(cycles, 3, "an NMOS chip writes straight away");
        assert!(!log.iter().any(|e| matches!(e, Event::Stall(..))));
    }
    let (cycles, log) = store_with_rdy_low::<Wdc65C02>();
    assert_eq!(cycles, 6, "the 65C02 waits three cycles first");
    assert_eq!(
        log.iter()
            .filter(|e| matches!(e, Event::Stall(0x10, true)))
            .count(),
        3
    );
    assert_eq!(log.last(), Some(&Event::Write(0x10, 0x77)));
}

/// INC $10 (opcode, operand, read, write old, write new) with RDY low on the
/// given clock values; returns the cycles taken and how many were waits.
fn inc_with_rdy_low<V: Variant>(rdy_low: Vec<usize>) -> (u64, usize) {
    let mut bus = Pins::new(&[0xE6, 0x10]);
    bus.ram.memory[0x10] = 5;
    bus.rdy_low = rdy_low;
    bus.override_stalled = true;
    let mut cpu = start::<V>(&mut bus);
    let cycles = cpu.step(&mut bus);
    let stalls = bus
        .log
        .iter()
        .filter(|e| matches!(e, Event::Stall(..)))
        .count();
    (cycles, stalls)
}

#[test]
fn in_a_read_modify_write_the_nmos_chip_waits_before_its_read_but_not_its_writes() {
    // RDY low as the read starts (clock 2): one wait, then the usual 5 cycles.
    assert_eq!(inc_with_rdy_low::<Nmos>(vec![2]), (6, 1));
    // RDY low as the two writes start (clocks 3 and 4): ignored.
    assert_eq!(inc_with_rdy_low::<Nmos>(vec![3, 4]), (5, 0));
}

#[test]
fn the_65c02_waits_before_every_cycle_of_a_read_modify_write() {
    // Its sequence is read, read again, write: all three obey RDY.
    assert_eq!(inc_with_rdy_low::<Wdc65C02>(vec![2]), (6, 1));
    assert_eq!(inc_with_rdy_low::<Wdc65C02>(vec![3]), (6, 1));
    assert_eq!(inc_with_rdy_low::<Wdc65C02>(vec![4]), (6, 1));
}

#[test]
fn rdy_has_no_effect_during_reset() {
    let mut bus = Pins::new(&[]);
    bus.rdy_always_low = true;
    let mut cpu = Cpu::<Nmos>::default();
    cpu.reset(&mut bus); // must not wait forever
    assert_eq!(cpu.regs.pc, START);
    assert_eq!(cpu.cycles, 7);
    assert!(!bus.log.iter().any(|e| matches!(e, Event::Stall(..))));
}

#[test]
fn a_cycle_stealing_machine_loses_cycles_in_proportion() {
    // A video chip that holds RDY low for 40 cycles out of every 100 slows a
    // program that does only reads (NOPs) to 60% of its speed.
    struct Stealer {
        ram: RamBus,
        clock: usize,
    }
    impl Bus for Stealer {
        fn read(&mut self, addr: u16) -> u8 {
            self.clock += 1;
            self.ram.read(addr)
        }
        fn write(&mut self, addr: u16, value: u8) {
            self.clock += 1;
            self.ram.write(addr, value)
        }
        fn rdy(&mut self) -> bool {
            self.clock % 100 >= 40
        }
    }
    let mut bus = Stealer {
        ram: RamBus::new(),
        clock: 0,
    };
    bus.ram.memory[0x200..0x2000].fill(0xEA); // NOPs
    let mut cpu = Cpu::<Nmos>::default();
    cpu.regs.pc = 0x200;
    let mut instructions = 0;
    while cpu.cycles < 10_000 {
        cpu.step(&mut bus);
        instructions += 1;
    }
    // Each NOP is two cycles; the stolen time is the rest.
    assert_eq!(bus.clock as u64, cpu.cycles);
    let share = instructions as f64 * 2.0 / cpu.cycles as f64;
    assert!((share - 0.6).abs() < 0.03, "ran {share:.2} of the time");
}

// ---- SO ---------------------------------------------------------------------------------

/// CLV / BVC * / INX: the 1541's way of waiting for a byte. An SO edge arrives
/// at `so_at`; return how many cycles after it the loop ended, and the flags.
fn wait_for_so<V: Variant>(so_at: usize) -> (u64, bool, u8) {
    let mut bus = Pins::new(&[0xB8, 0x50, 0xFE, 0xE8]);
    bus.so_at = Some(so_at);
    let mut cpu = start::<V>(&mut bus);
    let mut steps = 0;
    while cpu.regs.x == 0 {
        cpu.step(&mut bus);
        steps += 1;
        assert!(steps < 100, "the BVC loop never ended");
    }
    (
        cpu.cycles - so_at as u64,
        cpu.regs.flag(flags::OVERFLOW),
        cpu.regs.x,
    )
}

#[test]
fn an_so_edge_sets_the_overflow_flag_and_ends_a_bvc_wait_on_every_chip() {
    for (late, v, x) in [
        wait_for_so::<Nmos>(12),
        wait_for_so::<Mos6510>(12),
        wait_for_so::<Ricoh2A03>(12),
        wait_for_so::<Wdc65C02>(12),
    ] {
        assert!(v, "SO sets V");
        assert_eq!(x, 1);
        // The loop notices within one pass of BVC (3 cycles) and INX is 2.
        assert!(late <= 5, "the wait ended {late} cycles after the edge");
    }
}

#[test]
fn an_so_edge_is_seen_once() {
    let mut bus = Pins::new(&[0xB8, 0xEA, 0xEA, 0xEA]);
    bus.so_at = Some(3);
    let mut cpu = start::<Nmos>(&mut bus);
    cpu.step(&mut bus); // CLV
    cpu.step(&mut bus); // NOP: the edge arrives during it
    assert!(cpu.regs.flag(flags::OVERFLOW));
    cpu.regs.set_flag(flags::OVERFLOW, false); // the program clears V...
    cpu.step(&mut bus);
    assert!(
        !cpu.regs.flag(flags::OVERFLOW),
        "...and the one edge is not repeated"
    );
}

#[test]
fn without_an_override_so_does_nothing() {
    let mut bus = RamBus::new();
    bus.memory[0x200] = 0xEA;
    let mut cpu = Cpu::new();
    cpu.regs.pc = 0x200;
    cpu.regs.set_flag(flags::OVERFLOW, false);
    cpu.step(&mut bus);
    assert!(!cpu.regs.flag(flags::OVERFLOW));
}
