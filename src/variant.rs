//! The chips this core can be.
//!
//! A [`Variant`] says how one chip differs from the plain NMOS 6502: which
//! opcode table it decodes and a few behaviour switches. [`Cpu`](crate::Cpu)
//! is generic over it, so the choice is made at compile time and costs
//! nothing when the program runs. To pick the chip at run time, use
//! [`AnyCpu`](crate::AnyCpu).
//!
//! The variants here are marker types with no data: [`Nmos`], [`NmosRevA`], [`Mos6510`],
//! [`Ricoh2A03`] and [`Huc6280`]. The trait is sealed: it names the core's internal opcode
//! types, so it can grow (for the 65C02 family) without breaking anyone.

use core::fmt::Debug;

use crate::model::Model;
use crate::opcodes::{Mnemonic, Mode, OPCODES, ROCKWELL_OPCODES, SYNERTEK_OPCODES, WDC_OPCODES};

mod sealed {
    pub trait Sealed {}
}

/// One kind of 6502-family chip. See the [module documentation](self).
pub trait Variant: sealed::Sealed + Copy + Debug + Default + 'static {
    /// Which chip in the [`Model`] catalogue this is.
    const MODEL: Model;

    /// Does the `D` flag really switch `ADC` and `SBC` to decimal (BCD)
    /// arithmetic? The NES's Ricoh chip has the flag but no decimal circuit.
    const DECIMAL_MODE: bool = true;

    /// Does the chip behave like a CMOS 65C02 rather than an NMOS 6502? That
    /// covers many small changes: read-modify-write reads twice instead of
    /// writing twice, decimal arithmetic takes an extra cycle and sets all its
    /// flags, `JMP (a)` no longer wraps in a page, and interrupts clear the D
    /// flag.
    const CMOS: bool = false;

    /// On the CMOS chips decimal `ADC #` spends its extra cycle reading a
    /// zero-page address that differs from chip to chip (the SingleStepTests
    /// record it). Unused by the NMOS chips.
    #[doc(hidden)]
    const ADC_IMMEDIATE_DECIMAL_READ: u16 = 0x007F;

    /// Is this the Hudson HuC6280, whose instructions have their own timing
    /// and are run by a separate module? It also has memory-mapping
    /// registers, so every address goes through them before the bus.
    #[doc(hidden)]
    const HUC: bool = false;

    /// Where the stack is: page one, except on the HuC6280, where the chip's
    /// logical page `$21` is (usually) RAM.
    #[doc(hidden)]
    const STACK_PAGE: u16 = 0x0100;

    /// The interrupt vectors: NMI, reset, and the one IRQ and `BRK` use. The
    /// HuC6280 has its own set.
    #[doc(hidden)]
    const NMI_VECTOR: u16 = 0xFFFA;
    #[doc(hidden)]
    const RESET_VECTOR: u16 = 0xFFFC;
    #[doc(hidden)]
    const IRQ_VECTOR: u16 = 0xFFFE;
    #[doc(hidden)]
    const BRK_VECTOR: u16 = 0xFFFE;

    /// Is this the earliest 6502, whose `ROR` shifts left, shifts in a zero and
    /// leaves the carry alone?
    #[doc(hidden)]
    const ROR_BUG: bool = false;

    /// The instruction and addressing mode for an opcode byte.
    #[doc(hidden)]
    fn decode(opcode: u8) -> (Mnemonic, Mode) {
        OPCODES[opcode as usize]
    }

    /// Run the instruction for an opcode that has been fetched, using this
    /// chip's table (the generated `dispatch.rs`).
    #[doc(hidden)]
    fn execute_opcode(cpu: &mut crate::Cpu<Self>, bus: &mut impl crate::Bus, opcode: u8) {
        cpu.execute_nmos(bus, opcode);
    }
}

/// The NMOS MOS 6502 and its pin and speed variants (6502A, 6502B, 6512,
/// 6503, 6507...): the chip in the Acorn Atom, Electron and BBC Model B, the
/// Apple II, the Commodore PET and VIC-20, and the Atari 2600 and 8-bit
/// computers. Includes the undocumented opcodes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Nmos;

/// The earliest NMOS 6502s (made until about the middle of 1976, in the first
/// KIM-1s and Apple Is), which had no working `ROR`: the opcodes did an `ASL`
/// that leaves the carry flag alone. Everything else is the plain 6502.
///
/// Only `ROR A` has been measured on a real chip (see
/// <https://www.pagetable.com/?p=406>); the memory forms, and the `ROR` inside
/// the undocumented `RRA`, are assumed to do the same.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NmosRevA;

/// The Hudson HuC6280 of the PC Engine / TurboGrafx-16 (and its HuC6280A
/// revision, which differs only in its sound unit): a 65C02 with the Rockwell
/// bit instructions and about twenty more (block transfers, swaps, `BSR`,
/// `TST`...), its own timing (many cycles use no bus), a 21-bit address space
/// reached through eight mapping registers (`TAM`, `TMA`), the zero page and
/// stack in logical pages `$20` and `$21`, and its own interrupt vectors.
/// Its timer, I/O port, interrupt controller and sound are the machine's
/// [`Bus`](crate::Bus) to provide. It reads and writes through
/// [`Bus::read_physical`](crate::Bus::read_physical) and
/// [`Bus::write_physical`](crate::Bus::write_physical).
///
/// Tested against the Mesen-generated SingleStepTests data, so only as
/// accurate as Mesen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Huc6280;

