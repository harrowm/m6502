//! How the 65C02 differs from the NMOS 6502, one difference per test, each
//! run on both chips so that the contrast is visible. The differences are the
//! ones in the WDC datasheet's Table 7-1. The SingleStepTests pin down every
//! instruction; these cover what happens around interrupts and the
//! well-known behaviours people rely on.

use m6502::{
    Bus, Cpu, Mos65SC02, Nmos, RamBus, Rockwell65C02, Synertek65C02, Variant, Wdc65C02, flags,
};

const START: u16 = 0x0200;

/// RAM that records every access, with an NMI edge that appears on a chosen
/// bus cycle.
struct Traced {
    ram: RamBus,
    log: Vec<(u16, u8, bool)>, // address, value, is_write
    nmi_at: Option<usize>,
}

impl Traced {
    fn new(program: &[u8]) -> Self {
        let mut ram = RamBus::new();
        ram.memory[START as usize..START as usize + program.len()].copy_from_slice(program);
        ram.memory[0xFFFA..0xFFFC].copy_from_slice(&0x4000u16.to_le_bytes()); // NMI
        ram.memory[0xFFFC..0xFFFE].copy_from_slice(&START.to_le_bytes()); // reset
        ram.memory[0xFFFE..0x10000].copy_from_slice(&0x3000u16.to_le_bytes()); // IRQ/BRK
        Traced {
            ram,
            log: Vec::new(),
            nmi_at: None,
        }
    }
}

impl Bus for Traced {
    fn read(&mut self, addr: u16) -> u8 {
        let value = self.ram.read(addr);
        self.log.push((addr, value, false));
        value
    }
    fn write(&mut self, addr: u16, value: u8) {
        self.ram.write(addr, value);
        self.log.push((addr, value, true));
    }
    fn take_nmi_edge(&mut self) -> bool {
        match self.nmi_at {
            Some(cycle) if self.log.len() >= cycle => {
                self.nmi_at = None;
                true
            }
            _ => false,
        }
    }
}

fn start<V: Variant>(bus: &mut Traced) -> Cpu<V> {
    let mut cpu = Cpu::<V>::default();
    cpu.regs.pc = START;
    cpu.regs.sp = 0xFF;
    let _ = bus;
    cpu
}

// ---- Decimal mode ------------------------------------------------------------

/// SED / LDA #$99 / CLC / ADC #$01: 99 + 1 = 100 in BCD, so A = 00 and C = 1.
fn decimal_99_plus_1<V: Variant>() -> (Cpu<V>, u64) {
    let mut bus = Traced::new(&[0xF8, 0xA9, 0x99, 0x18, 0x69, 0x01]);
    let mut cpu = start::<V>(&mut bus);
    for _ in 0..3 {
        cpu.step(&mut bus);
    }
    let cycles = cpu.step(&mut bus);
    (cpu, cycles)
}

#[test]
fn decimal_arithmetic_sets_valid_flags_and_takes_an_extra_cycle_on_the_65c02() {
    let (nmos, nmos_cycles) = decimal_99_plus_1::<Nmos>();
    let (cmos, cmos_cycles) = decimal_99_plus_1::<Wdc65C02>();
    for cpu in [&nmos.regs, &cmos.regs] {
        assert_eq!(cpu.a, 0x00);
        assert!(cpu.flag(flags::CARRY));
    }
    // The NMOS chip takes Z from the binary sum (0x9A), so Z is wrong: the
    // datasheet's "Invalid N, V and Z flags". The 65C02's are valid.
    assert!(!nmos.regs.flag(flags::ZERO));
    assert!(cmos.regs.flag(flags::ZERO));
    assert_eq!((nmos_cycles, cmos_cycles), (2, 3));
}

// ---- Jump indirect ---------------------------------------------------------------

