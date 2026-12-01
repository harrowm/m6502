#![doc = include_str!("../README.md")]
//!
//! # How the core is built
//!
//! ### How cycle accuracy works
//!
//! [`Cpu::step`] runs one whole instruction. Inside, the code performs the
//! same bus accesses, in the same order, as the real chip, *including the
//! "dummy" reads and writes* that the hardware makes while it is busy (for
//! example the extra read when an indexed address crosses a page). Every
//! access goes through [`Bus`], and each access is one clock cycle.
//!
//! ### The module layout
//!
//! * [`bus`]: the `Bus` trait the CPU uses to reach memory and devices
//! * [`registers`]: A, X, Y, SP, PC and the status flags
//! * [`opcodes`]: the 256-entry table of instruction and addressing mode
//! * `addressing`: works out the operand address, cycle by cycle
//! * `instructions`: what each instruction does (ALU, loads, shifts, ...)
//! * `control`: branches, jumps, stack operations and interrupts

#![cfg_attr(not(any(feature = "std", test)), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

use core::marker::PhantomData;

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

mod addressing;
pub mod bus;
mod control;
pub mod disasm;
mod huc6280;
mod instructions;
pub mod model;
pub mod opcodes;
pub mod registers;
pub mod variant;

pub use bus::{Bus, RamBus};
pub use model::{AnyCpu, Model, NotImplemented};
pub use registers::{Registers, flags};
pub use variant::{
    Huc6280, Mos65SC02, Mos6510, Nmos, NmosRevA, Ricoh2A03, Rockwell65C02, Synertek65C02, Variant,
    Wdc65C02,
};

use opcodes::{Mnemonic, Mode};

/// Where the CPU finds the address to jump to for each kind of interrupt.
pub const NMI_VECTOR: u16 = 0xFFFA;
pub const RESET_VECTOR: u16 = 0xFFFC;
pub const IRQ_VECTOR: u16 = 0xFFFE;

/// A 6502-family processor. The type parameter is the chip (see [`Variant`]);
/// it defaults to the plain NMOS 6502, so `Cpu` alone means that.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct Cpu<V: Variant = Nmos> {
    pub regs: Registers,
    /// Total clock cycles executed since this `Cpu` was created.
    pub cycles: u64,
    /// The I flag as the interrupt logic sees it when it next polls. This
    /// differs from the real flag right after `CLI`, `SEI` and `PLP`: the 6502
    /// polls for interrupts before those instructions' last cycle, so they
    /// take effect one instruction late.
    irq_disable_at_poll: bool,
    /// An NMI edge has been seen and not yet serviced.
    #[cfg_attr(feature = "serde", serde(default))]
    nmi_latch: bool,
    /// What the last interrupt poll found: bit 0 an NMI, bit 1 an IRQ. The chip
    /// polls the interrupt lines before the last cycle of an instruction, so an
    /// interrupt raised during that last cycle waits for the next instruction.
    /// `step` acts on this, from the poll in the instruction before. (One byte
    /// rather than two flags: it is read and cleared on every step, and the
    /// core runs measurably faster that way.)
    #[cfg_attr(feature = "serde", serde(default))]
    pending: u8,
    /// Set by the `JAM` opcodes, which lock up the processor until reset.
    jammed: bool,
    /// Was the last [`Cpu::step`] an interrupt being taken, rather than an
    /// instruction? (For the debugger; not part of the machine's state.)
    /// Set by `WAI` (65C02): the chip is waiting for an interrupt.
    #[cfg_attr(feature = "serde", serde(default))]
    waiting: bool,
    /// The HuC6280's eight memory-mapping registers (unused by the other chips).
    #[cfg_attr(feature = "serde", serde(default))]
    mpr: [u8; 8],
    /// The HuC6280 runs at 7.16 MHz after `CSH` and at 1.79 MHz after `CSL`.
    #[cfg_attr(feature = "serde", serde(default))]
    high_speed: bool,
    /// The "magic" constant of the unstable `XAA` and `LXA` opcodes.
    #[cfg_attr(feature = "serde", serde(default = "default_magic"))]
    magic: u8,
    #[cfg_attr(feature = "serde", serde(skip))]
    interrupt_taken: bool,
    #[cfg_attr(feature = "serde", serde(skip))]
    variant: PhantomData<V>,
}

