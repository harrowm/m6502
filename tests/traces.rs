//! Hand-checked bus traces and results for instructions the SingleStepTests also cover, so that
//! a mistake in the address arithmetic, the flag handling or the interrupt polling is found
//! by these tests alone (found by mutation testing, with the SingleStepTests left out).
//!
//! The cycle-by-cycle traces follow the 6502 programming manuals' cycle tables.

use m6502::{AnyCpu, Bus, Cpu, Huc6280, Model, Nmos, Variant, Wdc65C02, flags};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Fetch,
    Read,
    Write,
}
use Kind::{Fetch, Read, Write};

/// 64 KiB of RAM that logs every cycle, and whose IRQ and NMI lines are scripted by how many
/// times the CPU has looked at them (it looks once per poll).
struct Trace {
    mem: Box<[u8; 0x10000]>,
    log: Vec<(Kind, u16, u8)>,
    irq: Vec<bool>,
    irq_polls: usize,
    nmi: Vec<bool>,
    nmi_polls: usize,
    irq_always: bool,
}

impl Trace {
    fn new() -> Self {
        let mut mem = Box::new([0u8; 0x10000]);
        mem[0xFFFA..0xFFFC].copy_from_slice(&0x0600u16.to_le_bytes()); // NMI
        mem[0xFFFE..0x10000].copy_from_slice(&0x0500u16.to_le_bytes()); // IRQ and BRK
        Trace {
            mem,
            log: vec![],
            irq: vec![],
            irq_polls: 0,
            nmi: vec![],
            nmi_polls: 0,
            irq_always: false,
        }
    }

    fn load(&mut self, at: u16, bytes: &[u8]) {
        self.mem[at as usize..at as usize + bytes.len()].copy_from_slice(bytes);
    }

    /// Forget the log and restart the line scripts.
    fn restart(&mut self) {
        self.log.clear();
        self.irq_polls = 0;
        self.nmi_polls = 0;
    }
}

impl Bus for Trace {
    fn read(&mut self, addr: u16) -> u8 {
        let value = self.mem[addr as usize];
        self.log.push((Read, addr, value));
        value
    }
    fn write(&mut self, addr: u16, value: u8) {
        self.mem[addr as usize] = value;
        self.log.push((Write, addr, value));
    }
    fn read_opcode(&mut self, addr: u16) -> u8 {
        let value = self.mem[addr as usize];
        self.log.push((Fetch, addr, value));
        value
    }
    fn irq_asserted(&mut self) -> bool {
        let i = self.irq_polls;
        self.irq_polls += 1;
        self.irq_always || self.irq.get(i).copied().unwrap_or(false)
    }
    fn take_nmi_edge(&mut self) -> bool {
        let i = self.nmi_polls;
        self.nmi_polls += 1;
        self.nmi.get(i).copied().unwrap_or(false)
    }
}

/// A CPU about to run `program` at `at`, with the stack pointer at $FD.
fn machine<V: Variant>(at: u16, program: &[u8]) -> (Cpu<V>, Trace) {
    let mut bus = Trace::new();
    bus.load(at, program);
    let mut cpu = Cpu::<V>::default();
    cpu.regs.pc = at;
    (cpu, bus)
}

// ---- Branches --------------------------------------------------------------------------

#[test]
fn every_branch_is_taken_on_the_right_flag() {
    // (opcode, flag, taken when the flag is set)
    let branches = [
        (0x10, flags::NEGATIVE, false), // BPL
        (0x30, flags::NEGATIVE, true),  // BMI
        (0x50, flags::OVERFLOW, false), // BVC
        (0x70, flags::OVERFLOW, true),  // BVS
        (0x90, flags::CARRY, false),    // BCC
        (0xB0, flags::CARRY, true),     // BCS
        (0xD0, flags::ZERO, false),     // BNE
        (0xF0, flags::ZERO, true),      // BEQ
    ];
    for (opcode, flag, taken_when_set) in branches {
        for flag_set in [false, true] {
            let (mut cpu, mut bus) = machine::<Nmos>(0x0200, &[opcode, 0x04]);
            cpu.regs.p = flags::UNUSED | if flag_set { flag } else { 0 };
            let cycles = cpu.step(&mut bus);
            let taken = flag_set == taken_when_set;
            let name = format!("opcode {opcode:#04x}, flag set: {flag_set}");
            assert_eq!(cpu.regs.pc, if taken { 0x0206 } else { 0x0202 }, "{name}");
            assert_eq!(cycles, if taken { 3 } else { 2 }, "{name}");
        }
    }
}