fn jump_indirect<V: Variant>() -> (u16, u64) {
    // JMP ($02FF), where the pointer straddles a page.
    let mut bus = Traced::new(&[0x6C, 0xFF, 0x02]);
    bus.ram.memory[0x02FF] = 0x34;
    bus.ram.memory[0x0200] = 0x12; // where the NMOS chip finds the high byte
    bus.ram.memory[0x0300] = 0x56; // where it should be
    // The program itself sits at $0200, so keep it clear of the pointer.
    bus.ram.memory[0x0200..0x0203].copy_from_slice(&[0x6C, 0xFF, 0x02]);
    let mut cpu = start::<V>(&mut bus);
    let cycles = cpu.step(&mut bus);
    (cpu.regs.pc, cycles)
}

#[test]
fn jmp_indirect_across_a_page_is_fixed_on_the_65c02() {
    // On the NMOS chip the high byte comes from $0200 (which holds the JMP's
    // own opcode, $6C) and takes 5 cycles; the 65C02 reads $0300 in 6.
    assert_eq!(jump_indirect::<Nmos>(), (0x6C34, 5));
    assert_eq!(jump_indirect::<Wdc65C02>(), (0x5634, 6));
}

// ---- Read-modify-write ----------------------------------------------------------------

fn inc_zero_page<V: Variant>() -> Vec<(u16, u8, bool)> {
    let mut bus = Traced::new(&[0xE6, 0x10]); // INC $10
    bus.ram.memory[0x10] = 5;
    let mut cpu = start::<V>(&mut bus);
    cpu.step(&mut bus);
    bus.log.split_off(2) // after the opcode and operand fetches
}

#[test]
fn read_modify_write_reads_twice_on_the_65c02_and_writes_twice_on_the_nmos() {
    // Datasheet Table 7-1: "One read and two write cycles" / "Two read and
    // one write cycle."
    assert_eq!(
        inc_zero_page::<Nmos>(),
        [(0x10, 5, false), (0x10, 5, true), (0x10, 6, true)]
    );
    assert_eq!(
        inc_zero_page::<Wdc65C02>(),
        [(0x10, 5, false), (0x10, 5, false), (0x10, 6, true)]
    );
}

// ---- The D flag ---------------------------------------------------------------------

/// Run `SED` then take an interrupt of the given kind; return the D flag in
/// the handler and in the P pushed on the stack.
fn d_flag_after<V: Variant>(kind: &str) -> (bool, bool) {
    let program: &[u8] = if kind == "brk" {
        &[0xF8, 0x00, 0x00]
    } else {
        &[0xF8, 0xEA, 0xEA]
    };
    let mut bus = Traced::new(program);
    let mut cpu = start::<V>(&mut bus);
    cpu.regs.set_flag(flags::IRQ_DISABLE, false);
    // The interrupt has to be there before the last cycle of the SED, so
    // that it is taken straight after.
    if kind == "nmi" {
        bus.nmi_at = Some(0);
    }
    if kind == "irq" {
        struct Irq(Traced);
        impl Bus for Irq {
            fn read(&mut self, a: u16) -> u8 {
                self.0.read(a)
            }
            fn write(&mut self, a: u16, v: u8) {
                self.0.write(a, v)
            }
            fn irq_asserted(&mut self) -> bool {
                true
            }
        }
        let mut irq = Irq(bus);
        cpu.step(&mut irq); // SED
        cpu.step(&mut irq);
        let pushed = irq.0.ram.memory[0x01FD];
        return (cpu.regs.flag(flags::DECIMAL), pushed & flags::DECIMAL != 0);
    }
    cpu.step(&mut bus); // SED
    cpu.step(&mut bus);
    let pushed = bus.ram.memory[0x01FD];
    (cpu.regs.flag(flags::DECIMAL), pushed & flags::DECIMAL != 0)
}

#[test]
fn interrupts_clear_the_d_flag_on_the_65c02_only() {
    // Datasheet Table 7-1: "Initialized to binary mode (D=0) after reset and
    // interrupts." The copy of P that is pushed still shows D as it was.
    for kind in ["brk", "irq", "nmi"] {
        assert_eq!(d_flag_after::<Nmos>(kind), (true, true), "NMOS {kind}");
        assert_eq!(
            d_flag_after::<Wdc65C02>(kind),
            (false, true),
            "65C02 {kind}"
        );
    }
}

