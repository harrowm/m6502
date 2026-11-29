//! Checks the 65C02 against the WDC W65C02S datasheet (the version on
//! westerndesigncenter.com, document "W65C02S 8-bit Microprocessor").
//!
//! The opcode matrix below was read from the datasheet's Table 5-2: 212
//! defined opcodes, each with its mnemonic and addressing mode. The cycle
//! counts come from Table 4-1 (instruction times per addressing mode, with its
//! notes) and Table 7-1 (what differs from the NMOS 6502, including the cycle
//! counts of the undefined opcodes, which are all NOPs).
//!
//! Where the real chip, as recorded by the SingleStepTests, differs from the
//! datasheet, the difference is stated in the test that finds it.

use m6502::disasm::instruction_length;
use m6502::opcodes::{CMOS_OPCODES, Mnemonic, Mode};
use m6502::{Cpu, RamBus, Wdc65C02};

/// Table 5-2: `(opcode, mnemonic, addressing mode)`. The modes are the
/// datasheet's own abbreviations: `a` absolute, `zp` zero page, `A`
/// accumulator, `#` immediate, `i` implied, `s` stack, `r` relative (for
/// `BBRn` and `BBSn`, zero page and then relative).
const DATASHEET_MATRIX: [(u8, &str, &str); 212] = [
    (0x00, "BRK", "s"),
    (0x01, "ORA", "(zp,x)"),
    (0x04, "TSB", "zp"),
    (0x05, "ORA", "zp"),
    (0x06, "ASL", "zp"),
    (0x07, "RMB0", "zp"),
    (0x08, "PHP", "s"),
    (0x09, "ORA", "#"),
    (0x0A, "ASL", "A"),
    (0x0C, "TSB", "a"),
    (0x0D, "ORA", "a"),
    (0x0E, "ASL", "a"),
    (0x0F, "BBR0", "r"),
    (0x10, "BPL", "r"),
    (0x11, "ORA", "(zp),y"),
    (0x12, "ORA", "(zp)"),
    (0x14, "TRB", "zp"),
    (0x15, "ORA", "zp,x"),
    (0x16, "ASL", "zp,x"),
    (0x17, "RMB1", "zp"),
    (0x18, "CLC", "i"),
    (0x19, "ORA", "a,y"),
    (0x1A, "INC", "A"),
    (0x1C, "TRB", "a"),
    (0x1D, "ORA", "a,x"),
    (0x1E, "ASL", "a,x"),
    (0x1F, "BBR1", "r"),
    (0x20, "JSR", "a"),
    (0x21, "AND", "(zp,x)"),
    (0x24, "BIT", "zp"),
    (0x25, "AND", "zp"),
    (0x26, "ROL", "zp"),
    (0x27, "RMB2", "zp"),
    (0x28, "PLP", "s"),
    (0x29, "AND", "#"),
    (0x2A, "ROL", "A"),
    (0x2C, "BIT", "a"),
    (0x2D, "AND", "a"),
    (0x2E, "ROL", "a"),
    (0x2F, "BBR2", "r"),
    (0x30, "BMI", "r"),
    (0x31, "AND", "(zp),y"),
    (0x32, "AND", "(zp)"),
    (0x34, "BIT", "zp,x"),
    (0x35, "AND", "zp,x"),
    (0x36, "ROL", "zp,x"),
    (0x37, "RMB3", "zp"),
    (0x38, "SEC", "i"),
    (0x39, "AND", "a,y"),
    (0x3A, "DEC", "A"),
    (0x3C, "BIT", "a,x"),
    (0x3D, "AND", "a,x"),
    (0x3E, "ROL", "a,x"),
    (0x3F, "BBR3", "r"),
    (0x40, "RTI", "s"),
    (0x41, "EOR", "(zp,x)"),
    (0x45, "EOR", "zp"),
    (0x46, "LSR", "zp"),
    (0x47, "RMB4", "zp"),
    (0x48, "PHA", "s"),
    (0x49, "EOR", "#"),
    (0x4A, "LSR", "A"),
    (0x4C, "JMP", "a"),
    (0x4D, "EOR", "a"),
    (0x4E, "LSR", "a"),
    (0x4F, "BBR4", "r"),
    (0x50, "BVC", "r"),
    (0x51, "EOR", "(zp),y"),
    (0x52, "EOR", "(zp)"),
    (0x55, "EOR", "zp,x"),
    (0x56, "LSR", "zp,x"),
    (0x57, "RMB5", "zp"),
    (0x58, "CLI", "i"),
    (0x59, "EOR", "a,y"),
    (0x5A, "PHY", "s"),
    (0x5D, "EOR", "a,x"),
    (0x5E, "LSR", "a,x"),
    (0x5F, "BBR5", "r"),
    (0x60, "RTS", "s"),
    (0x61, "ADC", "(zp,x)"),
    (0x64, "STZ", "zp"),
    (0x65, "ADC", "zp"),
    (0x66, "ROR", "zp"),
    (0x67, "RMB6", "zp"),
    (0x68, "PLA", "s"),
    (0x69, "ADC", "#"),
    (0x6A, "ROR", "A"),
    (0x6C, "JMP", "(a)"),
    (0x6D, "ADC", "a"),
    (0x6E, "ROR", "a"),
    (0x6F, "BBR6", "r"),
    (0x70, "BVS", "r"),
    (0x71, "ADC", "(zp),y"),
    (0x72, "ADC", "(zp)"),
    (0x74, "STZ", "zp,x"),
    (0x75, "ADC", "zp,x"),
    (0x76, "ROR", "zp,x"),
    (0x77, "RMB7", "zp"),
    (0x78, "SEI", "i"),
    (0x79, "ADC", "a,y"),
    (0x7A, "PLY", "s"),
    (0x7C, "JMP", "(a,x)"),
    (0x7D, "ADC", "a,x"),
    (0x7E, "ROR", "a,x"),
    (0x7F, "BBR7", "r"),
    (0x80, "BRA", "r"),
    (0x81, "STA", "(zp,x)"),
    (0x84, "STY", "zp"),
    (0x85, "STA", "zp"),
    (0x86, "STX", "zp"),
    (0x87, "SMB0", "zp"),
    (0x88, "DEY", "i"),
    (0x89, "BIT", "#"),
    (0x8A, "TXA", "i"),
    (0x8C, "STY", "a"),
    (0x8D, "STA", "a"),
    (0x8E, "STX", "a"),
    (0x8F, "BBS0", "r"),
    (0x90, "BCC", "r"),
    (0x91, "STA", "(zp),y"),
    (0x92, "STA", "(zp)"),
    (0x94, "STY", "zp,x"),
    (0x95, "STA", "zp,x"),
    (0x96, "STX", "zp,y"),
    (0x97, "SMB1", "zp"),
    (0x98, "TYA", "i"),
    (0x99, "STA", "a,y"),
    (0x9A, "TXS", "i"),
    (0x9C, "STZ", "a"),
    (0x9D, "STA", "a,x"),
    (0x9E, "STZ", "a,x"),
    (0x9F, "BBS1", "r"),
    (0xA0, "LDY", "#"),
    (0xA1, "LDA", "(zp,x)"),
    (0xA2, "LDX", "#"),
    (0xA4, "LDY", "zp"),
    (0xA5, "LDA", "zp"),
    (0xA6, "LDX", "zp"),
    (0xA7, "SMB2", "zp"),
    (0xA8, "TAY", "i"),
    (0xA9, "LDA", "#"),
    (0xAA, "TAX", "i"),
    (0xAC, "LDY", "a"),
    (0xAD, "LDA", "a"),
    (0xAE, "LDX", "a"),
    (0xAF, "BBS2", "r"),
    (0xB0, "BCS", "r"),
    (0xB1, "LDA", "(zp),y"),
    (0xB2, "LDA", "(zp)"),
    (0xB4, "LDY", "zp,x"),
    (0xB5, "LDA", "zp,x"),
    (0xB6, "LDX", "zp,y"),
    (0xB7, "SMB3", "zp"),
    (0xB8, "CLV", "i"),
    (0xB9, "LDA", "a,y"),
    (0xBA, "TSX", "i"),
    (0xBC, "LDY", "a,x"),
    (0xBD, "LDA", "a,x"),
    (0xBE, "LDX", "a,y"),
    (0xBF, "BBS3", "r"),
    (0xC0, "CPY", "#"),
    (0xC1, "CMP", "(zp,x)"),
    (0xC4, "CPY", "zp"),
    (0xC5, "CMP", "zp"),
    (0xC6, "DEC", "zp"),
    (0xC7, "SMB4", "zp"),
    (0xC8, "INY", "i"),
    (0xC9, "CMP", "#"),
    (0xCA, "DEX", "i"),
    (0xCB, "WAI", "i"),
    (0xCC, "CPY", "a"),
    (0xCD, "CMP", "a"),
    (0xCE, "DEC", "a"),
    (0xCF, "BBS4", "r"),
    (0xD0, "BNE", "r"),
    (0xD1, "CMP", "(zp),y"),
    (0xD2, "CMP", "(zp)"),
    (0xD5, "CMP", "zp,x"),
    (0xD6, "DEC", "zp,x"),
    (0xD7, "SMB5", "zp"),
    (0xD8, "CLD", "i"),
    (0xD9, "CMP", "a,y"),
    (0xDA, "PHX", "s"),
    (0xDB, "STP", "i"),
    (0xDD, "CMP", "a,x"),
    (0xDE, "DEC", "a,x"),
    (0xDF, "BBS5", "r"),
    (0xE0, "CPX", "#"),
    (0xE1, "SBC", "(zp,x)"),
    (0xE4, "CPX", "zp"),
    (0xE5, "SBC", "zp"),
    (0xE6, "INC", "zp"),
    (0xE7, "SMB6", "zp"),
    (0xE8, "INX", "i"),
    (0xE9, "SBC", "#"),
    (0xEA, "NOP", "i"),
    (0xEC, "CPX", "a"),
    (0xED, "SBC", "a"),
    (0xEE, "INC", "a"),
    (0xEF, "BBS6", "r"),
    (0xF0, "BEQ", "r"),
    (0xF1, "SBC", "(zp),y"),
    (0xF2, "SBC", "(zp)"),
    (0xF5, "SBC", "zp,x"),
    (0xF6, "INC", "zp,x"),
    (0xF7, "SMB7", "zp"),
    (0xF8, "SED", "i"),
    (0xF9, "SBC", "a,y"),
    (0xFA, "PLX", "s"),
    (0xFD, "SBC", "a,x"),
    (0xFE, "INC", "a,x"),
    (0xFF, "BBS7", "r"),
];