#[cfg(feature = "serde")]
fn default_magic() -> u8 {
    instructions::DEFAULT_MAGIC
}

impl Cpu<Nmos> {
    /// An NMOS 6502 that has just been powered on. For another chip use
    /// `Cpu::<Ricoh2A03>::default()` and so on.
    pub fn new() -> Self {
        Self::default()
    }
}

impl<V: Variant> Cpu<V> {
    /// Which chip this is.
    pub fn model(&self) -> Model {
        V::MODEL
    }

    /// The Hudson HuC6280's memory-mapping registers: register `n` supplies the
    /// bank (8 KiB) for logical addresses `n * $2000` to `n * $2000 + $1FFF`.
    /// `TAM` writes them and `TMA` reads them. The other chips do not use
    /// them. A machine for the HuC6280 sets these (usually by running the
    /// program, which starts by mapping its memory), and reads them to decode
    /// the physical addresses in [`Bus::read_physical`].
    pub fn mpr(&self) -> [u8; 8] {
        self.mpr
    }

    /// Set the HuC6280's mapping registers. See [`Cpu::mpr`].
    pub fn set_mpr(&mut self, mpr: [u8; 8]) {
        self.mpr = mpr;
    }

    /// Has the HuC6280 been put in its fast mode (`CSH`, 7.16 MHz) rather than
    /// the slow one (`CSL`, 1.79 MHz, the state after reset)? The core counts
    /// the same cycles in both; the machine decides how long they take.
    pub fn high_speed(&self) -> bool {
        self.high_speed
    }

    /// Set the "magic" constant that the unstable undocumented opcodes `XAA`
    /// (`$8B`) and `LXA` (`$AB`) OR into A before the AND. Real chips differ
    /// from one another, and with temperature, so there is no one right value.
    /// The default is `$EE`, which the SingleStepTests data uses; blargg's
    /// `instr_test-v5` expects `$FF`.
    pub fn set_magic(&mut self, magic: u8) {
        self.magic = magic;
    }

    fn power_on() -> Self {
        Cpu {
            regs: Registers {
                sp: 0xFD,
                // On the HuC6280 bit 5 is the T flag, which is clear at power-up.
                p: if V::HUC {
                    flags::IRQ_DISABLE
                } else {
                    flags::IRQ_DISABLE | flags::UNUSED
                },
                ..Registers::default()
            },
            cycles: 0,
            irq_disable_at_poll: true,
            nmi_latch: false,
            pending: 0,
            jammed: false,
            waiting: false,
            mpr: [0; 8],
            high_speed: false,
            magic: instructions::DEFAULT_MAGIC,
            interrupt_taken: false,
            variant: PhantomData,
        }
    }

    /// The 7-cycle reset sequence: like an interrupt, but nothing is written
    /// (the stack pointer drops by 3 and the pushes are done as reads).
    pub fn reset(&mut self, bus: &mut impl Bus) {
        self.jammed = false;
        self.waiting = false;
        if V::HUC {
            // After a reset bank $00 is mapped into the top page, so the
            // reset vector is read from the start of the first ROM bank.
            self.mpr[7] = 0;
            // It also starts in the slow clock mode with the T flag clear.
            self.high_speed = false;
            self.regs.set_flag(flags::MEMORY, false);
        }
        // RDY has no effect while the chip is being reset, so these reads do
        // not wait for it.
        self.read_ignoring_rdy(bus, self.regs.pc);
        self.read_ignoring_rdy(bus, self.regs.pc);
        for _ in 0..3 {
            self.read_ignoring_rdy(bus, V::STACK_PAGE | self.regs.sp as u16);
            self.regs.sp = self.regs.sp.wrapping_sub(1);
        }
        self.regs.set_flag(flags::IRQ_DISABLE, true);
        if V::CMOS {
            self.regs.set_flag(flags::DECIMAL, false);
        }
        self.irq_disable_at_poll = true;
        self.clear_nmi();
        self.pending = 0;
        let low = self.read_ignoring_rdy(bus, V::RESET_VECTOR);
        let high = self.read_ignoring_rdy(bus, V::RESET_VECTOR + 1);
        self.regs.pc = u16::from_le_bytes([low, high]);
    }