#[test]
fn bra_always_branches() {
    for p in [0x20, 0xFF] {
        let (mut cpu, mut bus) = machine::<Wdc65C02>(0x0200, &[0x80, 0x04]);
        cpu.regs.p = p;
        assert_eq!(cpu.step(&mut bus), 3);
        assert_eq!(cpu.regs.pc, 0x0206);
    }
}

#[test]
fn a_taken_branch_that_crosses_a_page_makes_a_dummy_read_at_the_wrong_address() {
    // Forwards: BNE +$20 at $02F0 lands on $0312, so the first dummy read has the old high
    // byte: $0212.
    let (mut cpu, mut bus) = machine::<Nmos>(0x02F0, &[0xD0, 0x20]);
    cpu.regs.p = flags::UNUSED;
    assert_eq!(cpu.step(&mut bus), 4);
    assert_eq!(cpu.regs.pc, 0x0312);
    assert_eq!(
        bus.log,
        [
            (Fetch, 0x02F0, 0xD0),
            (Read, 0x02F1, 0x20),
            (Read, 0x02F2, 0x00),
            (Read, 0x02 << 8 | 0x12, 0x00)
        ]
    );

    // Backwards: BNE -4 at $0300 lands on $02FE; the wrong address is $03FE.
    let (mut cpu, mut bus) = machine::<Nmos>(0x0300, &[0xD0, 0xFC]);
    cpu.regs.p = flags::UNUSED;
    assert_eq!(cpu.step(&mut bus), 4);
    assert_eq!(cpu.regs.pc, 0x02FE);
    assert_eq!(bus.log[3], (Read, 0x03FE, 0x00));

    // Within the page there is no extra cycle.
    let (mut cpu, mut bus) = machine::<Nmos>(0x02F0, &[0xD0, 0x02]);
    cpu.regs.p = flags::UNUSED;
    assert_eq!(cpu.step(&mut bus), 3);
    assert_eq!(cpu.regs.pc, 0x02F4);
}

// ---- The second interrupt poll of a page-crossing branch -------------------------------

/// CLI, NOP, then `BNE +$20` at $02F0 (a page crossing, so two polls) or `BNE +2` (one poll).
/// Runs up to the branch, scripts the lines for the branch's polls, runs the branch and one
/// more instruction, and says whether that instruction was an interrupt being taken.
fn interrupt_after_branch(crossing: bool, irq: &[bool], nmi: &[bool]) -> (bool, Cpu<Nmos>, Trace) {
    let (mut cpu, mut bus) = machine::<Nmos>(0x02EE, &[0x58, 0xEA, 0xD0, 0x02]);
    bus.load(0x02F0, &[0xD0, if crossing { 0x20 } else { 0x02 }]);
    bus.load(0x0312, &[0xEA]);
    bus.load(0x02F4, &[0xEA]);
    cpu.step(&mut bus); // CLI
    cpu.step(&mut bus); // NOP
    bus.restart();
    bus.irq = irq.to_vec();
    bus.nmi = nmi.to_vec();
    cpu.step(&mut bus); // the branch
    assert_eq!(cpu.regs.pc, if crossing { 0x0312 } else { 0x02F4 });
    cpu.step(&mut bus);
    (cpu.took_interrupt(), cpu, bus)
}

