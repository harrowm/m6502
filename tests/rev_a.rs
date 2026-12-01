//! The earliest 6502 (before about mid-1976), which had no working `ROR`.
//!
//! Its `ROR` opcodes shift left, shift in a zero, and do not touch the carry:
//! an `ASL` without the carry update. That was measured by Michael Steil on a
//! KIM-1's chip (week 51 of 1975), for `ROR A` only
//! (https://www.pagetable.com/?p=406): the result, N and Z follow the wrong
//! result, and C is the input carry. Nobody has published results for the memory
//! forms or for the `ROR` inside `RRA`, so we assume they do the same; the
//! tests that rely on that say so.
//!
//! Everything else on this chip is the plain NMOS 6502, which the
//! SingleStepTests check (`single_step_tests_nmos_rev_a`, every opcode but the
//! ones that rotate right).

use m6502::{AnyCpu, Cpu, Model, Nmos, NmosRevA, RamBus, Variant, flags};

/// Run `program` once on a fresh chip with the given A and carry.
fn run<V: Variant>(program: &[u8], a: u8, carry: bool) -> (Cpu<V>, RamBus) {
    let mut bus = RamBus::new();
    bus.memory[0x200..0x200 + program.len()].copy_from_slice(program);
    bus.memory[0x10] = a;
    let mut cpu = Cpu::<V>::default();
    cpu.regs.pc = 0x200;
    cpu.regs.a = a;
    cpu.regs.set_flag(flags::CARRY, carry);
    cpu.step(&mut bus);
    (cpu, bus)
}

#[test]
fn ror_a_shifts_left_and_leaves_the_carry_alone() {
    for a in 0..=255u8 {
        for carry in [false, true] {
            let (cpu, _) = run::<NmosRevA>(&[0x6A], a, carry);
            let result = a << 1;
            assert_eq!(cpu.regs.a, result, "A={a:#04x} C={carry}");
            assert_eq!(cpu.regs.flag(flags::CARRY), carry, "C is unchanged");
            assert_eq!(
                cpu.regs.flag(flags::ZERO),
                result == 0,
                "Z follows the result"
            );
            assert_eq!(
                cpu.regs.flag(flags::NEGATIVE),
                result & 0x80 != 0,
                "N follows the result"
            );
        }
    }
}

/// The flag bytes that the article's PHP/PLA program printed, rebuilt from
/// our flags: for each input, `P` as pushed with V, D, I set (as the
/// program left them), B and bit 5 set.
#[test]
fn ror_a_gives_the_flags_the_measurement_found() {
    // (first input, last input, P with C = 0, P with C = 1)
    let table: [(u8, u8, u8, u8); 6] = [
        (0x00, 0x00, 0x7E, 0x7F),
        (0x01, 0x3F, 0x7C, 0x7D),
        (0x40, 0x7F, 0xFC, 0xFD),
        (0x80, 0x80, 0x7E, 0x7F),
        (0x81, 0xBF, 0x7C, 0x7D),
        (0xC0, 0xFF, 0xFC, 0xFD),
    ];
    for (first, last, c0, c1) in table {
        for a in first..=last {
            for (carry, want) in [(false, c0), (true, c1)] {
                let mut bus = RamBus::new();
                bus.memory[0x200] = 0x6A; // ROR A
                bus.memory[0x201] = 0x08; // PHP
                let mut cpu = Cpu::<NmosRevA>::default();
                cpu.regs.pc = 0x200;
                cpu.regs.sp = 0xFF;
                cpu.regs.a = a;
                cpu.regs.p = flags::UNUSED | flags::OVERFLOW | flags::DECIMAL | flags::IRQ_DISABLE;
                cpu.regs.set_flag(flags::CARRY, carry);
                cpu.step(&mut bus);
                cpu.step(&mut bus);
                assert_eq!(bus.memory[0x01FF], want, "A={a:#04x} C={carry}");
            }
        }
    }
}

#[test]
fn the_plain_6502_really_rotates() {
    // The same program on the ordinary chip: ROR A with the carry set.
    let (cpu, _) = run::<Nmos>(&[0x6A], 0x02, true);
    assert_eq!(cpu.regs.a, 0x81);
    assert!(!cpu.regs.flag(flags::CARRY));
}

/// ASSUMED, not measured: the memory forms do what `ROR A` does.
#[test]
fn the_memory_forms_are_assumed_to_do_the_same() {
    // zp, abs, zp,X and abs,X on $10 (X = 0 for the indexed forms).
    for program in [
        &[0x66, 0x10][..],
        &[0x76, 0x10][..],
        &[0x6E, 0x10, 0x00][..],
        &[0x7E, 0x10, 0x00][..],
    ] {
        for value in [0x00u8, 0x01, 0x40, 0x80, 0xFF] {
            for carry in [false, true] {
                let (cpu, bus) = run::<NmosRevA>(program, value, carry);
                let result = value << 1;
                assert_eq!(bus.memory[0x10], result, "{program:02x?} {value:#04x}");
                assert_eq!(cpu.regs.flag(flags::CARRY), carry);
                assert_eq!(cpu.regs.flag(flags::ZERO), result == 0);
                assert_eq!(cpu.regs.flag(flags::NEGATIVE), result & 0x80 != 0);
            }
        }
    }
}

#[test]
fn it_can_be_chosen_at_run_time() {
    let mut cpu = AnyCpu::new(Model::Nmos6502RevA);
    assert_eq!(cpu.model(), Model::Nmos6502RevA);
    let mut bus = RamBus::new();
    bus.memory[0x200] = 0x6A;
    cpu.regs_mut().pc = 0x200;
    cpu.regs_mut().a = 0x01;
    cpu.step(&mut bus);
    assert_eq!(cpu.regs().a, 0x02);
}
