//! Small pieces of CPU state that the SingleStepTests do not look at directly: the reset
//! sequence's stack-page reads, the `XAA`/`LXA` magic constant, the HuC6280's mapping
//! registers and clock speed.

use m6502::{Bus, Cpu, Huc6280, Nmos, RamBus, Wdc65C02, flags};

/// RAM that records the address of every read.
struct Reads {
    ram: RamBus,
    reads: Vec<u32>,
}

impl Reads {
    fn new() -> Self {
        Reads {
            ram: RamBus::new(),
            reads: vec![],
        }
    }
}

impl Bus for Reads {
    fn read(&mut self, addr: u16) -> u8 {
        self.reads.push(u32::from(addr));
        self.ram.read(addr)
    }
    fn write(&mut self, addr: u16, value: u8) {
        self.ram.write(addr, value);
    }
    fn read_physical(&mut self, addr: u32) -> u8 {
        self.reads.push(addr);
        self.ram.read(addr as u16)
    }
    fn write_physical(&mut self, addr: u32, value: u8) {
        self.ram.write(addr as u16, value);
    }
}

#[test]
fn reset_reads_the_stack_page_not_page_zero() {
    // The reset sequence is the interrupt sequence with the pushes done as reads, so the
    // three stack reads show where the stack is (the stack pointer starts at $FD).
    let mut bus = Reads::new();
    let mut cpu: Cpu<Nmos> = Cpu::default();
    cpu.reset(&mut bus);
    assert_eq!(
        bus.reads,
        [0x0000, 0x0000, 0x01FD, 0x01FC, 0x01FB, 0xFFFC, 0xFFFD]
    );

    let mut bus = Reads::new();
    let mut cpu: Cpu<Wdc65C02> = Cpu::default();
    cpu.reset(&mut bus);
    assert_eq!(bus.reads[2..5], [0x01FD, 0x01FC, 0x01FB]);
}

#[test]
fn the_huc6280_reset_reads_its_own_stack_page() {
    let mut bus = Reads::new();
    let mut cpu: Cpu<Huc6280> = Cpu::default();
    cpu.set_mpr([0, 1, 2, 3, 4, 5, 6, 7]); // logical = physical
    cpu.reset(&mut bus);
    assert_eq!(bus.reads[2..5], [0x21FD, 0x21FC, 0x21FB]);
}

/// Run `LXA #$FF` with A = 0: the result is the magic constant.
fn lxa_result(mut cpu: Cpu<Nmos>) -> u8 {
    let mut bus = RamBus::new();
    bus.memory[0x0200..0x0202].copy_from_slice(&[0xAB, 0xFF]);
    cpu.regs.pc = 0x0200;
    cpu.regs.a = 0;
    cpu.step(&mut bus);
    assert_eq!(cpu.regs.a, cpu.regs.x);
    cpu.regs.a
}

#[test]
fn the_magic_constant_defaults_to_ee_and_can_be_set() {
    assert_eq!(lxa_result(Cpu::default()), 0xEE);
    for magic in [0x00, 0x01, 0xFF] {
        let mut cpu = Cpu::default();
        cpu.set_magic(magic);
        assert_eq!(lxa_result(cpu), magic);
    }
}

#[cfg(feature = "serde")]
#[test]
fn a_saved_cpu_without_a_magic_constant_gets_the_default() {
    let mut saved = serde_json::to_value(Cpu::<Nmos>::default()).unwrap();
    saved.as_object_mut().unwrap().remove("magic").unwrap();
    let cpu: Cpu<Nmos> = serde_json::from_value(saved).unwrap();
    assert_eq!(lxa_result(cpu), 0xEE);
}

#[test]
fn the_mapping_registers_are_set_and_read_back() {
    let mut cpu: Cpu<Huc6280> = Cpu::default();
    assert_eq!(cpu.mpr(), [0; 8]);
    cpu.set_mpr([0xF8, 1, 2, 3, 4, 5, 6, 7]);
    assert_eq!(cpu.mpr(), [0xF8, 1, 2, 3, 4, 5, 6, 7]);
}

#[test]
fn csh_and_csl_choose_the_clock_speed() {
    let mut bus = RamBus::new();
    bus.memory[0x4000..0x4003].copy_from_slice(&[0xD4, 0x54, 0xD4]); // CSH, CSL, CSH
    let mut cpu: Cpu<Huc6280> = Cpu::default();
    cpu.set_mpr([0, 1, 2, 3, 4, 5, 6, 7]);
    cpu.regs.pc = 0x4000;
    assert!(!cpu.high_speed(), "slow after power-up");
    cpu.step(&mut bus);
    assert!(cpu.high_speed(), "fast after CSH");
    cpu.step(&mut bus);
    assert!(!cpu.high_speed(), "slow after CSL");
    cpu.step(&mut bus);
    assert!(cpu.high_speed());
    cpu.reset(&mut bus);
    assert!(!cpu.high_speed(), "slow after reset");
}

#[test]
fn the_status_register_at_power_up() {
    // I set and the unused bit 5 set, so $24 (the HuC6280's bit 5 is its T flag: clear).
    let want = flags::IRQ_DISABLE | flags::UNUSED;
    assert_eq!(Cpu::<Nmos>::default().regs.p, want);
    assert_eq!(Cpu::<Wdc65C02>::default().regs.p, want);
    assert_eq!(Cpu::<Huc6280>::default().regs.p, flags::IRQ_DISABLE);
}