#[test]
fn a_page_crossing_branch_polls_twice_and_either_poll_is_enough() {
    // No interrupt at all: nothing is taken.
    assert!(!interrupt_after_branch(true, &[], &[]).0);
    // IRQ at the first poll only, or the second poll only: taken either way.
    assert!(interrupt_after_branch(true, &[true, false], &[]).0);
    assert!(interrupt_after_branch(true, &[false, true], &[]).0);
    // An NMI edge at the second poll only is taken too, and is an NMI.
    let (taken, cpu, _) = interrupt_after_branch(true, &[], &[false, true]);
    assert!(taken);
    assert_eq!(cpu.regs.pc, 0x0600);
    // And the first poll's NMI edge.
    assert!(interrupt_after_branch(true, &[], &[true, false]).0);
}

#[test]
fn a_branch_that_stays_on_its_page_polls_once() {
    assert!(!interrupt_after_branch(false, &[], &[]).0);
    assert!(interrupt_after_branch(false, &[true], &[]).0);
    // A line that is raised only after that one poll waits for the next instruction.
    assert!(!interrupt_after_branch(false, &[false, true], &[]).0);
}

#[test]
fn any_cpu_says_when_it_took_an_interrupt() {
    let mut bus = Trace::new();
    bus.load(0x0200, &[0x58, 0xEA, 0xEA]); // CLI, NOP, NOP
    bus.irq_always = true;
    let mut cpu = AnyCpu::new(Model::Nmos6502);
    bus.mem[0xFFFC..0xFFFE].copy_from_slice(&0x0200u16.to_le_bytes());
    cpu.reset(&mut bus);
    bus.restart();
    cpu.step(&mut bus); // CLI: the poll saw I still set
    assert!(!cpu.took_interrupt());
    cpu.step(&mut bus); // NOP: its poll sees I clear
    assert!(!cpu.took_interrupt());
    cpu.step(&mut bus); // the IRQ
    assert!(cpu.took_interrupt());
}

// ---- JMP, JSR, RTS, RTI ---------------------------------------------------------------

#[test]
fn jmp_indirect_at_the_end_of_a_page() {
    let setup = |bus: &mut Trace| {
        bus.load(0x0200, &[0x6C, 0xFF, 0x12]);
        bus.mem[0x12FF] = 0x34;
        bus.mem[0x1200] = 0x56; // what the NMOS chip reads for the high byte
        bus.mem[0x1300] = 0x78; // what the 65C02 reads
    };
    let (mut cpu, mut bus) = machine::<Nmos>(0x0200, &[]);
    setup(&mut bus);
    assert_eq!(cpu.step(&mut bus), 5);
    assert_eq!(cpu.regs.pc, 0x5634);
    assert_eq!(bus.log[3..], [(Read, 0x12FF, 0x34), (Read, 0x1200, 0x56)]);

    let (mut cpu, mut bus) = machine::<Wdc65C02>(0x0200, &[]);
    setup(&mut bus);
    assert_eq!(cpu.step(&mut bus), 6);
    assert_eq!(cpu.regs.pc, 0x7834);
    assert_eq!(
        bus.log[3..],
        [
            (Read, 0x12FF, 0x34),
            (Read, 0x1200, 0x56), // the dummy read at the NMOS address
            (Read, 0x1300, 0x78)
        ]
    );
}

