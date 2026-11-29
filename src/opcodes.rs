//! The opcode table: for each of the 256 opcode bytes, what the instruction is
//! and how it finds its operand. Cycle counts are not stored here; they come
//! out of the bus accesses each instruction makes (see `addressing.rs` and
//! `instructions.rs`).

/// How an instruction finds its operand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// No operand (`INX`).
    Implied,
    /// Operates on A (`ASL A`).
    Accumulator,
    /// Operand is the byte after the opcode (`LDA #$12`).
    Immediate,
    ZeroPage,
    /// Zero page plus X, wrapping inside page zero (`LDA $12,X`).
    ZeroPageX,
    ZeroPageY,
    Absolute,
    AbsoluteX,
    AbsoluteY,
    /// Only used by `JMP ($1234)`.
    Indirect,
    /// `LDA ($12,X)`: pointer in zero page at (operand + X).
    IndirectX,
    /// `LDA ($12),Y`: pointer in zero page at operand, then add Y.
    IndirectY,
    /// Branches: signed 8-bit offset from the next instruction.
    Relative,
    /// 65C02 `LDA ($12)`: pointer in zero page, no index.
    ZeroPageIndirect,
    /// 65C02 `JMP ($1234,X)`.
    AbsoluteIndirectX,
    /// 65C02 `BBR`/`BBS`: a zero-page address, then a branch offset.
    ZeroPageRelative,
}

/// Instruction names, including the undocumented NMOS ones and the 65C02's.
#[allow(clippy::upper_case_acronyms)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Mnemonic {
    // Loads, stores and register transfers
    LDA,
    LDX,
    LDY,
    STA,
    STX,
    STY,
    TAX,
    TAY,
    TXA,
    TYA,
    TSX,
    TXS,
    // Stack
    PHA,
    PHP,
    PLA,
    PLP,
    // Arithmetic and logic
    ADC,
    SBC,
    AND,
    ORA,
    EOR,
    CMP,
    CPX,
    CPY,
    BIT,
    // Increments, decrements and shifts
    INC,
    INX,
    INY,
    DEC,
    DEX,
    DEY,
    ASL,
    LSR,
    ROL,
    ROR,
    // Jumps and subroutines
    JMP,
    JSR,
    RTS,
    RTI,
    BRK,
    // Branches
    BCC,
    BCS,
    BEQ,
    BNE,
    BMI,
    BPL,
    BVC,
    BVS,
    // Flags
    CLC,
    CLD,
    CLI,
    CLV,
    SEC,
    SED,
    SEI,
    NOP,
    // Undocumented
    SLO,
    RLA,
    SRE,
    RRA,
    SAX,
    LAX,
    DCP,
    ISC,
    ANC,
    ALR,
    ARR,
    XAA,
    LXA,
    SBX,
    AHX,
    TAS,
    SHX,
    SHY,
    LAS,
    JAM,
    // 65C02
    BRA,
    PHX,
    PHY,
    PLX,
    PLY,
    STZ,
    TRB,
    TSB,
    /// Wait for an interrupt (WDC only).
    WAI,
    /// Stop until reset (WDC only).
    STP,
    /// Reset memory bit `n` (Rockwell and WDC).
    RMB(u8),
    /// Set memory bit `n` (Rockwell and WDC).
    SMB(u8),
    /// Branch if bit `n` is reset (Rockwell and WDC).
    BBR(u8),
    /// Branch if bit `n` is set (Rockwell and WDC).
    BBS(u8),
    /// A NOP that is one byte long and takes one cycle.
    NOP1,
    /// A NOP that is three bytes long and takes four cycles.
    NOP3,
    /// A NOP that is three bytes long and takes three cycles (it only fetches).
    NOP3Short,
}

impl core::fmt::Display for Mnemonic {
    /// The assembler name: `LDA`, `RMB3`, and `NOP` for all the NOPs.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            RMB(n) => write!(f, "RMB{n}"),
            SMB(n) => write!(f, "SMB{n}"),
            BBR(n) => write!(f, "BBR{n}"),
            BBS(n) => write!(f, "BBS{n}"),
            NOP1 | NOP3 | NOP3Short => f.write_str("NOP"),
            other => write!(f, "{other:?}"),
        }
    }
}

use Mnemonic::*;
use Mode::*;

const fn op(mnemonic: Mnemonic, mode: Mode) -> (Mnemonic, Mode) {
    (mnemonic, mode)
}

