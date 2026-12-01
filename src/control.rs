//! Instructions that change the flow of control or use the stack:
//! branches, jumps, subroutines, `BRK`, `RTI`, interrupts and `JAM`.

use super::opcodes::{Mnemonic, Mode};
use super::{Bus, Cpu, Variant, flags};

impl<V: Variant> Cpu<V> {
    /// Relative branches. 2 cycles if not taken, 3 if taken, 4 if taken and
    /// the destination is on a different page.
    #[inline(always)]
    pub(super) fn branch(&mut self, bus: &mut impl Bus, mnemonic: Mnemonic) {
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
            BRA => true,
            _ => unreachable!("{mnemonic:?} is not a branch"),
        };
        // The chip polls for interrupts before the operand fetch, and (for a
        // taken branch) not again before the add-offset cycle. A page crossing
        // adds a poll before the fix-up cycle.
        self.poll(bus);
        let offset = self.fetch(bus) as i8;
        if !taken {
            return;
        }
        // Taken: spend a cycle adding the offset to PC's low byte.
        self.dummy_read(bus, self.regs.pc);
        let target = self.regs.pc.wrapping_add(offset as u16);
        if (target ^ self.regs.pc) & 0xFF00 != 0 {
            // The high byte was wrong for that read; fixing it costs a cycle.
            self.poll_again(bus);
            self.dummy_read(bus, (self.regs.pc & 0xFF00) | (target & 0x00FF));
        }
        self.regs.pc = target;
    }

    #[inline(always)]
    pub(super) fn jmp(&mut self, bus: &mut impl Bus, mode: Mode) {
        let low_byte = self.fetch(bus);
        if mode == Mode::Absolute {
            let high_byte = self.fetch_last(bus);
            self.regs.pc = u16::from_le_bytes([low_byte, high_byte]);
            return;
        }
        let target = u16::from_le_bytes([low_byte, self.fetch(bus)]);
        self.regs.pc = if mode == Mode::AbsoluteIndirectX {
            // 65C02 `JMP (a,X)`: the pointer is at the operand plus X.
            self.dummy_read(bus, self.regs.pc.wrapping_sub(2));
            let pointer = target.wrapping_add(self.regs.x as u16);
            let low = self.read(bus, pointer);
            let high = self.read_last(bus, pointer.wrapping_add(1));
            u16::from_le_bytes([low, high])
        } else if mode == Mode::Indirect && V::CMOS {
            // The 65C02 fixes the page-wrap bug, at the cost of a cycle.
            let low = self.read(bus, target);
            // It still reads the address the NMOS chip would have used (the
            // one that wraps within the page), then the right one.
            self.dummy_read(bus, (target & 0xFF00) | (target.wrapping_add(1) & 0x00FF));
            let high = self.read_last(bus, target.wrapping_add(1));
            u16::from_le_bytes([low, high])
        } else {
            // Hardware bug: the pointer's high byte is read without carrying
            // into the next page, so `JMP ($12FF)` reads $12FF and $1200.
            let low = self.read(bus, target);
            let high_addr = (target & 0xFF00) | (target.wrapping_add(1) & 0x00FF);
            let high = self.read_last(bus, high_addr);
            u16::from_le_bytes([low, high])
        };
    }

    #[inline(always)]
    pub(super) fn jsr(&mut self, bus: &mut impl Bus) {
        let low = self.fetch(bus);
        self.dummy_read(bus, V::STACK_PAGE | self.regs.sp as u16);
        // The pushed address is that of the *last byte* of the JSR instruction.
        self.push_pc(bus);
        let high = self.fetch_last(bus);
        self.regs.pc = u16::from_le_bytes([low, high]);
    }

    #[inline(always)]
    pub(super) fn rts(&mut self, bus: &mut impl Bus) {
        self.dummy_read(bus, self.regs.pc);
        self.dummy_read(bus, V::STACK_PAGE | self.regs.sp as u16);
        let low = self.pull(bus);
        let high = self.pull(bus);
        self.regs.pc = u16::from_le_bytes([low, high]);
        // RTS returns to the last byte of the JSR, so step past it.
        self.dummy_read_last(bus, self.regs.pc);
        self.regs.pc = self.regs.pc.wrapping_add(1);
    }

    #[inline(always)]
    pub(super) fn rti(&mut self, bus: &mut impl Bus) {
        self.dummy_read(bus, self.regs.pc);
        self.dummy_read(bus, V::STACK_PAGE | self.regs.sp as u16);
        let pulled = self.pull(bus);
        self.regs.p = Self::status_from_stack(pulled);
        let low = self.pull(bus);
        let high = self.pull_last(bus);
        self.regs.pc = u16::from_le_bytes([low, high]);
    }

    #[inline(always)]
    pub(super) fn stack_op(&mut self, bus: &mut impl Bus, mnemonic: Mnemonic) {
        self.dummy_read(bus, self.regs.pc);
        match mnemonic {
            Mnemonic::PHA => self.push_last(bus, self.regs.a),
            Mnemonic::PHX => self.push_last(bus, self.regs.x),
            Mnemonic::PHY => self.push_last(bus, self.regs.y),
            Mnemonic::PHP => self.push_last(bus, self.regs.p | flags::BREAK | flags::UNUSED),
            Mnemonic::PLA | Mnemonic::PLP | Mnemonic::PLX | Mnemonic::PLY => {
                // Pulling costs an extra cycle while SP is incremented.
                self.dummy_read(bus, V::STACK_PAGE | self.regs.sp as u16);
                let value = self.pull_last(bus);
                match mnemonic {
                    Mnemonic::PLP => self.regs.p = Self::status_from_stack(value),
                    Mnemonic::PLX => self.regs.x = value,
                    Mnemonic::PLY => self.regs.y = value,
                    _ => self.regs.a = value,
                }
                if mnemonic != Mnemonic::PLP {
                    self.regs.set_zero_negative(value);
                }
            }
            _ => unreachable!("{mnemonic:?} is not a stack instruction"),
        }
    }

    // ---- Interrupts -------------------------------------------------------

    /// `BRK`: a software interrupt. It is a 2-byte instruction; the byte after
    /// the opcode is skipped over (it is meant as a "reason" code).
    pub(super) fn brk(&mut self, bus: &mut impl Bus) {
        self.fetch(bus);
        self.push_pc(bus);
        // The vector is chosen from the NMI state before the P push cycle.
        self.poll_nmi(bus);
        self.push(bus, self.regs.p | flags::BREAK | flags::UNUSED);
        // On the 65C02 an NMI that arrives now does not hijack the BRK: the
        // BRK is carried out, then the NMI is taken.
        self.jump_through_vector(bus, V::BRK_VECTOR, !V::CMOS);
    }

    /// Hardware interrupt entry (IRQ or NMI): 7 cycles, like `BRK` but with
    /// the B flag clear in the pushed status and no operand byte skipped.
    pub(super) fn enter_interrupt(&mut self, bus: &mut impl Bus, vector: u16) {
        self.dummy_read(bus, self.regs.pc);
        self.dummy_read(bus, self.regs.pc);
        self.push_pc(bus);
        self.poll_nmi(bus);
        // Bit 5 is always 1 in the status the other chips push. On the
        // HuC6280 it is the T flag: the interrupt saves it as it is (set only
        // if the interrupt follows a `SET`), so `RTI` can bring it back, and
        // the handler starts with it clear (Charles MacDonald's notes).
        let status = if V::HUC {
            self.regs.p
        } else {
            self.regs.p | flags::UNUSED
        };
        self.push(bus, status & !flags::BREAK);
        if V::HUC {
            self.regs.set_flag(flags::MEMORY, false);
        }
        self.jump_through_vector(bus, vector, true);
    }

    /// B and the unused bit are not real flags, so pulling P ignores B and
    /// always reads the unused bit as 1.
    fn status_from_stack(value: u8) -> u8 {
        (value & !flags::BREAK) | flags::UNUSED
    }

    pub(super) fn push_pc(&mut self, bus: &mut impl Bus) {
        let [low, high] = self.regs.pc.to_le_bytes();
        self.push(bus, high);
        self.push(bus, low);
    }

    /// Load PC from `vector` and mask IRQs. An NMI arriving while a `BRK` or
    /// IRQ is being entered "hijacks" it: the pushes are already done, but the
    /// NMI vector is used instead.
    pub(super) fn jump_through_vector(
        &mut self,
        bus: &mut impl Bus,
        vector: u16,
        can_be_hijacked: bool,
    ) {
        let vector = if can_be_hijacked && vector != V::NMI_VECTOR && self.nmi_latch {
            self.clear_nmi();
            V::NMI_VECTOR
        } else {
            vector
        };
        self.regs.set_flag(flags::IRQ_DISABLE, true);
        if V::CMOS {
            // The CMOS chip also clears D when it takes an interrupt.
            self.regs.set_flag(flags::DECIMAL, false);
        }
        let low = self.read(bus, vector);
        if vector == V::NMI_VECTOR {
            // An NMI edge that arrives while an NMI is being entered, up to and
            // including the cycle that reads the low byte of the vector, is lost.
            self.poll_nmi(bus);
            self.clear_nmi();
        }
        let high = self.read(bus, vector.wrapping_add(1));
        self.regs.pc = u16::from_le_bytes([low, high]);
        self.interrupt_entered();
    }

    /// The `JAM` (a.k.a. `KIL`/`HLT`) opcodes lock the CPU up. This is the bus
    /// traffic the hardware shows while it does so, then it stays jammed.
    pub(super) fn jam(&mut self, bus: &mut impl Bus) {
        const JAM_BUS_PATTERN: [u16; 9] = [
            0xFFFF, 0xFFFE, 0xFFFE, 0xFFFF, 0xFFFF, 0xFFFF, 0xFFFF, 0xFFFF, 0xFFFF,
        ];
        self.dummy_read(bus, self.regs.pc);
        for addr in JAM_BUS_PATTERN {
            self.dummy_read(bus, addr);
        }
        self.jammed = true;
    }

    // ---- 65C02 additions --------------------------------------------------

    /// `BBR n` / `BBS n`: branch if bit `n` of a zero-page byte is clear / set.
    #[inline(always)]
    pub(super) fn branch_on_bit(&mut self, bus: &mut impl Bus, bit: u8, branch_if_set: bool) {
        let addr = self.fetch(bus) as u16;
        let value = self.read(bus, addr);
        self.dummy_read(bus, addr);
        let taken = ((value >> bit) & 1 != 0) == branch_if_set;
        // The last cycle polls: the offset fetch if not taken, otherwise the
        // final one of the cycles that add the offset.
        if !taken {
            self.fetch_last(bus);
            return;
        }
        let offset = self.fetch(bus) as i8;
        let target = self.regs.pc.wrapping_add(offset as u16);
        if (target ^ self.regs.pc) & 0xFF00 != 0 {
            self.dummy_read(bus, self.regs.pc);
            self.dummy_read_last(bus, self.regs.pc);
        } else {
            self.dummy_read_last(bus, self.regs.pc);
        }
        self.regs.pc = target;
    }

    /// `RMB n` / `SMB n`: clear / set bit `n` of a zero-page byte.
    #[inline(always)]
    pub(super) fn modify_bit(&mut self, bus: &mut impl Bus, bit: u8, set: bool) {
        let addr = self.fetch(bus) as u16;
        let value = self.read(bus, addr);
        self.dummy_read(bus, addr);
        let new = if set {
            value | (1 << bit)
        } else {
            value & !(1 << bit)
        };
        self.write_last(bus, addr, new);
    }

    /// `STP`: stop until the next reset.
    pub(super) fn stop(&mut self, bus: &mut impl Bus) {
        self.dummy_read(bus, self.regs.pc);
        self.dummy_read(bus, self.regs.pc);
        self.jammed = true;
    }

    /// `WAI`: wait for an interrupt.
    pub(super) fn wait(&mut self, bus: &mut impl Bus) {
        self.dummy_read(bus, self.regs.pc);
        self.dummy_read(bus, self.regs.pc);
        self.waiting = true;
    }
}