#[test]
fn jsr_and_rts() {
    let (mut cpu, mut bus) = machine::<Nmos>(0x0200, &[0x20, 0x00, 0x03]);
    bus.load(0x0300, &[0x60]);
    assert_eq!(cpu.step(&mut bus), 6);
    assert_eq!(cpu.regs.pc, 0x0300);
    assert_eq!(cpu.regs.sp, 0xFB);
    assert_eq!(
        bus.log,
        [
            (Fetch, 0x0200, 0x20),
            (Read, 0x0201, 0x00),
            (Read, 0x01FD, 0x00),  // dummy read of the stack
            (Write, 0x01FD, 0x02), // the address of the JSR's last byte
            (Write, 0x01FC, 0x02),
            (Read, 0x0202, 0x03)
        ]
    );
    bus.log.clear();
    assert_eq!(cpu.step(&mut bus), 6);
    assert_eq!(cpu.regs.pc, 0x0203);
    assert_eq!(cpu.regs.sp, 0xFD);
    assert_eq!(
        bus.log,
        [
            (Fetch, 0x0300, 0x60),
            (Read, 0x0301, 0x00),
            (Read, 0x01FB, 0x00),
            (Read, 0x01FC, 0x02),
            (Read, 0x01FD, 0x02),
            (Read, 0x0202, 0x03)
        ]
    );
}

#[test]
fn rti_pulls_the_status_then_the_address() {
    let (mut cpu, mut bus) = machine::<Nmos>(0x0200, &[0x40]);
    cpu.regs.sp = 0xFA;
    bus.mem[0x01FB] = 0xFF;
    bus.mem[0x01FC] = 0x34;
    bus.mem[0x01FD] = 0x12;
    assert_eq!(cpu.step(&mut bus), 6);
    assert_eq!(cpu.regs.pc, 0x1234);
    assert_eq!(cpu.regs.sp, 0xFD);
    // B is not a real flag and the unused bit always reads as 1.
    assert_eq!(cpu.regs.p, 0xEF);
    assert_eq!(
        bus.log,
        [
            (Fetch, 0x0200, 0x40),
            (Read, 0x0201, 0x00),
            (Read, 0x01FA, 0x00),
            (Read, 0x01FB, 0xFF),
            (Read, 0x01FC, 0x34),
            (Read, 0x01FD, 0x12)
        ]
    );
}

// ---- Stack instructions ------------------------------------------------------------------

#[test]
fn pha_and_php_push() {
    let (mut cpu, mut bus) = machine::<Nmos>(0x0200, &[0x48]);
    cpu.regs.a = 0x42;
    assert_eq!(cpu.step(&mut bus), 3);
    assert_eq!(
        bus.log,
        [
            (Fetch, 0x0200, 0x48),
            (Read, 0x0201, 0x00),
            (Write, 0x01FD, 0x42)
        ]
    );
    assert_eq!(cpu.regs.sp, 0xFC);

    // PHP always pushes B and the unused bit set, whatever the register holds.
    for p in [0x24, 0x14, 0x00, 0x34] {
        let (mut cpu, mut bus) = machine::<Nmos>(0x0200, &[0x08]);
        cpu.regs.p = p;
        cpu.step(&mut bus);
        assert_eq!(bus.mem[0x01FD], p | 0x30, "p = {p:#04x}");
    }
}

#[test]
fn pla_and_plp_pull() {
    let (mut cpu, mut bus) = machine::<Nmos>(0x0200, &[0x68]);
    cpu.regs.sp = 0xFC;
    bus.mem[0x01FD] = 0x80;
    assert_eq!(cpu.step(&mut bus), 4);
    assert_eq!(cpu.regs.a, 0x80);
    assert_eq!(cpu.regs.sp, 0xFD);
    assert!(cpu.regs.flag(flags::NEGATIVE) && !cpu.regs.flag(flags::ZERO));
    assert_eq!(
        bus.log,
        [
            (Fetch, 0x0200, 0x68),
            (Read, 0x0201, 0x00),
            (Read, 0x01FC, 0x00),
            (Read, 0x01FD, 0x80)
        ]
    );

    let (mut cpu, mut bus) = machine::<Nmos>(0x0200, &[0x68]);
    cpu.regs.sp = 0xFC;
    cpu.regs.a = 0x55;
    cpu.step(&mut bus); // pulls $00
    assert_eq!(cpu.regs.a, 0);
    assert!(cpu.regs.flag(flags::ZERO));

    // PLP loads P from the byte and sets no flags from the value.
    for (value, want) in [(0x00, 0x20), (0xFF, 0xEF), (0x82, 0xA2)] {
        let (mut cpu, mut bus) = machine::<Nmos>(0x0200, &[0x28]);
        cpu.regs.sp = 0xFC;
        bus.mem[0x01FD] = value;
        cpu.step(&mut bus);
        assert_eq!(cpu.regs.p, want, "pulled {value:#04x}");
    }
}

