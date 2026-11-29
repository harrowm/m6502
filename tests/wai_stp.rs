//! `WAI` and `STP`, the two instructions only the WDC 65C02 has.
//!
//! Neither the SingleStepTests (which test one instruction at a time and leave
//! these two out) nor Dormann's tests (built without them) cover them, so they
//! are tested here against what the datasheet says:
//!
//! * `WAI` "pulls RDY low": the processor stops until an interrupt arrives. An
//!   NMI or an IRQ with interrupts enabled is taken, and returns to the
//!   instruction after the `WAI`. An IRQ with interrupts masked still ends the
//!   wait, and the program carries on with the next instruction.
//! * `STP` stops the processor until it is reset; interrupts do nothing.
//! * Both are one byte and three cycles (the datasheet's Table 6-4 footnotes
//!   and the opcode matrix).

use m6502::{Bus, Cpu, RamBus, Wdc65C02};

const START: u16 = 0x0200;
const IRQ_HANDLER: u16 = 0x0300;
const NMI_HANDLER: u16 = 0x0400;

/// RAM with an IRQ line and NMI edges the test controls.
struct Pins {
    ram: RamBus,
    irq: bool,
    nmi_edges: u32,
}

impl Bus for Pins {
    fn read(&mut self, addr: u16) -> u8 {
        self.ram.read(addr)
    }
    fn write(&mut self, addr: u16, value: u8) {
        self.ram.write(addr, value)
    }
    fn irq_asserted(&mut self) -> bool {
        self.irq
    }
    fn take_nmi_edge(&mut self) -> bool {
        let seen = self.nmi_edges > 0;
        self.nmi_edges = self.nmi_edges.saturating_sub(1);
        seen
    }
}

/// A machine with `program` at `START`, handlers that leave a mark in memory
/// (`$10` = 1 for IRQ, `$11` = 2 for NMI) and return, and a CPU that has been
/// reset.
fn machine(program: &[u8]) -> (Cpu<Wdc65C02>, Pins) {
    let mut ram = RamBus::new();
    let m = &mut ram.memory;
    m[START as usize..START as usize + program.len()].copy_from_slice(program);
    // IRQ handler: LDA #1 / STA $10 / RTI.  NMI handler: LDA #2 / STA $11 / RTI.
    m[IRQ_HANDLER as usize..][..5].copy_from_slice(&[0xA9, 0x01, 0x85, 0x10, 0x40]);
    m[NMI_HANDLER as usize..][..5].copy_from_slice(&[0xA9, 0x02, 0x85, 0x11, 0x40]);
    m[0xFFFA..0xFFFC].copy_from_slice(&NMI_HANDLER.to_le_bytes());
    m[0xFFFC..0xFFFE].copy_from_slice(&START.to_le_bytes());
    m[0xFFFE..0x10000].copy_from_slice(&IRQ_HANDLER.to_le_bytes());
    let mut bus = Pins {
        ram,
        irq: false,
        nmi_edges: 0,
    };
    let mut cpu = Cpu::<Wdc65C02>::default();
    cpu.reset(&mut bus);
    (cpu, bus)
}

const WAI: u8 = 0xCB;
const STP: u8 = 0xDB;
const INX: u8 = 0xE8;
const CLI: u8 = 0x58;
const SEI: u8 = 0x78;

// ---- WAI -------------------------------------------------------------------

#[test]
fn wai_takes_three_cycles_and_then_the_processor_idles() {
    let (mut cpu, mut bus) = machine(&[WAI, INX]);
    assert_eq!(cpu.step(&mut bus), 3);
    assert_eq!(cpu.regs.pc, START + 1);
    // Waiting: nothing runs, one idle cycle per step.
    for _ in 0..20 {
        assert_eq!(cpu.step(&mut bus), 1);
        assert_eq!(cpu.regs.pc, START + 1);
        assert_eq!(cpu.regs.x, 0, "the INX must not run while waiting");
        assert!(!cpu.took_interrupt());
    }
}

#[test]
fn an_nmi_ends_the_wait_and_returns_after_the_wai() {
    let (mut cpu, mut bus) = machine(&[WAI, INX]);
    cpu.step(&mut bus); // WAI
    cpu.step(&mut bus); // idle
    bus.nmi_edges = 1;
    cpu.step(&mut bus);
    assert!(cpu.took_interrupt());
    assert_eq!(cpu.regs.pc, NMI_HANDLER);
    for _ in 0..4 {
        cpu.step(&mut bus); // LDA, STA, RTI, ...
    }
    assert_eq!(bus.ram.memory[0x11], 2, "the NMI handler ran");
    assert_eq!(
        cpu.regs.x, 1,
        "and the INX after the WAI ran once it returned"
    );
    assert_eq!(cpu.regs.pc, START + 2);
}

#[test]
fn an_nmi_is_taken_even_with_interrupts_masked() {
    let (mut cpu, mut bus) = machine(&[SEI, WAI, INX]);
    cpu.step(&mut bus);
    cpu.step(&mut bus);
    bus.nmi_edges = 1;
    cpu.step(&mut bus);
    assert!(cpu.took_interrupt());
    assert_eq!(cpu.regs.pc, NMI_HANDLER);
}

