//! The Hudson HuC6280's instructions: the cycle-by-cycle bus traffic, which
//! differs from the 65C02's (many cycles use no bus at all), and the
//! instructions the chip adds. The arithmetic and flags are the shared
//! helpers in `instructions.rs`.
//!
//! The timing here is what the Mesen-generated SingleStepTests data records;
//! `tests/huc6280.rs` runs it.

use super::opcodes::{Access, Mnemonic, Mode};
use super::{Bus, Cpu, Variant, flags};

/// The zero page is logical page `$20`.
fn zp(offset: u8) -> u16 {
    0x2000 | u16::from(offset)
}

/// The VDC's registers are at the bottom of the hardware page (physical bank
/// `$FF`); `ST0`, `ST1` and `ST2` write to them without going through the
/// mapping registers.
const VDC: u32 = 0x1F_E000;

impl<V: Variant> Cpu<V> {
    pub(super) fn huc_instruction(&mut self, bus: &mut impl Bus) {
        let t = self.regs.flag(flags::MEMORY);
        // T lasts for one instruction: SET sets it again.
        self.regs.set_flag(flags::MEMORY, false);
        let opcode = self.fetch_opcode(bus);
        // CLI, SEI and PLP change I after the poll, so the poll saw the old value.
        let changes_i_late = matches!(opcode, 0x58 | 0x78 | 0x28);
        let irq_disable_before = changes_i_late && self.regs.flag(flags::IRQ_DISABLE);
        if !self.huc_special(bus, opcode) {
            let (mnemonic, mode) = V::decode(opcode);
            self.huc_standard(bus, mnemonic, mode, t);
        }
        self.irq_disable_at_poll = if changes_i_late {
            irq_disable_before
        } else {
            self.regs.flag(flags::IRQ_DISABLE)
        };
    }

    /// An implied instruction: a dummy read of the next byte, then the
    /// operation.
    fn huc_implied(&mut self, bus: &mut impl Bus, operation: impl FnOnce(&mut Self)) {
        self.poll(bus);
        self.dummy_read(bus, self.regs.pc);
        operation(self);
    }

    /// The instructions the HuC6280 adds. Returns whether `opcode` was one.
    fn huc_special(&mut self, bus: &mut impl Bus, opcode: u8) -> bool {
        match opcode {
            0x02 => self.huc_swap(bus, |r| (&mut r.x, &mut r.y)), // SXY
            0x22 => self.huc_swap(bus, |r| (&mut r.a, &mut r.x)), // SAX
            0x42 => self.huc_swap(bus, |r| (&mut r.a, &mut r.y)), // SAY
            0x62 => self.huc_implied(bus, |c| c.regs.a = 0),      // CLA
            0x82 => self.huc_implied(bus, |c| c.regs.x = 0),      // CLX
            0xC2 => self.huc_implied(bus, |c| c.regs.y = 0),      // CLY
            0xF4 => self.huc_implied(bus, |c| c.regs.set_flag(flags::MEMORY, true)), // SET
            0xD4 => self.huc_speed(bus, true),                    // CSH
            0x54 => self.huc_speed(bus, false),                   // CSL
            0x03 => self.huc_store_vdc(bus, 0),                   // ST0
            0x13 => self.huc_store_vdc(bus, 2),                   // ST1
            0x23 => self.huc_store_vdc(bus, 3),                   // ST2
            0x43 => self.huc_tma(bus),
            0x53 => self.huc_tam(bus),
            0x44 => self.huc_bsr(bus),
            0x83 | 0xA3 | 0x93 | 0xB3 => self.huc_tst(bus, opcode),
            0x73 | 0xC3 | 0xD3 | 0xE3 | 0xF3 => self.huc_block_transfer(bus, opcode),
            _ => return false,
        }
        true
    }

    /// `SXY`, `SAX` and `SAY`: swap two registers, in three cycles.
    fn huc_swap(
        &mut self,
        bus: &mut impl Bus,
        pick: impl FnOnce(&mut super::Registers) -> (&mut u8, &mut u8),
    ) {
        self.dummy_read(bus, self.regs.pc);
        self.idle_last(bus);
        let (a, b) = pick(&mut self.regs);
        core::mem::swap(a, b);
    }