/// Indexed by opcode byte. Read it as 16 rows of 16: the row is the high
/// nibble of the opcode and the column is the low nibble.
#[rustfmt::skip]
pub const OPCODES: [(Mnemonic, Mode); 256] = [
    // 0x00
    op(BRK, Implied), op(ORA, IndirectX), op(JAM, Implied), op(SLO, IndirectX),
    op(NOP, ZeroPage), op(ORA, ZeroPage), op(ASL, ZeroPage), op(SLO, ZeroPage),
    op(PHP, Implied), op(ORA, Immediate), op(ASL, Accumulator), op(ANC, Immediate),
    op(NOP, Absolute), op(ORA, Absolute), op(ASL, Absolute), op(SLO, Absolute),
    // 0x10
    op(BPL, Relative), op(ORA, IndirectY), op(JAM, Implied), op(SLO, IndirectY),
    op(NOP, ZeroPageX), op(ORA, ZeroPageX), op(ASL, ZeroPageX), op(SLO, ZeroPageX),
    op(CLC, Implied), op(ORA, AbsoluteY), op(NOP, Implied), op(SLO, AbsoluteY),
    op(NOP, AbsoluteX), op(ORA, AbsoluteX), op(ASL, AbsoluteX), op(SLO, AbsoluteX),
    // 0x20
    op(JSR, Absolute), op(AND, IndirectX), op(JAM, Implied), op(RLA, IndirectX),
    op(BIT, ZeroPage), op(AND, ZeroPage), op(ROL, ZeroPage), op(RLA, ZeroPage),
    op(PLP, Implied), op(AND, Immediate), op(ROL, Accumulator), op(ANC, Immediate),
    op(BIT, Absolute), op(AND, Absolute), op(ROL, Absolute), op(RLA, Absolute),
    // 0x30
    op(BMI, Relative), op(AND, IndirectY), op(JAM, Implied), op(RLA, IndirectY),
    op(NOP, ZeroPageX), op(AND, ZeroPageX), op(ROL, ZeroPageX), op(RLA, ZeroPageX),
    op(SEC, Implied), op(AND, AbsoluteY), op(NOP, Implied), op(RLA, AbsoluteY),
    op(NOP, AbsoluteX), op(AND, AbsoluteX), op(ROL, AbsoluteX), op(RLA, AbsoluteX),
    // 0x40
    op(RTI, Implied), op(EOR, IndirectX), op(JAM, Implied), op(SRE, IndirectX),
    op(NOP, ZeroPage), op(EOR, ZeroPage), op(LSR, ZeroPage), op(SRE, ZeroPage),
    op(PHA, Implied), op(EOR, Immediate), op(LSR, Accumulator), op(ALR, Immediate),
    op(JMP, Absolute), op(EOR, Absolute), op(LSR, Absolute), op(SRE, Absolute),
    // 0x50
    op(BVC, Relative), op(EOR, IndirectY), op(JAM, Implied), op(SRE, IndirectY),
    op(NOP, ZeroPageX), op(EOR, ZeroPageX), op(LSR, ZeroPageX), op(SRE, ZeroPageX),
    op(CLI, Implied), op(EOR, AbsoluteY), op(NOP, Implied), op(SRE, AbsoluteY),
    op(NOP, AbsoluteX), op(EOR, AbsoluteX), op(LSR, AbsoluteX), op(SRE, AbsoluteX),
    // 0x60
    op(RTS, Implied), op(ADC, IndirectX), op(JAM, Implied), op(RRA, IndirectX),
    op(NOP, ZeroPage), op(ADC, ZeroPage), op(ROR, ZeroPage), op(RRA, ZeroPage),
    op(PLA, Implied), op(ADC, Immediate), op(ROR, Accumulator), op(ARR, Immediate),
    op(JMP, Indirect), op(ADC, Absolute), op(ROR, Absolute), op(RRA, Absolute),
    // 0x70
    op(BVS, Relative), op(ADC, IndirectY), op(JAM, Implied), op(RRA, IndirectY),
    op(NOP, ZeroPageX), op(ADC, ZeroPageX), op(ROR, ZeroPageX), op(RRA, ZeroPageX),
    op(SEI, Implied), op(ADC, AbsoluteY), op(NOP, Implied), op(RRA, AbsoluteY),
    op(NOP, AbsoluteX), op(ADC, AbsoluteX), op(ROR, AbsoluteX), op(RRA, AbsoluteX),
    // 0x80
    op(NOP, Immediate), op(STA, IndirectX), op(NOP, Immediate), op(SAX, IndirectX),
    op(STY, ZeroPage), op(STA, ZeroPage), op(STX, ZeroPage), op(SAX, ZeroPage),
    op(DEY, Implied), op(NOP, Immediate), op(TXA, Implied), op(XAA, Immediate),
    op(STY, Absolute), op(STA, Absolute), op(STX, Absolute), op(SAX, Absolute),
    // 0x90
    op(BCC, Relative), op(STA, IndirectY), op(JAM, Implied), op(AHX, IndirectY),
    op(STY, ZeroPageX), op(STA, ZeroPageX), op(STX, ZeroPageY), op(SAX, ZeroPageY),
    op(TYA, Implied), op(STA, AbsoluteY), op(TXS, Implied), op(TAS, AbsoluteY),
    op(SHY, AbsoluteX), op(STA, AbsoluteX), op(SHX, AbsoluteY), op(AHX, AbsoluteY),
    // 0xA0
    op(LDY, Immediate), op(LDA, IndirectX), op(LDX, Immediate), op(LAX, IndirectX),
    op(LDY, ZeroPage), op(LDA, ZeroPage), op(LDX, ZeroPage), op(LAX, ZeroPage),
    op(TAY, Implied), op(LDA, Immediate), op(TAX, Implied), op(LXA, Immediate),
    op(LDY, Absolute), op(LDA, Absolute), op(LDX, Absolute), op(LAX, Absolute),
    // 0xB0
    op(BCS, Relative), op(LDA, IndirectY), op(JAM, Implied), op(LAX, IndirectY),
    op(LDY, ZeroPageX), op(LDA, ZeroPageX), op(LDX, ZeroPageY), op(LAX, ZeroPageY),
    op(CLV, Implied), op(LDA, AbsoluteY), op(TSX, Implied), op(LAS, AbsoluteY),
    op(LDY, AbsoluteX), op(LDA, AbsoluteX), op(LDX, AbsoluteY), op(LAX, AbsoluteY),
    // 0xC0
    op(CPY, Immediate), op(CMP, IndirectX), op(NOP, Immediate), op(DCP, IndirectX),
    op(CPY, ZeroPage), op(CMP, ZeroPage), op(DEC, ZeroPage), op(DCP, ZeroPage),
    op(INY, Implied), op(CMP, Immediate), op(DEX, Implied), op(SBX, Immediate),
    op(CPY, Absolute), op(CMP, Absolute), op(DEC, Absolute), op(DCP, Absolute),
    // 0xD0
    op(BNE, Relative), op(CMP, IndirectY), op(JAM, Implied), op(DCP, IndirectY),
    op(NOP, ZeroPageX), op(CMP, ZeroPageX), op(DEC, ZeroPageX), op(DCP, ZeroPageX),
    op(CLD, Implied), op(CMP, AbsoluteY), op(NOP, Implied), op(DCP, AbsoluteY),
    op(NOP, AbsoluteX), op(CMP, AbsoluteX), op(DEC, AbsoluteX), op(DCP, AbsoluteX),
    // 0xE0
    op(CPX, Immediate), op(SBC, IndirectX), op(NOP, Immediate), op(ISC, IndirectX),
    op(CPX, ZeroPage), op(SBC, ZeroPage), op(INC, ZeroPage), op(ISC, ZeroPage),
    op(INX, Implied), op(SBC, Immediate), op(NOP, Implied), op(SBC, Immediate),
    op(CPX, Absolute), op(SBC, Absolute), op(INC, Absolute), op(ISC, Absolute),
    // 0xF0
    op(BEQ, Relative), op(SBC, IndirectY), op(JAM, Implied), op(ISC, IndirectY),
    op(NOP, ZeroPageX), op(SBC, ZeroPageX), op(INC, ZeroPageX), op(ISC, ZeroPageX),
    op(SED, Implied), op(SBC, AbsoluteY), op(NOP, Implied), op(ISC, AbsoluteY),
    op(NOP, AbsoluteX), op(SBC, AbsoluteX), op(INC, AbsoluteX), op(ISC, AbsoluteX),
];

