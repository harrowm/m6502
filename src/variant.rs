//! The chips this core can be.
//!
//! A [`Variant`] says how one chip differs from the plain NMOS 6502: which
//! opcode table it decodes and a few behaviour switches. [`Cpu`](crate::Cpu)
//! is generic over it, so the choice is made at compile time and costs
//! nothing when the program runs. To pick the chip at run time, use
//! [`AnyCpu`](crate::AnyCpu).
//!
//! The variants here are marker types with no data: [`Nmos`], [`Mos6510`] and
//! [`Ricoh2A03`]. The trait is sealed: it names the core's internal opcode
//! types, so it can grow (for the 65C02 family) without breaking anyone.

use core::fmt::Debug;

use crate::model::Model;
use crate::opcodes::{Mnemonic, Mode, OPCODES};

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

    /// The instruction and addressing mode for an opcode byte.
    #[doc(hidden)]
    fn decode(opcode: u8) -> (Mnemonic, Mode) {
        OPCODES[opcode as usize]
    }
}

/// The NMOS MOS 6502 and its pin and speed variants (6502A, 6502B, 6512,
/// 6503, 6507...): the chip in the Acorn Atom, Electron and BBC Model B, the
/// Apple II, the Commodore PET and VIC-20, and the Atari 2600 and 8-bit
/// computers. Includes the undocumented opcodes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Nmos;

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

impl sealed::Sealed for Nmos {}
impl sealed::Sealed for Mos6510 {}
impl sealed::Sealed for Ricoh2A03 {}

impl Variant for Nmos {
    const MODEL: Model = Model::Nmos6502;
}

impl Variant for Mos6510 {
    const MODEL: Model = Model::Mos6510;
}

impl Variant for Ricoh2A03 {
    const MODEL: Model = Model::Ricoh2A03;
    const DECIMAL_MODE: bool = false;
}