    /// `CSH` and `CSL`: choose the clock speed; three cycles.
    fn huc_speed(&mut self, bus: &mut impl Bus, high: bool) {
        self.dummy_read(bus, self.regs.pc);
        self.idle_last(bus);
        self.high_speed = high;
    }

    /// `ST0`, `ST1`, `ST2`: store an immediate byte to the VDC.
    fn huc_store_vdc(&mut self, bus: &mut impl Bus, register: u32) {
        let value = self.fetch(bus);
        self.idle(bus);
        self.poll(bus);
        self.cycles += 1;
        bus.write_physical(VDC + register, value);
    }

    /// `TMA`: A gets the mapping register chosen by the mask byte.
    fn huc_tma(&mut self, bus: &mut impl Bus) {
        let mask = self.fetch(bus);
        self.idle(bus);
        self.idle_last(bus);
        // Several bits give the OR of those registers; none leaves A alone.
        if mask != 0 {
            self.regs.a = (0..8)
                .filter(|i| mask >> i & 1 != 0)
                .fold(0, |all, i| all | self.mpr[i]);
        }
    }

    /// `TAM`: the mapping registers chosen by the mask byte get A.
    fn huc_tam(&mut self, bus: &mut impl Bus) {
        let mask = self.fetch(bus);
        self.idle(bus);
        self.idle(bus);
        self.idle_last(bus);
        for i in 0..8 {
            if mask >> i & 1 != 0 {
                self.mpr[i] = self.regs.a;
            }
        }
    }

    /// `BSR`: branch to subroutine.
    fn huc_bsr(&mut self, bus: &mut impl Bus) {
        let offset = self.fetch(bus) as i8;
        self.idle(bus);
        let [low, high] = self.regs.pc.wrapping_sub(1).to_le_bytes();
        self.push(bus, high);
        self.push(bus, low);
        self.idle(bus);
        self.idle(bus);
        self.idle_last(bus);
        self.regs.pc = self.regs.pc.wrapping_add(offset as u16);
    }

    /// `TST #imm, zp / abs / zp,X / abs,X`: set Z, N and V as `BIT` does, from
    /// the immediate mask and the memory byte.
    fn huc_tst(&mut self, bus: &mut impl Bus, opcode: u8) {
        let mask = self.fetch(bus);
        let indexed = opcode == 0xA3 || opcode == 0xB3;
        let address = if opcode == 0x83 || opcode == 0xA3 {
            let offset = self.fetch(bus);
            zp(if indexed {
                offset.wrapping_add(self.regs.x)
            } else {
                offset
            })
        } else {
            let base = self.fetch_u16(bus);
            if indexed {
                base.wrapping_add(u16::from(self.regs.x))
            } else {
                base
            }
        };
        self.idle(bus);
        self.idle(bus);
        let value = self.read(bus, address);
        self.idle_last(bus);
        self.regs.set_flag(flags::ZERO, mask & value == 0);
        self.regs.set_flag(flags::NEGATIVE, value & 0x80 != 0);
        self.regs.set_flag(flags::OVERFLOW, value & 0x40 != 0);
    }