fn d_flag_after_reset<V: Variant>() -> bool {
    let mut bus = Traced::new(&[]);
    let mut cpu = Cpu::<V>::default();
    cpu.regs.set_flag(flags::DECIMAL, true);
    cpu.reset(&mut bus);
    cpu.regs.flag(flags::DECIMAL)
}

#[test]
fn reset_clears_the_d_flag_on_the_65c02_only() {
    assert!(d_flag_after_reset::<Nmos>(), "the NMOS chip leaves D alone");
    assert!(!d_flag_after_reset::<Wdc65C02>());
}

// ---- BRK and NMI ---------------------------------------------------------------------

/// A BRK with an NMI edge arriving while it is being carried out. Returns
/// the PC after the BRK, and the PC and `took_interrupt` after one more step.
fn brk_with_nmi<V: Variant>() -> (u16, u16, bool) {
    let mut bus = Traced::new(&[0x00, 0x00]);
    bus.nmi_at = Some(3); // during the pushes
    let mut cpu = start::<V>(&mut bus);
    cpu.step(&mut bus);
    let after_brk = cpu.regs.pc;
    bus.ram.memory[0x3000] = 0xEA; // the BRK handler: a NOP
    bus.ram.memory[0x4000] = 0xEA; // the NMI handler: a NOP
    cpu.step(&mut bus);
    (after_brk, cpu.regs.pc, cpu.took_interrupt())
}

#[test]
fn an_nmi_during_brk_hijacks_it_on_the_nmos_chip_but_waits_on_the_65c02() {
    // Datasheet Table 7-1: NMOS "Interrupt vector is loaded; BRK vector is
    // ignored." 65C02 "BRK is executed, and then interrupt is executed."
    let (after_brk, then, took) = brk_with_nmi::<Nmos>();
    assert_eq!(after_brk, 0x4000, "the NMOS BRK went to the NMI vector");
    assert_eq!((then, took), (0x4001, false), "and the handler just runs");
    let (after_brk, then, took) = brk_with_nmi::<Wdc65C02>();
    assert_eq!(after_brk, 0x3000, "the 65C02 BRK went to the BRK vector");
    assert_eq!(
        (then, took),
        (0x3001, false),
        "the BRK handler's first instruction runs: an interrupt entry does not poll"
    );
    // ... and the NMI follows it.
}

// ---- BIT and the undefined opcodes ---------------------------------------------------

#[test]
fn bit_immediate_changes_only_the_z_flag() {
    let mut bus = Traced::new(&[0x89, 0xC0]); // BIT #$C0
    let mut cpu = start::<Wdc65C02>(&mut bus);
    cpu.regs.a = 0x3F;
    cpu.regs.set_flag(flags::NEGATIVE, false);
    cpu.regs.set_flag(flags::OVERFLOW, false);
    cpu.step(&mut bus);
    assert!(cpu.regs.flag(flags::ZERO));
    assert!(!cpu.regs.flag(flags::NEGATIVE), "N is left alone");
    assert!(!cpu.regs.flag(flags::OVERFLOW), "V is left alone");
}

#[test]
fn the_undefined_opcodes_are_nops_not_lockups() {
    // $02 locks up the NMOS chip (it needs a reset); on the 65C02 it is a
    // two-byte NOP, as is every opcode that was a JAM.
    let mut bus = Traced::new(&[0x02, 0x55, 0xE8]);
    let mut nmos = start::<Nmos>(&mut bus);
    nmos.step(&mut bus);
    nmos.step(&mut bus);
    assert_eq!(nmos.regs.x, 0, "the NMOS chip is jammed");
    let mut bus = Traced::new(&[0x02, 0x55, 0xE8]);
    let mut cmos = start::<Wdc65C02>(&mut bus);
    cmos.step(&mut bus);
    cmos.step(&mut bus);
    assert_eq!(cmos.regs.x, 1);
    assert_eq!(cmos.regs.pc, START + 3);
}