/// The opcode table of the CMOS 65C02 (WDC version, which has every
/// instruction the Rockwell and Synertek parts have, and more). Every opcode
/// does something defined: there are no `JAM`s. The unused ones are NOPs of
/// various lengths.
#[rustfmt::skip]
pub const WDC_OPCODES: [(Mnemonic, Mode); 256] = [
    // 0x00
    op(BRK, Implied), op(ORA, IndirectX), op(NOP, Immediate), op(NOP1, Implied),
    op(TSB, ZeroPage), op(ORA, ZeroPage), op(ASL, ZeroPage), op(RMB(0), ZeroPage),
    op(PHP, Implied), op(ORA, Immediate), op(ASL, Accumulator), op(NOP1, Implied),
    op(TSB, Absolute), op(ORA, Absolute), op(ASL, Absolute), op(BBR(0), ZeroPageRelative),
    // 0x10
    op(BPL, Relative), op(ORA, IndirectY), op(ORA, ZeroPageIndirect), op(NOP1, Implied),
    op(TRB, ZeroPage), op(ORA, ZeroPageX), op(ASL, ZeroPageX), op(RMB(1), ZeroPage),
    op(CLC, Implied), op(ORA, AbsoluteY), op(INC, Accumulator), op(NOP1, Implied),
    op(TRB, Absolute), op(ORA, AbsoluteX), op(ASL, AbsoluteX), op(BBR(1), ZeroPageRelative),
    // 0x20
    op(JSR, Absolute), op(AND, IndirectX), op(NOP, Immediate), op(NOP1, Implied),
    op(BIT, ZeroPage), op(AND, ZeroPage), op(ROL, ZeroPage), op(RMB(2), ZeroPage),
    op(PLP, Implied), op(AND, Immediate), op(ROL, Accumulator), op(NOP1, Implied),
    op(BIT, Absolute), op(AND, Absolute), op(ROL, Absolute), op(BBR(2), ZeroPageRelative),
    // 0x30
    op(BMI, Relative), op(AND, IndirectY), op(AND, ZeroPageIndirect), op(NOP1, Implied),
    op(BIT, ZeroPageX), op(AND, ZeroPageX), op(ROL, ZeroPageX), op(RMB(3), ZeroPage),
    op(SEC, Implied), op(AND, AbsoluteY), op(DEC, Accumulator), op(NOP1, Implied),
    op(BIT, AbsoluteX), op(AND, AbsoluteX), op(ROL, AbsoluteX), op(BBR(3), ZeroPageRelative),
    // 0x40
    op(RTI, Implied), op(EOR, IndirectX), op(NOP, Immediate), op(NOP1, Implied),
    op(NOP, ZeroPage), op(EOR, ZeroPage), op(LSR, ZeroPage), op(RMB(4), ZeroPage),
    op(PHA, Implied), op(EOR, Immediate), op(LSR, Accumulator), op(NOP1, Implied),
    op(JMP, Absolute), op(EOR, Absolute), op(LSR, Absolute), op(BBR(4), ZeroPageRelative),
    // 0x50
    op(BVC, Relative), op(EOR, IndirectY), op(EOR, ZeroPageIndirect), op(NOP1, Implied),
    op(NOP, ZeroPageX), op(EOR, ZeroPageX), op(LSR, ZeroPageX), op(RMB(5), ZeroPage),
    op(CLI, Implied), op(EOR, AbsoluteY), op(PHY, Implied), op(NOP1, Implied),
    op(NOP3, Absolute), op(EOR, AbsoluteX), op(LSR, AbsoluteX), op(BBR(5), ZeroPageRelative),
    // 0x60
    op(RTS, Implied), op(ADC, IndirectX), op(NOP, Immediate), op(NOP1, Implied),
    op(STZ, ZeroPage), op(ADC, ZeroPage), op(ROR, ZeroPage), op(RMB(6), ZeroPage),
    op(PLA, Implied), op(ADC, Immediate), op(ROR, Accumulator), op(NOP1, Implied),
    op(JMP, Indirect), op(ADC, Absolute), op(ROR, Absolute), op(BBR(6), ZeroPageRelative),
    // 0x70
    op(BVS, Relative), op(ADC, IndirectY), op(ADC, ZeroPageIndirect), op(NOP1, Implied),
    op(STZ, ZeroPageX), op(ADC, ZeroPageX), op(ROR, ZeroPageX), op(RMB(7), ZeroPage),
    op(SEI, Implied), op(ADC, AbsoluteY), op(PLY, Implied), op(NOP1, Implied),
    op(JMP, AbsoluteIndirectX), op(ADC, AbsoluteX), op(ROR, AbsoluteX), op(BBR(7), ZeroPageRelative),
    // 0x80
    op(BRA, Relative), op(STA, IndirectX), op(NOP, Immediate), op(NOP1, Implied),
    op(STY, ZeroPage), op(STA, ZeroPage), op(STX, ZeroPage), op(SMB(0), ZeroPage),
    op(DEY, Implied), op(BIT, Immediate), op(TXA, Implied), op(NOP1, Implied),
    op(STY, Absolute), op(STA, Absolute), op(STX, Absolute), op(BBS(0), ZeroPageRelative),
    // 0x90
    op(BCC, Relative), op(STA, IndirectY), op(STA, ZeroPageIndirect), op(NOP1, Implied),
    op(STY, ZeroPageX), op(STA, ZeroPageX), op(STX, ZeroPageY), op(SMB(1), ZeroPage),
    op(TYA, Implied), op(STA, AbsoluteY), op(TXS, Implied), op(NOP1, Implied),
    op(STZ, Absolute), op(STA, AbsoluteX), op(STZ, AbsoluteX), op(BBS(1), ZeroPageRelative),
    // 0xA0
    op(LDY, Immediate), op(LDA, IndirectX), op(LDX, Immediate), op(NOP1, Implied),
    op(LDY, ZeroPage), op(LDA, ZeroPage), op(LDX, ZeroPage), op(SMB(2), ZeroPage),
    op(TAY, Implied), op(LDA, Immediate), op(TAX, Implied), op(NOP1, Implied),
    op(LDY, Absolute), op(LDA, Absolute), op(LDX, Absolute), op(BBS(2), ZeroPageRelative),
    // 0xB0
    op(BCS, Relative), op(LDA, IndirectY), op(LDA, ZeroPageIndirect), op(NOP1, Implied),
    op(LDY, ZeroPageX), op(LDA, ZeroPageX), op(LDX, ZeroPageY), op(SMB(3), ZeroPage),
    op(CLV, Implied), op(LDA, AbsoluteY), op(TSX, Implied), op(NOP1, Implied),
    op(LDY, AbsoluteX), op(LDA, AbsoluteX), op(LDX, AbsoluteY), op(BBS(3), ZeroPageRelative),
    // 0xC0
    op(CPY, Immediate), op(CMP, IndirectX), op(NOP, Immediate), op(NOP1, Implied),
    op(CPY, ZeroPage), op(CMP, ZeroPage), op(DEC, ZeroPage), op(SMB(4), ZeroPage),
    op(INY, Implied), op(CMP, Immediate), op(DEX, Implied), op(WAI, Implied),
    op(CPY, Absolute), op(CMP, Absolute), op(DEC, Absolute), op(BBS(4), ZeroPageRelative),
    // 0xD0
    op(BNE, Relative), op(CMP, IndirectY), op(CMP, ZeroPageIndirect), op(NOP1, Implied),
    op(NOP, ZeroPageX), op(CMP, ZeroPageX), op(DEC, ZeroPageX), op(SMB(5), ZeroPage),
    op(CLD, Implied), op(CMP, AbsoluteY), op(PHX, Implied), op(STP, Implied),
    op(NOP3, Absolute), op(CMP, AbsoluteX), op(DEC, AbsoluteX), op(BBS(5), ZeroPageRelative),
    // 0xE0
    op(CPX, Immediate), op(SBC, IndirectX), op(NOP, Immediate), op(NOP1, Implied),
    op(CPX, ZeroPage), op(SBC, ZeroPage), op(INC, ZeroPage), op(SMB(6), ZeroPage),
    op(INX, Implied), op(SBC, Immediate), op(NOP, Implied), op(NOP1, Implied),
    op(CPX, Absolute), op(SBC, Absolute), op(INC, Absolute), op(BBS(6), ZeroPageRelative),
    // 0xF0
    op(BEQ, Relative), op(SBC, IndirectY), op(SBC, ZeroPageIndirect), op(NOP1, Implied),
    op(NOP, ZeroPageX), op(SBC, ZeroPageX), op(INC, ZeroPageX), op(SMB(7), ZeroPage),
    op(SED, Implied), op(SBC, AbsoluteY), op(PLX, Implied), op(NOP1, Implied),
    op(NOP3, Absolute), op(SBC, AbsoluteX), op(INC, AbsoluteX), op(BBS(7), ZeroPageRelative),
];