fn datasheet_mode(code: &str, mnemonic: &str) -> Mode {
    match code {
        "s" | "i" => Mode::Implied,
        "A" => Mode::Accumulator,
        "#" => Mode::Immediate,
        "a" => Mode::Absolute,
        "a,x" => Mode::AbsoluteX,
        "a,y" => Mode::AbsoluteY,
        "(a)" => Mode::Indirect,
        "(a,x)" => Mode::AbsoluteIndirectX,
        "zp" => Mode::ZeroPage,
        "zp,x" => Mode::ZeroPageX,
        "zp,y" => Mode::ZeroPageY,
        "(zp)" => Mode::ZeroPageIndirect,
        "(zp,x)" => Mode::IndirectX,
        "(zp),y" => Mode::IndirectY,
        "r" if mnemonic.starts_with("BBR") || mnemonic.starts_with("BBS") => Mode::ZeroPageRelative,
        "r" => Mode::Relative,
        other => panic!("unknown datasheet mode {other}"),
    }
}

#[test]
fn every_defined_opcode_matches_the_datasheet_matrix() {
    let mut wrong = Vec::new();
    for &(opcode, mnemonic, code) in &DATASHEET_MATRIX {
        let (ours, our_mode) = CMOS_OPCODES[opcode as usize];
        let want_mode = datasheet_mode(code, mnemonic);
        if ours.to_string() != mnemonic || our_mode != want_mode {
            wrong.push(format!(
                "{opcode:02X}: datasheet {mnemonic} {want_mode:?}, ours {ours} {our_mode:?}"
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn every_opcode_the_datasheet_leaves_out_is_a_nop() {
    // Table 7-1: "All are NOP's (reserved for future use)."
    let defined: Vec<u8> = DATASHEET_MATRIX.iter().map(|&(op, _, _)| op).collect();
    for opcode in 0..=255u8 {
        if defined.contains(&opcode) {
            continue;
        }
        let (mnemonic, _) = CMOS_OPCODES[opcode as usize];
        assert_eq!(mnemonic.to_string(), "NOP", "opcode {opcode:02X}");
    }
}

/// Table 7-1 gives the length and cycles of the undefined opcodes.
#[test]
fn the_undefined_opcodes_have_the_documented_lengths() {
    for opcode in 0..=255u8 {
        if DATASHEET_MATRIX.iter().any(|&(op, _, _)| op == opcode) {
            continue;
        }
        let bytes = match opcode {
            0x02 | 0x22 | 0x42 | 0x62 | 0x82 | 0xC2 | 0xE2 => 2,
            0x44 | 0x54 | 0xD4 | 0xF4 => 2,
            0x5C | 0xDC | 0xFC => 3,
            _ => 1, // X3, and X B
        };
        let (_, mode) = CMOS_OPCODES[opcode as usize];
        let ours = if matches!(CMOS_OPCODES[opcode as usize].0, Mnemonic::NOP1) {
            1
        } else {
            instruction_length(mode)
        };
        assert_eq!(ours, bytes, "opcode {opcode:02X}");
    }
}

/// Cycles for one instruction, on a clear machine: registers and memory are
/// zero, so nothing crosses a page and decimal mode is off.
fn cycles_of(program: &[u8]) -> u64 {
    let mut bus = RamBus::new();
    bus.memory[0x0200..0x0200 + program.len()].copy_from_slice(program);
    let mut cpu = Cpu::<Wdc65C02>::default();
    cpu.regs.pc = 0x0200;
    cpu.step(&mut bus)
}

/// Table 4-1, for each addressing mode: the cycles of an instruction that
/// reads, writes, or reads-modifies-and-writes its operand.
fn datasheet_cycles(mode: Mode, kind: char) -> u64 {
    match (mode, kind) {
        (Mode::Immediate, _) => 2,
        (Mode::ZeroPage, 'r') | (Mode::ZeroPage, 'w') => 3,
        (Mode::ZeroPage, 'm') => 5, // read-modify-write: add 2 (note 3)
        (Mode::ZeroPageX | Mode::ZeroPageY, 'r' | 'w') => 4,
        (Mode::ZeroPageX, 'm') => 6,
        (Mode::Absolute, 'r' | 'w') => 4,
        (Mode::Absolute, 'm') => 6,
        (Mode::AbsoluteX | Mode::AbsoluteY, 'r') => 4, // +1 across a page (note 1)
        (Mode::AbsoluteX | Mode::AbsoluteY, 'w') => 5, // STA abs,X always +1
        (Mode::AbsoluteX, 'm') => 6,
        (Mode::IndirectX, _) => 6,
        (Mode::IndirectY, 'r') => 5,
        (Mode::IndirectY, 'w') => 6,
        (Mode::ZeroPageIndirect, _) => 5,
        (Mode::Accumulator, 'm') => 2,
        other => panic!("no datasheet figure for {other:?}"),
    }
}

#[test]
fn instruction_times_match_the_datasheet() {
    use Mnemonic::*;
    let mut wrong = Vec::new();
    for &(opcode, name, _) in &DATASHEET_MATRIX {
        let (mnemonic, mode) = CMOS_OPCODES[opcode as usize];
        let kind = match mnemonic {
            ADC | AND | BIT | CMP | CPX | CPY | EOR | LDA | LDX | LDY | ORA | SBC => 'r',
            STA | STX | STY | STZ => 'w',
            ASL | LSR | ROL | ROR | INC | DEC | TSB | TRB => 'm',
            _ => continue, // implied, branches, stack and jumps: below
        };
        let want = datasheet_cycles(mode, kind);
        let bytes = instruction_length(mode) as usize;
        let mut program = vec![opcode];
        program.resize(bytes, 0);
        let got = cycles_of(&program);
        if got != want {
            wrong.push(format!("{opcode:02X} {name}: datasheet {want}, ours {got}"));
        }
    }
    // The SingleStepTests (taken from a real chip) have INC abs,X and DEC
    // abs,X at 7 cycles even within a page, where Table 4-1's "read-modify-
    // write adds 2" and Table 7-1's "six cycles" say 6. The shifts do take 6.
    wrong.retain(|line| !(line.starts_with("FE ") || line.starts_with("DE ")));
    assert_eq!(cycles_of(&[0xFE, 0, 0]), 7);
    assert_eq!(cycles_of(&[0xDE, 0, 0]), 7);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn the_other_instruction_times_match_the_datasheet() {
    // Implied, accumulator and stack instructions, and jumps (Table 4-1).
    assert_eq!(cycles_of(&[0xEA]), 2); // NOP, implied
    assert_eq!(cycles_of(&[0x1A]), 2); // INC A
    assert_eq!(cycles_of(&[0xDA]), 3); // PHX
    assert_eq!(cycles_of(&[0x5A]), 3); // PHY
    assert_eq!(cycles_of(&[0xFA]), 4); // PLX
    assert_eq!(cycles_of(&[0x7A]), 4); // PLY
    assert_eq!(cycles_of(&[0x4C, 0, 0]), 3); // JMP a
    assert_eq!(cycles_of(&[0x6C, 0, 0]), 6); // JMP (a): 5 on the NMOS chip
    assert_eq!(cycles_of(&[0x7C, 0, 0]), 6); // JMP (a,x)
    assert_eq!(cycles_of(&[0x20, 0, 0]), 6); // JSR
    assert_eq!(cycles_of(&[0x00, 0]), 7); // BRK
    assert_eq!(cycles_of(&[0x80, 0]), 3); // BRA: taken, same page
}

#[test]
fn the_undefined_opcodes_take_the_documented_cycles() {
    for opcode in [0x02, 0x22, 0x42, 0x62, 0x82, 0xC2, 0xE2] {
        assert_eq!(cycles_of(&[opcode, 0]), 2, "{opcode:02X}");
    }
    for opcode in [0x03, 0x13, 0x0B, 0x1B, 0xEB, 0xFB, 0xBB, 0xB3] {
        assert_eq!(cycles_of(&[opcode]), 1, "{opcode:02X}");
    }
    assert_eq!(cycles_of(&[0x44, 0]), 3);
    for opcode in [0x54, 0xD4, 0xF4] {
        assert_eq!(cycles_of(&[opcode, 0]), 4, "{opcode:02X}");
    }
    for opcode in [0xDC, 0xFC] {
        assert_eq!(cycles_of(&[opcode, 0, 0]), 4, "{opcode:02X}");
    }
    // Table 7-1 says opcode 5C takes 8 cycles. The SingleStepTests, taken from
    // a real chip, have it at 4 (the same as DC and FC), and so do we.
    assert_eq!(cycles_of(&[0x5C, 0, 0]), 4);
}