#[test]
fn the_65c02_pushes_and_pulls_x_and_y() {
    let (mut cpu, mut bus) = machine::<Wdc65C02>(0x0200, &[0xDA, 0x5A, 0x7A, 0xFA]);
    cpu.regs.x = 0x11;
    cpu.regs.y = 0x00;
    cpu.step(&mut bus); // PHX
    cpu.step(&mut bus); // PHY
    assert_eq!(bus.mem[0x01FD], 0x11);
    assert_eq!(bus.mem[0x01FC], 0x00);
    cpu.regs.x = 0xAA;
    cpu.regs.y = 0xAA;
    cpu.step(&mut bus); // PLY pulls the $00
    assert_eq!(cpu.regs.y, 0x00);
    assert!(cpu.regs.flag(flags::ZERO));
    assert_eq!(cpu.regs.x, 0xAA);
    cpu.step(&mut bus); // PLX pulls the $11
    assert_eq!(cpu.regs.x, 0x11);
    assert_eq!(cpu.regs.y, 0x00);
    assert!(!cpu.regs.flag(flags::ZERO));
}

// ---- BRK and the status an interrupt pushes -------------------------------------------

#[test]
fn brk_pushes_the_address_and_the_status_with_b_set() {
    for p in [0x24, 0x14, 0x00] {
        let (mut cpu, mut bus) = machine::<Nmos>(0x0200, &[0x00]);
        cpu.regs.p = p;
        assert_eq!(cpu.step(&mut bus), 7);
        assert_eq!(cpu.regs.pc, 0x0500);
        assert_eq!(
            bus.log,
            [
                (Fetch, 0x0200, 0x00),
                (Read, 0x0201, 0x00),
                (Write, 0x01FD, 0x02),
                (Write, 0x01FC, 0x02),
                (Write, 0x01FB, p | 0x30),
                (Read, 0xFFFE, 0x00),
                (Read, 0xFFFF, 0x05)
            ],
            "p = {p:#04x}"
        );
    }
}

#[test]
fn an_interrupt_pushes_the_status_with_b_clear_and_the_unused_bit_set() {
    // CLI (so p = $20), a NOP, then the IRQ.
    let (mut cpu, mut bus) = machine::<Nmos>(0x0200, &[0x58, 0xEA, 0xEA]);
    cpu.step(&mut bus);
    cpu.step(&mut bus);
    bus.restart();
    bus.irq = vec![true];
    cpu.step(&mut bus); // the NOP, whose poll sees the IRQ
    bus.log.clear();
    assert_eq!(cpu.step(&mut bus), 7); // the IRQ
    assert!(cpu.took_interrupt());
    assert_eq!(bus.log[4], (Write, 0x01FB, 0x20));
    assert_eq!(cpu.regs.pc, 0x0500);

    // An NMI pushes the same.
    let (mut cpu, mut bus) = machine::<Nmos>(0x0200, &[0xEA, 0xEA]);
    cpu.regs.p = flags::UNUSED | flags::CARRY;
    bus.nmi = vec![true];
    cpu.step(&mut bus);
    bus.log.clear();
    cpu.step(&mut bus);
    assert_eq!(bus.log[4], (Write, 0x01FB, 0x21));
    assert_eq!(cpu.regs.pc, 0x0600);
}

// ---- The 65C02's bit instructions ------------------------------------------------------