/// The WDC table under its older name: the one the datasheet describes.
pub const CMOS_OPCODES: [(Mnemonic, Mode); 256] = WDC_OPCODES;

/// The Rockwell 65C02: the WDC chip without `WAI` and `STP`.
pub const ROCKWELL_OPCODES: [(Mnemonic, Mode); 256] = without(WDC_OPCODES, true, false);

/// The Synertek 65C02 (also sold as the 65SC02): without `WAI` and `STP`, and
/// without the bit instructions `RMB`, `SMB`, `BBR` and `BBS` either.
pub const SYNERTEK_OPCODES: [(Mnemonic, Mode); 256] = without(WDC_OPCODES, false, false);

/// `table` with the instructions a chip lacks replaced by what the real chip
/// does with those opcodes (the SingleStepTests show it): NOPs of various
/// shapes. `WAI` and `STP` ($CB and $DB) become a NOP and a two-byte NOP; the
/// bit instructions, in the $x7 and $xF columns, become NOPs whose shape
/// depends on the row.
const fn without(
    mut table: [(Mnemonic, Mode); 256],
    bit_instructions: bool,
    wai_and_stp: bool,
) -> [(Mnemonic, Mode); 256] {
    if !wai_and_stp {
        table[0xCB] = (NOP, Implied);
        table[0xDB] = (NOP, ZeroPageX);
    }
    if !bit_instructions {
        let mut row = 0;
        while row < 16 {
            let even = row % 2 == 0;
            table[row * 16 + 0x7] = if even {
                (NOP, ZeroPage)
            } else {
                (NOP, ZeroPageX)
            };
            table[row * 16 + 0xF] = if even {
                (NOP3Short, Absolute)
            } else {
                (NOP3, Absolute)
            };
            row += 1;
        }
    }
    table
}