    /// `TII`, `TDD`, `TIN`, `TIA`, `TAI`: copy a block. The registers are
    /// saved on the stack and restored, and each byte takes six cycles.
    fn huc_block_transfer(&mut self, bus: &mut impl Bus, opcode: u8) {
        self.dummy_read(bus, self.regs.pc);
        self.idle(bus);
        let sp = self.regs.sp;
        let (y, a, x) = (self.regs.y, self.regs.a, self.regs.x);
        self.push(bus, y);
        self.push(bus, a);
        self.push(bus, x);
        let mut source = self.fetch_u16(bus);
        let mut destination = self.fetch_u16(bus);
        let mut length = u32::from(self.fetch_u16(bus));
        if length == 0 {
            length = 0x1_0000;
        }
        self.idle(bus);
        self.idle(bus);
        // Which way each address moves: +1, -1, or alternating between two
        // (+1, then -1) or none.
        let mut flip = false;
        for _ in 0..length {
            let value = self.read(bus, source);
            self.idle(bus);
            self.write(bus, destination, value);
            self.idle(bus);
            self.idle(bus);
            self.idle(bus);
            let (source_step, destination_step): (i16, i16) = match opcode {
                0x73 => (1, 1),                         // TII
                0xC3 => (-1, -1),                       // TDD
                0xD3 => (1, 0),                         // TIN
                0xE3 => (1, if flip { -1 } else { 1 }), // TIA
                _ => (if flip { -1 } else { 1 }, 1),    // TAI
            };
            source = source.wrapping_add(source_step as u16);
            destination = destination.wrapping_add(destination_step as u16);
            flip = !flip;
        }
        // Put the registers back.
        self.regs.sp = self.regs.sp.wrapping_add(1);
        self.regs.x = self.read(bus, V::STACK_PAGE | u16::from(self.regs.sp));
        self.regs.sp = self.regs.sp.wrapping_add(1);
        self.regs.a = self.read(bus, V::STACK_PAGE | u16::from(self.regs.sp));
        self.poll(bus);
        self.regs.sp = self.regs.sp.wrapping_add(1);
        self.regs.y = self.read(bus, V::STACK_PAGE | u16::from(self.regs.sp));
        self.regs.sp = sp;
    }

    /// The effective address of a memory operand, with the cycles that work
    /// it out; the data cycle itself is left to the caller.
    fn huc_operand(&mut self, bus: &mut impl Bus, mode: Mode) -> u16 {
        match mode {
            Mode::Immediate => {
                let at = self.regs.pc;
                self.regs.pc = at.wrapping_add(1);
                at
            }
            Mode::ZeroPage => {
                let offset = self.fetch(bus);
                self.idle(bus);
                zp(offset)
            }
            Mode::ZeroPageX | Mode::ZeroPageY => {
                let index = if mode == Mode::ZeroPageX {
                    self.regs.x
                } else {
                    self.regs.y
                };
                let offset = self.fetch(bus);
                self.idle(bus);
                zp(offset.wrapping_add(index))
            }
            Mode::Absolute | Mode::AbsoluteX | Mode::AbsoluteY => {
                let base = self.fetch_u16(bus);
                self.idle(bus);
                match mode {
                    Mode::AbsoluteX => base.wrapping_add(u16::from(self.regs.x)),
                    Mode::AbsoluteY => base.wrapping_add(u16::from(self.regs.y)),
                    _ => base,
                }
            }
            Mode::IndirectX | Mode::IndirectY | Mode::ZeroPageIndirect => {
                let mut offset = self.fetch(bus);
                self.idle(bus);
                if mode == Mode::IndirectX {
                    offset = offset.wrapping_add(self.regs.x);
                }
                let low = self.read(bus, zp(offset));
                let high = self.read(bus, zp(offset.wrapping_add(1)));
                self.idle(bus);
                let base = u16::from_le_bytes([low, high]);
                if mode == Mode::IndirectY {
                    base.wrapping_add(u16::from(self.regs.y))
                } else {
                    base
                }
            }
            other => unreachable!("{other:?} has no memory operand"),
        }
    }