    /// Run one instruction, or one interrupt-entry sequence if an interrupt
    /// is pending. Returns how many cycles it took.
    pub fn step(&mut self, bus: &mut impl Bus) -> u64 {
        let start = self.cycles;
        self.interrupt_taken = false;
        if self.jammed {
            self.read(bus, 0xFFFF);
        } else if self.waiting {
            self.step_while_waiting(bus);
        } else {
            // What the poll in the previous instruction found; the next one
            // makes a new decision.
            let pending = core::mem::take(&mut self.pending);
            let (nmi, irq) = (pending & 1 != 0, pending & 2 != 0);
            if nmi {
                self.clear_nmi();
                self.interrupt_taken = true;
                self.enter_interrupt(bus, V::NMI_VECTOR);
                self.irq_disable_at_poll = true;
            } else if irq && !self.irq_disable_at_poll {
                self.interrupt_taken = true;
                let vector = bus.irq_vector(V::IRQ_VECTOR);
                self.enter_interrupt(bus, vector);
                self.irq_disable_at_poll = true; // entering an interrupt sets the I flag
            } else {
                self.execute_next_instruction(bus);
            }
        }
        self.cycles - start
    }

    /// One cycle after `WAI`. An NMI wakes the chip and is taken. An IRQ
    /// wakes it too: it is taken if interrupts are enabled, and if they are
    /// masked the chip just carries on with the next instruction. With
    /// neither, the chip idles.
    fn step_while_waiting(&mut self, bus: &mut impl Bus) {
        // A waiting chip has no instruction boundary to poll at: it reacts to
        // the lines as they are now.
        if bus.take_nmi_edge() {
            self.nmi_latch = true;
        }
        let irq = bus.irq_asserted();
        if self.nmi_latch {
            self.clear_nmi();
            self.waiting = false;
            self.interrupt_taken = true;
            self.enter_interrupt(bus, V::NMI_VECTOR);
            self.irq_disable_at_poll = true;
        } else if irq {
            self.waiting = false;
            if self.regs.flag(flags::IRQ_DISABLE) {
                self.execute_next_instruction(bus);
            } else {
                self.interrupt_taken = true;
                let vector = bus.irq_vector(V::IRQ_VECTOR);
                self.enter_interrupt(bus, vector);
                self.irq_disable_at_poll = true;
            }
        } else {
            self.dummy_read(bus, self.regs.pc);
        }
    }

    /// Was the last [`Cpu::step`] an interrupt being taken (so no instruction
    /// ran)?
    pub fn took_interrupt(&self) -> bool {
        self.interrupt_taken
    }

    fn execute_next_instruction(&mut self, bus: &mut impl Bus) {
        if V::HUC {
            return self.huc_instruction(bus);
        }
        let opcode = self.fetch_opcode(bus);
        let (mnemonic, mode) = V::decode(opcode);
        // CLI, SEI and PLP change I after the poll, so the poll saw the old value.
        let changes_i_late = matches!(mnemonic, Mnemonic::CLI | Mnemonic::SEI | Mnemonic::PLP);
        let irq_disable_before = changes_i_late && self.regs.flag(flags::IRQ_DISABLE);

        self.execute(bus, mnemonic, mode);

        self.irq_disable_at_poll = if changes_i_late {
            irq_disable_before
        } else {
            self.regs.flag(flags::IRQ_DISABLE)
        };
    }