/// What an instruction does with the memory location it addresses. This
/// decides the exact sequence of bus cycles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Reads the operand (`LDA`, `ADC`, ...).
    Read,
    /// Only writes it (`STA`, ...).
    Write,
    /// Reads, then writes a modified value back (`INC`, `ASL`, ...).
    ReadModifyWrite,
}

impl Mnemonic {
    /// Only meaningful for instructions that use a memory operand.
    pub fn access(self) -> Access {
        match self {
            STA | STX | STY | SAX | AHX | TAS | SHX | SHY | STZ => Access::Write,
            INC | DEC | ASL | LSR | ROL | ROR | SLO | RLA | SRE | RRA | DCP | ISC | TRB | TSB
            | RMB(_) | SMB(_) => Access::ReadModifyWrite,
            _ => Access::Read,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The tables are built when the crate is compiled, so the code that builds
    // them never runs in a test unless it is called here too.
    #[test]
    fn the_tables_can_be_built_at_run_time_too() {
        assert_eq!(op(LDA, Immediate), (LDA, Immediate));
        assert_eq!(without(WDC_OPCODES, true, true), WDC_OPCODES);
        assert_eq!(without(WDC_OPCODES, true, false), ROCKWELL_OPCODES);
        assert_eq!(without(WDC_OPCODES, false, false), SYNERTEK_OPCODES);
    }

    #[test]
    fn what_the_chips_without_the_bit_instructions_do_with_their_opcodes() {
        // Each row's $x7 is a NOP that reads a zero-page byte (rows 0, 2, ...) or
        // an indexed one (rows 1, 3, ...); each $xF a three-byte NOP.
        assert_eq!(SYNERTEK_OPCODES[0x07], (NOP, ZeroPage));
        assert_eq!(SYNERTEK_OPCODES[0x17], (NOP, ZeroPageX));
        assert_eq!(SYNERTEK_OPCODES[0x0F], (NOP3Short, Absolute));
        assert_eq!(SYNERTEK_OPCODES[0x1F], (NOP3, Absolute));
        assert_eq!(ROCKWELL_OPCODES[0x07], WDC_OPCODES[0x07]);
        // WAI and STP are the WDC chip's alone.
        assert_eq!(WDC_OPCODES[0xCB], (WAI, Implied));
        assert_eq!(ROCKWELL_OPCODES[0xCB], (NOP, Implied));
        assert_eq!(SYNERTEK_OPCODES[0xDB], (NOP, ZeroPageX));
    }
}