    /// Everything else: the 65C02 set (the Rockwell one, with the bit
    /// instructions), with the HuC6280's timing.
    fn huc_standard(&mut self, bus: &mut impl Bus, mnemonic: Mnemonic, mode: Mode, t: bool) {
        use Mnemonic::*;
        match mnemonic {
            BCC | BCS | BEQ | BNE | BMI | BPL | BVC | BVS | BRA => self.huc_branch(bus, mnemonic),
            BBR(bit) => self.huc_branch_on_bit(bus, bit, false),
            BBS(bit) => self.huc_branch_on_bit(bus, bit, true),
            RMB(bit) => self.huc_modify_bit(bus, bit, false),
            SMB(bit) => self.huc_modify_bit(bus, bit, true),
            JMP => self.huc_jmp(bus, mode),
            JSR => {
                let low = self.fetch(bus);
                self.idle(bus);
                self.push_pc(bus);
                self.poll(bus);
                let high = self.fetch(bus);
                self.idle(bus);
                self.regs.pc = u16::from_le_bytes([low, high]);
            }
            RTS => {
                self.dummy_read(bus, self.regs.pc);
                self.idle(bus);
                let low = self.pull(bus);
                let high = self.pull(bus);
                self.idle(bus);
                self.idle_last(bus);
                self.regs.pc = u16::from_le_bytes([low, high]).wrapping_add(1);
            }
            RTI => {
                self.dummy_read(bus, self.regs.pc);
                self.idle(bus);
                let p = self.pull(bus);
                self.regs.p = p & !flags::BREAK;
                let low = self.pull(bus);
                let high = self.pull(bus);
                self.idle_last(bus);
                self.regs.pc = u16::from_le_bytes([low, high]);
            }
            BRK => {
                self.fetch(bus);
                self.push_pc(bus);
                self.poll_nmi(bus);
                self.push(bus, self.regs.p | flags::BREAK);
                self.jump_through_vector(bus, V::BRK_VECTOR, false);
                self.idle_last(bus);
            }
            PHA | PHX | PHY | PHP => {
                self.dummy_read(bus, self.regs.pc);
                let value = match mnemonic {
                    PHA => self.regs.a,
                    PHX => self.regs.x,
                    PHY => self.regs.y,
                    _ => self.regs.p | flags::BREAK,
                };
                self.push_last(bus, value);
            }
            PLA | PLX | PLY | PLP => {
                self.dummy_read(bus, self.regs.pc);
                self.idle(bus);
                let value = self.pull_last(bus);
                match mnemonic {
                    PLA => {
                        self.regs.a = value;
                        self.regs.set_zero_negative(value);
                    }
                    PLX => {
                        self.regs.x = value;
                        self.regs.set_zero_negative(value);
                    }
                    PLY => {
                        self.regs.y = value;
                        self.regs.set_zero_negative(value);
                    }
                    _ => self.regs.p = value & !flags::BREAK,
                }
            }
            NOP | NOP1 | NOP3 | NOP3Short => self.huc_implied(bus, |_| {}),
            _ if matches!(mode, Mode::Implied | Mode::Accumulator) => {
                // The same operation as everywhere: a dummy read of the next
                // byte, polling first.
                self.register_op(bus, mnemonic);
            }
            _ => self.huc_memory(bus, mnemonic, mode, t),
        }
    }

    /// Instructions with a memory operand.
    fn huc_memory(&mut self, bus: &mut impl Bus, mnemonic: Mnemonic, mode: Mode, t: bool) {
        use Mnemonic::*;
        let address = self.huc_operand(bus, mode);
        match mnemonic.access() {
            Access::Read => {
                let uses_t = t && matches!(mnemonic, ADC | AND | EOR | ORA);
                let decimal = matches!(mnemonic, ADC | SBC) && self.regs.flag(flags::DECIMAL);
                // Decimal arithmetic leaves V alone.
                let overflow = self.regs.flag(flags::OVERFLOW);
                if uses_t {
                    let value = self.read(bus, address);
                    let target = zp(self.regs.x);
                    let memory = self.read(bus, target);
                    self.idle(bus);
                    if decimal {
                        self.idle(bus);
                    }
                    let accumulator = self.regs.a;
                    self.regs.a = memory;
                    self.huc_apply(mnemonic, value);
                    let result = self.regs.a;
                    self.regs.a = accumulator;
                    self.write_last(bus, target, result);
                } else if decimal {
                    let value = self.read(bus, address);
                    self.poll(bus);
                    // The extra cycle is a dummy read, or when T was set (and
                    // meant nothing here) no bus access.
                    if t {
                        self.idle(bus);
                    } else {
                        self.dummy_read(bus, self.regs.pc);
                    }
                    self.huc_apply(mnemonic, value);
                } else {
                    let value = self.read_last(bus, address);
                    self.huc_apply(mnemonic, value);
                }
                if decimal {
                    self.regs.set_flag(flags::OVERFLOW, overflow);
                }
            }
            Access::Write => {
                let value = match mnemonic {
                    STA => self.regs.a,
                    STX => self.regs.x,
                    STY => self.regs.y,
                    _ => 0, // STZ
                };
                self.write_last(bus, address, value);
            }
            Access::ReadModifyWrite => {
                let old = self.read(bus, address);
                self.idle(bus);
                let new = self.modify(mnemonic, old);
                if matches!(mnemonic, TSB | TRB) {
                    // Unlike the 65C02's, these also copy bits 7 and 6 to N and V.
                    self.regs.set_flag(flags::NEGATIVE, old & 0x80 != 0);
                    self.regs.set_flag(flags::OVERFLOW, old & 0x40 != 0);
                }
                self.write_last(bus, address, new);
            }
        }
    }