#[test]
fn an_irq_with_interrupts_enabled_is_taken_and_returns_after_the_wai() {
    let (mut cpu, mut bus) = machine(&[CLI, WAI, INX]);
    cpu.step(&mut bus); // CLI
    cpu.step(&mut bus); // WAI
    cpu.step(&mut bus); // idle
    bus.irq = true;
    cpu.step(&mut bus);
    assert!(cpu.took_interrupt());
    assert_eq!(cpu.regs.pc, IRQ_HANDLER);
    bus.irq = false; // the handler has dealt with the device
    for _ in 0..4 {
        cpu.step(&mut bus);
    }
    assert_eq!(bus.ram.memory[0x10], 1);
    assert_eq!(cpu.regs.x, 1);
    assert_eq!(cpu.regs.pc, START + 3);
}

#[test]
fn an_irq_with_interrupts_masked_ends_the_wait_without_vectoring() {
    let (mut cpu, mut bus) = machine(&[SEI, WAI, INX, INX]);
    cpu.step(&mut bus); // SEI
    cpu.step(&mut bus); // WAI
    cpu.step(&mut bus); // idle
    bus.irq = true;
    // The wait ends and the next instruction (INX) runs, in the same step.
    cpu.step(&mut bus);
    assert!(!cpu.took_interrupt());
    assert_eq!(cpu.regs.x, 1);
    assert_eq!(cpu.regs.pc, START + 3);
    assert_eq!(bus.ram.memory[0x10], 0, "the IRQ handler must not run");
    // And it is not waiting any more.
    cpu.step(&mut bus);
    assert_eq!(cpu.regs.x, 2);
}

#[test]
fn an_interrupt_already_waiting_ends_the_wait_at_once() {
    let (mut cpu, mut bus) = machine(&[CLI, WAI, INX]);
    cpu.step(&mut bus); // CLI
    cpu.step(&mut bus); // WAI
    bus.nmi_edges = 1;
    cpu.step(&mut bus);
    assert!(
        cpu.took_interrupt(),
        "an NMI that arrived with the WAI is taken"
    );
}

#[test]
fn reset_ends_the_wait() {
    let (mut cpu, mut bus) = machine(&[WAI, INX]);
    cpu.step(&mut bus);
    cpu.step(&mut bus);
    cpu.reset(&mut bus);
    assert_eq!(cpu.regs.pc, START);
    cpu.step(&mut bus); // the WAI again, not an idle cycle
    assert_eq!(cpu.regs.pc, START + 1);
}

// ---- STP -------------------------------------------------------------------

#[test]
fn stp_takes_three_cycles_and_then_nothing_runs() {
    let (mut cpu, mut bus) = machine(&[STP, INX]);
    assert_eq!(cpu.step(&mut bus), 3);
    assert_eq!(cpu.regs.pc, START + 1);
    for _ in 0..20 {
        cpu.step(&mut bus);
        assert_eq!(cpu.regs.pc, START + 1);
        assert_eq!(cpu.regs.x, 0, "the INX must not run after STP");
    }
}

#[test]
fn interrupts_do_nothing_to_a_stopped_processor() {
    let (mut cpu, mut bus) = machine(&[CLI, STP, INX]);
    cpu.step(&mut bus); // CLI
    cpu.step(&mut bus); // STP
    bus.irq = true;
    bus.nmi_edges = 3;
    for _ in 0..20 {
        cpu.step(&mut bus);
        assert!(!cpu.took_interrupt());
    }
    assert_eq!(cpu.regs.pc, START + 2);
    assert_eq!(bus.ram.memory[0x10], 0, "no IRQ handler");
    assert_eq!(bus.ram.memory[0x11], 0, "no NMI handler");
}

#[test]
fn only_a_reset_restarts_a_stopped_processor() {
    let (mut cpu, mut bus) = machine(&[STP, INX]);
    cpu.step(&mut bus);
    cpu.step(&mut bus);
    cpu.reset(&mut bus);
    assert_eq!(cpu.regs.pc, START);
    cpu.step(&mut bus); // STP again
    assert_eq!(cpu.regs.pc, START + 1);
    // A different program after another reset runs normally.
    bus.ram.memory[START as usize] = INX;
    cpu.reset(&mut bus);
    cpu.step(&mut bus);
    assert_eq!(cpu.regs.x, 1);
}

// ---- The NMOS chip has neither ----------------------------------------------

#[test]
fn on_the_nmos_chip_those_opcodes_are_not_wai_and_stp() {
    // $CB and $DB are the undocumented SBX #imm (two bytes) and DCP abs,Y
    // (three bytes) on the NMOS 6502; they must not wait or stop it.
    let mut ram = RamBus::new();
    ram.memory[START as usize..START as usize + 5].copy_from_slice(&[WAI, 0x00, STP, 0x10, 0x00]);
    ram.memory[0xFFFC..0xFFFE].copy_from_slice(&START.to_le_bytes());
    let mut cpu = Cpu::new();
    cpu.reset(&mut ram);
    cpu.step(&mut ram);
    cpu.step(&mut ram);
    assert_eq!(
        cpu.regs.pc,
        START + 5,
        "they ran as SBX and DCP, 2 + 3 bytes"
    );
}

// ---- Saving a waiting processor ------------------------------------------------

#[cfg(feature = "serde")]
#[test]
fn a_waiting_processor_survives_being_saved_and_restored() {
    let (mut cpu, mut bus) = machine(&[WAI, INX]);
    cpu.step(&mut bus);
    let saved = serde_json::to_string(&cpu).unwrap();
    let mut restored: Cpu<Wdc65C02> = serde_json::from_str(&saved).unwrap();
    for _ in 0..5 {
        restored.step(&mut bus);
        assert_eq!(restored.regs.x, 0, "still waiting after the restore");
    }
    bus.nmi_edges = 1;
    restored.step(&mut bus);
    assert!(restored.took_interrupt());
}
