//! The bus: the only way the CPU talks to the rest of the machine.
//!
//! On a real 6502 every clock cycle performs exactly one bus access, either a
//! read or a write. The CPU core mirrors that: each call to [`Bus::read`] or
//! [`Bus::write`] *is* one clock cycle. A machine implementing this trait can
//! therefore advance its other chips (timers, video, sound) inside those
//! methods and stay in lock-step with the processor.
//!
//! Besides the address and data buses the chip has a few control pins. `IRQ`
//! and `NMI` are the first two methods after `write`. The others are optional
//! and do nothing unless the machine overrides them, in which case they cost
//! nothing:
//!
//! * `SYNC` goes high on the cycle that fetches an opcode: [`Bus::read_opcode`].
//! * `RDY`, when held low, makes the processor wait: [`Bus::rdy`].
//! * `SO` (set overflow), on a falling edge, sets the V flag:
//!   [`Bus::take_so_edge`].

use alloc::boxed::Box;

/// A 16-bit address bus with 8-bit data.
pub trait Bus {
    /// One read cycle.
    fn read(&mut self, addr: u16) -> u8;

    /// One write cycle.
    fn write(&mut self, addr: u16, value: u8);

    /// Is the (level-triggered, active) IRQ line being held asserted?
    ///
    /// The CPU asks once per instruction, just before the instruction's last
    /// cycle, as the chip polls, and takes the interrupt (if there is one)
    /// when the instruction ends. A line that goes active during that last
    /// cycle is therefore noticed one instruction later.
    fn irq_asserted(&mut self) -> bool {
        false
    }

    /// Has a falling edge occurred on the NMI line since the last call?
    /// The CPU calls this when it polls for interrupts (see
    /// [`irq_asserted`](Bus::irq_asserted), and a few more times while an
    /// interrupt is being entered), so implementations must clear their "edge
    /// seen" flag when it is read.
    fn take_nmi_edge(&mut self) -> bool {
        false
    }

    /// The Hudson HuC6280's read: the address is the 21-bit *physical*
    /// address, after the chip's own memory-mapping registers have turned the
    /// 16-bit logical address into a bank number and an offset (see
    /// [`Cpu::mpr`](crate::Cpu::mpr)). Only the HuC6280 calls this; it calls it
    /// for every read, so a machine for that chip must override it. The
    /// default ignores the mapping, which is wrong, and reads the low 16 bits.
    fn read_physical(&mut self, addr: u32) -> u8 {
        self.read(addr as u16)
    }

    /// The Hudson HuC6280's write, at a 21-bit physical address. See
    /// [`read_physical`](Bus::read_physical).
    fn write_physical(&mut self, addr: u32, value: u8) {
        self.write(addr as u16, value);
    }

    /// A clock cycle in which the Hudson HuC6280 does not use the bus. It has
    /// many (the 6502 fills them with dummy reads). A machine that ticks its
    /// devices in `read` and `write` must tick here too. The default does a
    /// read at the top of the physical address space, which is harmless on
    /// most machines but is not free of side effects; override it.
    fn internal_cycle(&mut self) {
        self.read_physical(0x1F_FFFF);
    }

    /// Which vector does an IRQ use? The Hudson HuC6280 has three interrupt
    /// request inputs with separate vectors (IRQ2 at `$FFF6`, IRQ1 at `$FFF8`,
    /// the timer at `$FFFA`); the chip does not know which one is asserted,
    /// the machine does. `default` is what the core would use (`$FFF8`, IRQ1,
    /// for that chip; `$FFFE` for the others). Override to pick another.
    fn irq_vector(&mut self, default: u16) -> u16 {
        default
    }

    /// One read cycle that fetches the first byte of an instruction: the cycle
    /// in which the chip's `SYNC` pin is high. The default is an ordinary
    /// [`read`](Bus::read); override it to trace or to hook instruction fetches
    /// (a debugger's breakpoints, tape and disk traps) without watching every
    /// bus access.
    ///
    /// Only the fetch of an instruction's opcode is a `SYNC` cycle here. The
    /// cycles that start an interrupt are not, nor are an instruction's
    /// operand bytes.
    fn read_opcode(&mut self, addr: u16) -> u8 {
        self.read(addr)
    }

    /// Is the `RDY` pin high? While it is low the processor waits instead of
    /// starting its next bus cycle.
    ///
    /// The NMOS chips (6502, 6510, 2A03) only stop on a *read* cycle, so a
    /// write always goes ahead. The 65C02 stops on writes too. Machines use
    /// this to steal cycles from the processor: video chips and DMA.
    ///
    /// The processor asks before every cycle. Each cycle it waits is one clock
    /// cycle, counted in [`Cpu::cycles`](crate::Cpu::cycles) and the value
    /// [`Cpu::step`](crate::Cpu::step) returns, and the machine is told about
    /// it by [`Bus::stalled`]. RDY has to come back high as time passes, or the
    /// processor waits forever.
    fn rdy(&mut self) -> bool {
        true
    }

    /// A clock cycle in which the processor waited because [`Bus::rdy`] was
    /// low. It is waiting to do the cycle at `addr`, a write if `write`.
    ///
    /// On the real chip the address bus holds still while it waits, and for a
    /// read cycle that means the same read happens again each cycle (which
    /// matters to devices where a read has an effect). The default does that:
    /// it calls [`read`](Bus::read) and discards the result, which also makes
    /// time pass in a machine that ticks its devices in `read`. Override it
    /// to treat waiting differently.
    fn stalled(&mut self, addr: u16, write: bool) {
        let _ = write;
        self.read(addr);
    }

    /// Has a falling edge occurred on the `SO` (set overflow) pin since the last
    /// call? That sets the V flag. The processor asks after every cycle, so the
    /// flag changes in the cycle the edge arrives, and implementations must
    /// clear their "edge seen" flag when it is read.
    ///
    /// The Commodore 1541 disk drive wires its "byte ready" signal to this pin
    /// and waits for it with `BVC *`.
    fn take_so_edge(&mut self) -> bool {
        false
    }
}

/// A plain 64 KiB of RAM with no devices. Handy for tests.
pub struct RamBus {
    pub memory: Box<[u8; 0x10000]>,
}

impl RamBus {
    pub fn new() -> Self {
        RamBus {
            memory: Box::new([0; 0x10000]),
        }
    }
}

impl Default for RamBus {
    fn default() -> Self {
        Self::new()
    }
}

impl Bus for RamBus {
    fn read(&mut self, addr: u16) -> u8 {
        self.memory[addr as usize]
    }

    fn write(&mut self, addr: u16, value: u8) {
        self.memory[addr as usize] = value;
    }
}
