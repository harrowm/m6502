//! What the HuC6280 does with the T flag (bit 5 of P) around interrupts. The
//! SingleStep data has no interrupts, so this follows Charles MacDonald's
//! notes on the PC Engine / TurboGrafx-16, which he tested on a real console: T is clear at power-up, an interrupt pushes P
//! with T as it is and the handler starts with T clear, so `RTI` restores it.

use m6502::{Bus, Cpu, Huc6280, RamBus, flags};

struct Irq {
    ram: RamBus,
    line: bool,
}

impl Bus for Irq {
    fn read(&mut self, addr: u16) -> u8 {
        self.ram.read(addr)
    }
    fn write(&mut self, addr: u16, value: u8) {
        self.ram.write(addr, value)
    }
    fn irq_asserted(&mut self) -> bool {
        self.line
    }
}

const START: usize = 0x4000;
const HANDLER: usize = 0x6000;

/// Run `program`, raise IRQ1 after `before` instructions, and return the CPU,
/// the bus, and the status the interrupt pushed.
fn interrupted_after(program: &[u8], before: usize) -> (Cpu<Huc6280>, Irq, u8) {
    let mut bus = Irq {
        ram: RamBus::new(),
        line: false,
    };
    bus.ram.memory[START..START + program.len()].copy_from_slice(program);
    bus.ram.memory[HANDLER] = 0x40; // RTI
    bus.ram.memory[0xFFF8..0xFFFA].copy_from_slice(&(HANDLER as u16).to_le_bytes());
    let mut cpu: Cpu<Huc6280> = Cpu::default();
    cpu.set_mpr([0, 1, 2, 3, 4, 5, 6, 7]); // logical = physical
    cpu.regs.pc = START as u16;
    cpu.regs.sp = 0xF0;
    cpu.regs.set_flag(flags::IRQ_DISABLE, false);
    for _ in 0..before {
        cpu.step(&mut bus);
    }
    bus.line = true;
    cpu.step(&mut bus); // the instruction that sees the line
    cpu.step(&mut bus); // the interrupt entry
    assert_eq!(cpu.regs.pc, HANDLER as u16, "in the handler");
    assert!(
        !cpu.regs.flag(flags::MEMORY),
        "the handler starts with T clear"
    );
    let pushed = bus.ram.memory[0x2100 + cpu.regs.sp as usize + 1];
    bus.line = false;
    (cpu, bus, pushed)
}

#[test]
fn t_is_clear_at_power_up() {
    let cpu: Cpu<Huc6280> = Cpu::default();
    assert!(!cpu.regs.flag(flags::MEMORY));
    assert!(cpu.regs.flag(flags::IRQ_DISABLE));
}

#[test]
fn an_interrupt_pushes_t_clear_and_rti_keeps_it_clear() {
    let (mut cpu, mut bus, pushed) = interrupted_after(&[0xEA, 0xEA], 0);
    assert_eq!(pushed & flags::MEMORY, 0, "pushed P has T clear");
    assert_eq!(pushed & flags::BREAK, 0, "and B clear");
    cpu.step(&mut bus); // RTI
    assert!(!cpu.regs.flag(flags::MEMORY));
}

#[test]
fn an_interrupt_right_after_set_saves_t_and_rti_restores_it() {
    // SET, then the interrupt: the next instruction after RTI is a SET-prefixed one.
    let (mut cpu, mut bus, pushed) = interrupted_after(&[0xF4, 0xEA, 0xEA], 0);
    assert_ne!(pushed & flags::MEMORY, 0, "pushed P has T set");
    cpu.step(&mut bus); // RTI
    assert!(cpu.regs.flag(flags::MEMORY), "RTI brings T back");
}