// ---- The 65C02 makers differ in which extra instructions they have ---------------

/// Run `program` for `steps` instructions on a fresh `V` with `$10` = `memory`.
fn run<V: Variant>(program: &[u8], memory: u8, steps: usize) -> (Cpu<V>, Traced) {
    let mut bus = Traced::new(program);
    bus.ram.memory[0x10] = memory;
    let mut cpu = start::<V>(&mut bus);
    for _ in 0..steps {
        cpu.step(&mut bus);
    }
    (cpu, bus)
}

#[test]
fn wai_and_stp_exist_only_on_the_wdc_chip() {
    // $CB and $DB: WAI and STP on the WDC chip. On the others they are a
    // one-byte and a two-byte NOP, and the program carries on.
    let program = [0xCB, 0xDB, 0x00, 0xE8]; // CB, DB 00, INX
    let (wdc, _) = run::<Wdc65C02>(&program, 0, 3);
    assert_eq!(wdc.regs.pc, START + 1, "the WDC chip is waiting at the WAI");
    let (rockwell, _) = run::<Rockwell65C02>(&program, 0, 3);
    let (synertek, _) = run::<Synertek65C02>(&program, 0, 3);
    let (sc02, _) = run::<Mos65SC02>(&program, 0, 3);
    for cpu in [rockwell.regs, synertek.regs, sc02.regs] {
        assert_eq!((cpu.pc, cpu.x), (START + 4, 1));
    }
}

#[test]
fn the_bit_instructions_exist_on_the_rockwell_and_wdc_chips_only() {
    // RMB0 $10 clears bit 0 of $10.
    let (wdc, bus) = run::<Wdc65C02>(&[0x07, 0x10], 0xFF, 1);
    assert_eq!((bus.ram.memory[0x10], wdc.regs.pc), (0xFE, START + 2));
    let (_, bus) = run::<Rockwell65C02>(&[0x07, 0x10], 0xFF, 1);
    assert_eq!(bus.ram.memory[0x10], 0xFE);
    // On the Synertek chip it is a NOP that leaves memory alone.
    let (synertek, bus) = run::<Synertek65C02>(&[0x07, 0x10], 0xFF, 1);
    assert_eq!((bus.ram.memory[0x10], synertek.regs.pc), (0xFF, START + 2));
    let (sc02, bus) = run::<Mos65SC02>(&[0x07, 0x10], 0xFF, 1);
    assert_eq!((bus.ram.memory[0x10], sc02.regs.pc), (0xFF, START + 2));

    // BBR0 $10,+5 branches when bit 0 is clear.
    let branch = [0x0F, 0x10, 0x05];
    let (wdc, _) = run::<Wdc65C02>(&branch, 0x00, 1);
    assert_eq!(wdc.regs.pc, START + 3 + 5);
    let (synertek, _) = run::<Synertek65C02>(&branch, 0x00, 1);
    assert_eq!(
        synertek.regs.pc,
        START + 3,
        "a three-byte NOP, not a branch"
    );
}

#[test]
fn the_extra_instructions_every_65c02_has_are_on_all_the_makers() {
    // STZ $10: the Rockwell, Synertek and WDC chips all have it.
    let memory = 0xFFu8;
    assert_eq!(
        run::<Wdc65C02>(&[0x64, 0x10], memory, 1).1.ram.memory[0x10],
        0
    );
    assert_eq!(
        run::<Rockwell65C02>(&[0x64, 0x10], memory, 1).1.ram.memory[0x10],
        0
    );
    assert_eq!(
        run::<Synertek65C02>(&[0x64, 0x10], memory, 1).1.ram.memory[0x10],
        0
    );
    assert_eq!(
        run::<Mos65SC02>(&[0x64, 0x10], memory, 1).1.ram.memory[0x10],
        0
    );
}