    fn execute(&mut self, bus: &mut impl Bus, mnemonic: Mnemonic, mode: Mode) {
        use Mnemonic::*;
        match mnemonic {
            BPL | BMI | BVC | BVS | BCC | BCS | BNE | BEQ => self.branch(bus, mnemonic),
            BRA => self.branch(bus, mnemonic),
            BBR(bit) => self.branch_on_bit(bus, bit, false),
            BBS(bit) => self.branch_on_bit(bus, bit, true),
            RMB(bit) => self.modify_bit(bus, bit, false),
            SMB(bit) => self.modify_bit(bus, bit, true),
            WAI => self.wait(bus),
            STP => self.stop(bus),
            // The 65C02's one-cycle NOPs have no cycle to poll before.
            NOP1 => self.poll(bus),
            NOP3 => {
                self.fetch_u16(bus);
                self.dummy_read_last(bus, self.regs.pc.wrapping_sub(1));
            }
            NOP3Short => {
                self.fetch(bus);
                self.fetch_last(bus);
            }
            BRK => self.brk(bus),
            JSR => self.jsr(bus),
            RTS => self.rts(bus),
            RTI => self.rti(bus),
            JMP => self.jmp(bus, mode),
            PHA | PHP | PLA | PLP | PHX | PHY | PLX | PLY => self.stack_op(bus, mnemonic),
            JAM => self.jam(bus),
            _ => match mode {
                Mode::Implied | Mode::Accumulator => self.register_op(bus, mnemonic),
                _ => self.memory_op(bus, mnemonic, mode),
            },
        }
    }

    // ---- Bus helpers: each one is exactly one clock cycle -----------------

    fn read(&mut self, bus: &mut impl Bus, addr: u16) -> u8 {
        self.wait_while_not_ready(bus, addr, false);
        self.read_ignoring_rdy(bus, addr)
    }

    /// A read cycle that does not wait for RDY (used by reset).
    fn read_ignoring_rdy(&mut self, bus: &mut impl Bus, addr: u16) -> u8 {
        self.cycles += 1;
        let value = if V::HUC {
            bus.read_physical(self.physical(addr))
        } else {
            bus.read(addr)
        };
        self.sample_so(bus);
        value
    }

    fn write(&mut self, bus: &mut impl Bus, addr: u16, value: u8) {
        self.wait_while_not_ready(bus, addr, true);
        self.cycles += 1;
        if V::HUC {
            bus.write_physical(self.physical(addr), value);
        } else {
            bus.write(addr, value);
        }
        self.sample_so(bus);
    }

    /// A cycle that does not use the bus (the HuC6280 has many).
    fn idle(&mut self, bus: &mut impl Bus) {
        self.cycles += 1;
        bus.internal_cycle();
        self.sample_so(bus);
    }

    fn idle_last(&mut self, bus: &mut impl Bus) {
        self.poll(bus);
        self.idle(bus);
    }

    /// The HuC6280's memory mapping: the top three bits of a logical address
    /// choose one of eight mapping registers, which supplies the bank (the
    /// top eight bits) of a 21-bit physical address.
    fn physical(&self, addr: u16) -> u32 {
        u32::from(self.mpr[usize::from(addr >> 13)]) << 13 | u32::from(addr & 0x1FFF)
    }

    /// The read cycle that fetches an opcode: SYNC is high.
    fn fetch_opcode(&mut self, bus: &mut impl Bus) -> u8 {
        self.wait_while_not_ready(bus, self.regs.pc, false);
        self.cycles += 1;
        let value = if V::HUC {
            bus.read_physical(self.physical(self.regs.pc))
        } else {
            bus.read_opcode(self.regs.pc)
        };
        self.sample_so(bus);
        self.regs.pc = self.regs.pc.wrapping_add(1);
        value
    }

    /// While RDY is low, spend clock cycles waiting. The NMOS chips only wait
    /// before a read; the 65C02 waits before a write as well.
    fn wait_while_not_ready(&mut self, bus: &mut impl Bus, addr: u16, write: bool) {
        if write && !V::CMOS {
            return;
        }
        while !bus.rdy() {
            self.cycles += 1;
            bus.stalled(addr, write);
        }
    }