#[test]
fn rmb_and_smb_clear_and_set_each_bit() {
    for bit in 0..8u8 {
        let mask = 1 << bit;
        for (opcode, before, after) in [
            (0x87 + 0x10 * bit, 0x00, mask),  // SMB
            (0x87 + 0x10 * bit, 0xFF, 0xFF),  //
            (0x07 + 0x10 * bit, 0xFF, !mask), // RMB
            (0x07 + 0x10 * bit, 0x00, 0x00),  //
            (0x07 + 0x10 * bit, mask, 0x00),  //
            (0x87 + 0x10 * bit, !mask, 0xFF), //
        ] {
            let (mut cpu, mut bus) = machine::<Wdc65C02>(0x0200, &[opcode, 0x10]);
            bus.mem[0x10] = before;
            assert_eq!(cpu.step(&mut bus), 5);
            assert_eq!(
                bus.mem[0x10], after,
                "opcode {opcode:#04x} on {before:#04x}"
            );
            assert_eq!(
                bus.log,
                [
                    (Fetch, 0x0200, opcode),
                    (Read, 0x0201, 0x10),
                    (Read, 0x0010, before),
                    (Read, 0x0010, before), // dummy read
                    (Write, 0x0010, after)
                ]
            );
        }
    }
}

#[test]
fn bbr_and_bbs_test_each_bit() {
    for bit in 0..8u8 {
        let mask = 1 << bit;
        let bbr = 0x0F + 0x10 * bit;
        let bbs = 0x8F + 0x10 * bit;
        // (opcode, value, taken)
        for (opcode, value, taken) in [
            (bbs, mask, true),
            (bbs, !mask, false),
            (bbr, !mask, true),
            (bbr, mask, false),
            (bbs, 0x00, false),
            (bbr, 0xFF, false),
        ] {
            let (mut cpu, mut bus) = machine::<Wdc65C02>(0x0200, &[opcode, 0x10, 0x04]);
            bus.mem[0x10] = value;
            let cycles = cpu.step(&mut bus);
            let name = format!("opcode {opcode:#04x} on {value:#04x}");
            assert_eq!(cpu.regs.pc, if taken { 0x0207 } else { 0x0203 }, "{name}");
            assert_eq!(cycles, if taken { 6 } else { 5 }, "{name}");
        }
        // Taken across a page: one more cycle.
        let (mut cpu, mut bus) = machine::<Wdc65C02>(0x02F0, &[bbs, 0x10, 0x20]);
        bus.mem[0x10] = mask;
        assert_eq!(cpu.step(&mut bus), 7);
        assert_eq!(cpu.regs.pc, 0x0313);
        // Taken backwards across a page.
        let (mut cpu, mut bus) = machine::<Wdc65C02>(0x0300, &[bbs, 0x10, 0xF0]);
        bus.mem[0x10] = mask;
        assert_eq!(cpu.step(&mut bus), 7);
        assert_eq!(cpu.regs.pc, 0x02F3);
        // Taken within the page.
        let (mut cpu, mut bus) = machine::<Wdc65C02>(0x02F0, &[bbs, 0x10, 0x01]);
        bus.mem[0x10] = mask;
        assert_eq!(cpu.step(&mut bus), 6);
    }
}

// ---- Indexed addressing --------------------------------------------------------------

#[test]
fn indexed_reads_make_a_dummy_read_only_when_the_index_carries() {
    // LDA $12F0,X
    let (mut cpu, mut bus) = machine::<Nmos>(0x0200, &[0xBD, 0xF0, 0x12]);
    cpu.regs.x = 0x05;
    bus.mem[0x12F5] = 0x99;
    assert_eq!(cpu.step(&mut bus), 4);
    assert_eq!(cpu.regs.a, 0x99);
    assert_eq!(bus.log[3], (Read, 0x12F5, 0x99));

    let (mut cpu, mut bus) = machine::<Nmos>(0x0200, &[0xBD, 0xF0, 0x12]);
    cpu.regs.x = 0x20;
    bus.mem[0x1210] = 0x11; // the uncorrected address
    bus.mem[0x1310] = 0x22;
    assert_eq!(cpu.step(&mut bus), 5);
    assert_eq!(cpu.regs.a, 0x22);
    assert_eq!(bus.log[3], (Read, 0x1210, 0x11));
    assert_eq!(bus.log[4], (Read, 0x1310, 0x22));
}