/// The MOS 6510 of the Commodore 64 (and the 8500, 7501 and 8501 of its
/// relatives). The CPU core is the NMOS 6502's. What the 6510 adds is a small
/// I/O port at addresses `$0000` and `$0001`, which is memory-map work for the
/// machine's [`Bus`](crate::Bus), not for the core.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mos6510;

/// The Ricoh 2A03 of the NES and Famicom (and the PAL 2A07): an NMOS 6502
/// with the decimal circuit removed. Its sound unit and DMA are devices for
/// the machine's [`Bus`](crate::Bus).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ricoh2A03;

/// The WDC 65C02 (W65C02S): the CMOS 6502 with every extra instruction the
/// Rockwell and Synertek parts have (`RMB`, `SMB`, `BBR`, `BBS`) and `WAI` and
/// `STP`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Wdc65C02;

/// The Rockwell 65C02: the WDC chip without `WAI` and `STP`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rockwell65C02;

/// The Synertek 65C02: the CMOS instruction set without the bit instructions
/// (`RMB`, `SMB`, `BBR`, `BBS`) or `WAI` and `STP`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Synertek65C02;

/// The 65SC02 (GTE, CMD): the same instruction set as the Synertek 65C02. It
/// is tested against the Synertek chip's data, as there is none of its own. Use it for
/// the BBC Master 128 and Master Compact: their "65C12" runs this instruction set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mos65SC02;

impl sealed::Sealed for Nmos {}
impl sealed::Sealed for NmosRevA {}
impl sealed::Sealed for Huc6280 {}
impl sealed::Sealed for Mos6510 {}
impl sealed::Sealed for Ricoh2A03 {}
impl sealed::Sealed for Wdc65C02 {}
impl sealed::Sealed for Rockwell65C02 {}
impl sealed::Sealed for Synertek65C02 {}
impl sealed::Sealed for Mos65SC02 {}

impl Variant for Nmos {
    const MODEL: Model = Model::Nmos6502;
}

impl Variant for NmosRevA {
    const MODEL: Model = Model::Nmos6502RevA;
    const ROR_BUG: bool = true;
}

impl Variant for Huc6280 {
    const MODEL: Model = Model::Hudson6280;
    const HUC: bool = true;
    const CMOS: bool = true;
    const STACK_PAGE: u16 = 0x2100;
    const NMI_VECTOR: u16 = 0xFFFC;
    const RESET_VECTOR: u16 = 0xFFFE;
    const IRQ_VECTOR: u16 = 0xFFF8;
    const BRK_VECTOR: u16 = 0xFFF6;

    fn decode(opcode: u8) -> (Mnemonic, Mode) {
        ROCKWELL_OPCODES[opcode as usize]
    }

    fn execute_opcode(cpu: &mut crate::Cpu<Self>, bus: &mut impl crate::Bus, opcode: u8) {
        cpu.execute_rockwell(bus, opcode);
    }
}

impl Variant for Mos6510 {
    const MODEL: Model = Model::Mos6510;
}

impl Variant for Ricoh2A03 {
    const MODEL: Model = Model::Ricoh2A03;
    const DECIMAL_MODE: bool = false;
}

impl Variant for Wdc65C02 {
    const MODEL: Model = Model::Wdc65C02;
    const CMOS: bool = true;

    fn decode(opcode: u8) -> (Mnemonic, Mode) {
        WDC_OPCODES[opcode as usize]
    }

    fn execute_opcode(cpu: &mut crate::Cpu<Self>, bus: &mut impl crate::Bus, opcode: u8) {
        cpu.execute_wdc(bus, opcode);
    }
}

impl Variant for Rockwell65C02 {
    const MODEL: Model = Model::Rockwell65C02;
    const CMOS: bool = true;
    const ADC_IMMEDIATE_DECIMAL_READ: u16 = 0x0059;

    fn decode(opcode: u8) -> (Mnemonic, Mode) {
        ROCKWELL_OPCODES[opcode as usize]
    }

    fn execute_opcode(cpu: &mut crate::Cpu<Self>, bus: &mut impl crate::Bus, opcode: u8) {
        cpu.execute_rockwell(bus, opcode);
    }
}

impl Variant for Synertek65C02 {
    const MODEL: Model = Model::Synertek65C02;
    const CMOS: bool = true;
    const ADC_IMMEDIATE_DECIMAL_READ: u16 = 0x0056;

    fn decode(opcode: u8) -> (Mnemonic, Mode) {
        SYNERTEK_OPCODES[opcode as usize]
    }

    fn execute_opcode(cpu: &mut crate::Cpu<Self>, bus: &mut impl crate::Bus, opcode: u8) {
        cpu.execute_synertek(bus, opcode);
    }
}

impl Variant for Mos65SC02 {
    const MODEL: Model = Model::Mos65SC02;
    const CMOS: bool = true;
    const ADC_IMMEDIATE_DECIMAL_READ: u16 = 0x0056;

    fn decode(opcode: u8) -> (Mnemonic, Mode) {
        SYNERTEK_OPCODES[opcode as usize]
    }

    fn execute_opcode(cpu: &mut crate::Cpu<Self>, bus: &mut impl crate::Bus, opcode: u8) {
        cpu.execute_synertek(bus, opcode);
    }
}