    /// A falling edge on SO sets the V flag.
    fn sample_so(&mut self, bus: &mut impl Bus) {
        if bus.take_so_edge() {
            self.regs.set_flag(flags::OVERFLOW, true);
        }
    }

    /// Poll the interrupt lines, as the chip does before the last cycle of
    /// every instruction (so the decision is made from the lines as they were
    /// before that cycle, and a line raised during it waits for the next
    /// instruction). An NMI edge is remembered until it is serviced; the IRQ
    /// line is a level.
    fn poll(&mut self, bus: &mut impl Bus) {
        self.poll_nmi(bus);
        self.pending = u8::from(self.nmi_latch) | u8::from(bus.irq_asserted()) << 1;
    }

    /// A second poll in the same instruction: either one finding an interrupt
    /// is enough.
    fn poll_again(&mut self, bus: &mut impl Bus) {
        let irq = self.pending & 2;
        self.poll(bus);
        self.pending |= irq;
    }

    /// Look for an NMI edge since the last poll.
    fn poll_nmi(&mut self, bus: &mut impl Bus) {
        if bus.take_nmi_edge() {
            self.nmi_latch = true;
        }
    }

    /// An NMI is being serviced (or has hijacked a `BRK`): forget the edge.
    fn clear_nmi(&mut self) {
        self.nmi_latch = false;
        self.pending &= !1;
    }

    /// An interrupt or `BRK` entry has finished. The first instruction of the
    /// handler always runs before another interrupt is taken.
    fn interrupt_entered(&mut self) {
        self.pending = 0;
    }

    // The bus cycles that end an instruction poll for interrupts first.

    fn read_last(&mut self, bus: &mut impl Bus, addr: u16) -> u8 {
        self.poll(bus);
        self.read(bus, addr)
    }

    fn dummy_read_last(&mut self, bus: &mut impl Bus, addr: u16) {
        self.poll(bus);
        self.read(bus, addr);
    }

    fn write_last(&mut self, bus: &mut impl Bus, addr: u16, value: u8) {
        self.poll(bus);
        self.write(bus, addr, value);
    }

    fn fetch_last(&mut self, bus: &mut impl Bus) -> u8 {
        self.poll(bus);
        self.fetch(bus)
    }

    fn push_last(&mut self, bus: &mut impl Bus, value: u8) {
        self.poll(bus);
        self.push(bus, value);
    }

    fn pull_last(&mut self, bus: &mut impl Bus) -> u8 {
        self.poll(bus);
        self.pull(bus)
    }

    /// Read the byte at PC and advance PC (opcodes and operand bytes).
    fn fetch(&mut self, bus: &mut impl Bus) -> u8 {
        let value = self.read(bus, self.regs.pc);
        self.regs.pc = self.regs.pc.wrapping_add(1);
        value
    }

    /// Two fetches: little-endian 16-bit operand.
    fn fetch_u16(&mut self, bus: &mut impl Bus) -> u16 {
        let low = self.fetch(bus);
        let high = self.fetch(bus);
        u16::from_le_bytes([low, high])
    }

    fn push(&mut self, bus: &mut impl Bus, value: u8) {
        self.write(bus, V::STACK_PAGE | self.regs.sp as u16, value);
        self.regs.sp = self.regs.sp.wrapping_sub(1);
    }

    fn pull(&mut self, bus: &mut impl Bus) -> u8 {
        self.regs.sp = self.regs.sp.wrapping_add(1);
        self.read(bus, V::STACK_PAGE | self.regs.sp as u16)
    }

    /// A read whose result is thrown away. The CPU does these while it is
    /// busy internally, and they matter because they can touch hardware.
    fn dummy_read(&mut self, bus: &mut impl Bus, addr: u16) {
        self.read(bus, addr);
    }
}

impl<V: Variant> Default for Cpu<V> {
    fn default() -> Self {
        Self::power_on()
    }
}