    /// `apply_read`, except that decimal `SBC` works as on the NMOS chips
    /// (the 65C02's differs in some results).
    fn huc_apply(&mut self, mnemonic: Mnemonic, value: u8) {
        let (a, borrow_in) = (self.regs.a, 1 - i16::from(self.regs.flag(flags::CARRY)));
        self.apply_read(mnemonic, value);
        if mnemonic == Mnemonic::SBC && self.regs.flag(flags::DECIMAL) {
            let mut low = i16::from(a & 0x0F) - i16::from(value & 0x0F) - borrow_in;
            let mut high = i16::from(a >> 4) - i16::from(value >> 4);
            if low < 0 {
                low -= 6;
                high -= 1;
            }
            if high < 0 {
                high -= 6;
            }
            let result = ((high << 4) | (low & 0x0F)) as u8;
            self.regs.a = result;
            self.regs.set_zero_negative(result);
        }
    }

    fn huc_branch(&mut self, bus: &mut impl Bus, mnemonic: Mnemonic) {
        use Mnemonic::*;
        let regs = &self.regs;
        let taken = match mnemonic {
            BPL => !regs.flag(flags::NEGATIVE),
            BMI => regs.flag(flags::NEGATIVE),
            BVC => !regs.flag(flags::OVERFLOW),
            BVS => regs.flag(flags::OVERFLOW),
            BCC => !regs.flag(flags::CARRY),
            BCS => regs.flag(flags::CARRY),
            BNE => !regs.flag(flags::ZERO),
            BEQ => regs.flag(flags::ZERO),
            _ => true, // BRA
        };
        self.poll(bus);
        let offset = self.fetch(bus) as i8;
        if taken {
            // A taken conditional branch does a dummy read; BRA does not.
            if mnemonic == BRA {
                self.idle(bus);
            } else {
                self.dummy_read(bus, self.regs.pc);
            }
            self.idle(bus);
            self.regs.pc = self.regs.pc.wrapping_add(offset as u16);
        }
    }

    fn huc_branch_on_bit(&mut self, bus: &mut impl Bus, bit: u8, branch_if_set: bool) {
        let zero_page = self.fetch(bus);
        self.idle(bus);
        let offset = self.fetch(bus) as i8;
        self.idle(bus);
        self.poll(bus);
        let value = self.read(bus, zp(zero_page));
        let taken = ((value >> bit) & 1 != 0) == branch_if_set;
        if taken {
            self.idle(bus);
            self.idle(bus);
            self.regs.pc = self.regs.pc.wrapping_add(offset as u16);
        }
    }

    fn huc_modify_bit(&mut self, bus: &mut impl Bus, bit: u8, set: bool) {
        let offset = self.fetch(bus);
        self.idle(bus);
        let value = self.read(bus, zp(offset));
        self.idle(bus);
        self.idle(bus);
        let new = if set {
            value | (1 << bit)
        } else {
            value & !(1 << bit)
        };
        self.write_last(bus, zp(offset), new);
    }

    fn huc_jmp(&mut self, bus: &mut impl Bus, mode: Mode) {
        let base = self.fetch_u16(bus);
        match mode {
            Mode::Absolute => {
                self.idle_last(bus);
                self.regs.pc = base;
            }
            _ => {
                let pointer = if mode == Mode::AbsoluteIndirectX {
                    base.wrapping_add(u16::from(self.regs.x))
                } else {
                    base
                };
                self.idle(bus);
                let low = self.read(bus, pointer);
                let high = self.read(bus, pointer.wrapping_add(1));
                self.idle_last(bus);
                self.regs.pc = u16::from_le_bytes([low, high]);
            }
        }
    }
}