#[test]
fn indexed_writes_always_make_the_dummy_read() {
    // STA $12F0,X
    let (mut cpu, mut bus) = machine::<Nmos>(0x0200, &[0x9D, 0xF0, 0x12]);
    cpu.regs.x = 0x05;
    cpu.regs.a = 0x77;
    assert_eq!(cpu.step(&mut bus), 5);
    assert_eq!(bus.log[3], (Read, 0x12F5, 0x00));
    assert_eq!(bus.log[4], (Write, 0x12F5, 0x77));

    let (mut cpu, mut bus) = machine::<Nmos>(0x0200, &[0x9D, 0xF0, 0x12]);
    cpu.regs.x = 0x20;
    cpu.regs.a = 0x77;
    assert_eq!(cpu.step(&mut bus), 5);
    assert_eq!(bus.log[3], (Read, 0x1210, 0x00));
    assert_eq!(bus.log[4], (Write, 0x1310, 0x77));

    // The 65C02 re-reads the last operand byte instead.
    let (mut cpu, mut bus) = machine::<Wdc65C02>(0x0200, &[0x9D, 0xF0, 0x12]);
    cpu.regs.x = 0x05;
    cpu.regs.a = 0x77;
    assert_eq!(cpu.step(&mut bus), 5);
    assert_eq!(bus.log[3], (Read, 0x0202, 0x12));
    assert_eq!(bus.log[4], (Write, 0x12F5, 0x77));

    let (mut cpu, mut bus) = machine::<Wdc65C02>(0x0200, &[0xBD, 0xF0, 0x12]);
    cpu.regs.x = 0x05;
    assert_eq!(
        cpu.step(&mut bus),
        4,
        "a 65C02 read within the page has no dummy cycle"
    );
    let (mut cpu, mut bus) = machine::<Wdc65C02>(0x0200, &[0xBD, 0xF0, 0x12]);
    cpu.regs.x = 0x20;
    assert_eq!(cpu.step(&mut bus), 5);
    assert_eq!(bus.log[3], (Read, 0x0202, 0x12));
}

#[test]
fn the_unstable_stores_use_the_base_address_high_byte_plus_one() {
    // SHY $1200,X: stores Y & ($12 + 1).
    let (mut cpu, mut bus) = machine::<Nmos>(0x0200, &[0x9C, 0x00, 0x12]);
    cpu.regs.x = 0x10;
    cpu.regs.y = 0xFF;
    cpu.step(&mut bus);
    assert_eq!(bus.mem[0x1210], 0x13);
}

// ---- Default bus methods the HuC6280 uses ------------------------------------------------

#[test]
fn the_default_physical_accesses_use_the_low_16_bits() {
    // STA zp on the HuC6280, through the default `write_physical`: logical $2010 is bank 1
    // of the identity mapping, physical $2010.
    let (mut cpu, mut bus) = machine::<Huc6280>(0x4000, &[0x85, 0x10]);
    cpu.set_mpr([0, 1, 2, 3, 4, 5, 6, 7]);
    cpu.regs.a = 0x5A;
    cpu.step(&mut bus);
    assert_eq!(bus.mem[0x2010], 0x5A);

    // CSH: fetch, a dummy read and one internal cycle, which falls back to a read at the top
    // of the address space.
    let (mut cpu, mut bus) = machine::<Huc6280>(0x4000, &[0xD4]);
    cpu.set_mpr([0, 1, 2, 3, 4, 5, 6, 7]);
    assert_eq!(cpu.step(&mut bus), 3);
    assert_eq!(
        bus.log
            .iter()
            .filter(|&&(_, addr, _)| addr == 0xFFFF)
            .count(),
        1
    );
}
