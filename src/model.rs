//! A catalogue of 6502-family chips, and a CPU you can pick at run time.
//!
//! [`Model`] names the chips that exist. Not all of them are implemented yet;
//! [`Model::is_implemented`] says which. Asking for one that is not with
//! [`AnyCpu::new`] panics, so a missing chip cannot quietly run as the wrong
//! one; [`AnyCpu::try_new`] returns an error instead.

use core::fmt;

use crate::registers::Registers;
use crate::variant::{
    Huc6280, Mos65SC02, Mos6510, Nmos, NmosRevA, Ricoh2A03, Rockwell65C02, Synertek65C02, Variant,
    Wdc65C02,
};
use crate::{Bus, Cpu};

/// A 6502-family chip.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Model {
    /// The NMOS MOS 6502 and its pin and speed variants. Implemented.
    Nmos6502,
    /// The earliest 6502s (before about mid-1976), in which `ROR` did not work.
    /// Implemented.
    Nmos6502RevA,
    /// The MOS 6510 of the Commodore 64. Implemented.
    Mos6510,
    /// The Ricoh 2A03 of the NES (and the PAL 2A07). Implemented.
    Ricoh2A03,
    /// The Synertek 65C02, the CMOS 6502 with extra instructions. Implemented.
    Synertek65C02,
    /// The Rockwell 65C02, which adds the bit instructions `RMB`, `SMB`,
    /// `BBR` and `BBS`. Implemented.
    Rockwell65C02,
    /// The WDC 65C02, which adds those and `WAI` and `STP`. Implemented.
    Wdc65C02,
    /// The 65SC02 family (GTE, CMD): CMOS without the bit instructions.
    /// Implemented (as the Synertek chip, whose data it is tested with).
    Mos65SC02,
    /// The Hudson HuC6280 of the PC Engine / TurboGrafx-16, and its HuC6280A
    /// revision (which differs only in its sound unit): a 65C02 with extra
    /// instructions, its own timing and memory-mapping registers. Implemented.
    Hudson6280,
    /// The WDC 65C816: the 16-bit successor, a different core with 24-bit
    /// addresses. **Not in this crate**: use the `m65C816` crate.
    Wdc65C816,
    /// The WDC 65C802: a 65C816 in a 65C02-compatible package (16-bit addresses).
    /// **Not in this crate**: use the `m65C816` crate.
    Wdc65C802,
}

impl Model {
    /// Every chip in the catalogue.
    pub const ALL: &'static [Model] = &[
        Model::Nmos6502,
        Model::Nmos6502RevA,
        Model::Mos6510,
        Model::Ricoh2A03,
        Model::Synertek65C02,
        Model::Rockwell65C02,
        Model::Wdc65C02,
        Model::Mos65SC02,
        Model::Hudson6280,
        Model::Wdc65C816,
        Model::Wdc65C802,
    ];

    /// The chip's usual name.
    pub fn name(self) -> &'static str {
        match self {
            Model::Nmos6502 => "NMOS 6502",
            Model::Nmos6502RevA => "NMOS 6502 revision A",
            Model::Mos6510 => "MOS 6510",
            Model::Ricoh2A03 => "Ricoh 2A03",
            Model::Synertek65C02 => "Synertek 65C02",
            Model::Rockwell65C02 => "Rockwell 65C02",
            Model::Wdc65C02 => "WDC 65C02",
            Model::Mos65SC02 => "65SC02",
            Model::Hudson6280 => "Hudson HuC6280",
            Model::Wdc65C816 => "WDC 65C816",
            Model::Wdc65C802 => "WDC 65C802",
        }
    }

    /// Can [`AnyCpu::new`] make this chip?
    pub fn is_implemented(self) -> bool {
        !matches!(self, Model::Wdc65C816 | Model::Wdc65C802)
    }
}

impl fmt::Display for Model {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The error from [`AnyCpu::try_new`]: this chip is not implemented here. The
/// 65C816 and 65C802 are for the separate `m65C816` crate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotImplemented(pub Model);

impl fmt::Display for NotImplemented {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Model::Wdc65C816 | Model::Wdc65C802 => write!(
                f,
                "the {} is not implemented in the m6502 crate: use the m65C816 crate instead",
                self.0
            ),
            other => write!(f, "the {other} is not implemented yet"),
        }
    }
}

impl core::error::Error for NotImplemented {}

/// A CPU whose chip is chosen when the program runs. It does the same as
/// [`Cpu`], with one extra branch per call. A program that knows its chip
/// when it is compiled should use `Cpu<V>` directly.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum AnyCpu {
    Nmos(Cpu<Nmos>),
    NmosRevA(Cpu<NmosRevA>),
    Huc6280(Cpu<Huc6280>),
    Mos6510(Cpu<Mos6510>),
    Ricoh2A03(Cpu<Ricoh2A03>),
    Wdc65C02(Cpu<Wdc65C02>),
    Rockwell65C02(Cpu<Rockwell65C02>),
    Synertek65C02(Cpu<Synertek65C02>),
    Mos65SC02(Cpu<Mos65SC02>),
}

/// Run `$body` with `$cpu` bound to whichever CPU is inside.
macro_rules! each {
    ($self:expr, $cpu:ident => $body:expr) => {
        match $self {
            AnyCpu::Nmos($cpu) => $body,
            AnyCpu::NmosRevA($cpu) => $body,
            AnyCpu::Huc6280($cpu) => $body,
            AnyCpu::Mos6510($cpu) => $body,
            AnyCpu::Ricoh2A03($cpu) => $body,
            AnyCpu::Wdc65C02($cpu) => $body,
            AnyCpu::Rockwell65C02($cpu) => $body,
            AnyCpu::Synertek65C02($cpu) => $body,
            AnyCpu::Mos65SC02($cpu) => $body,
        }
    };
}

impl AnyCpu {
    /// A CPU of the given chip, powered on.
    ///
    /// # Panics
    ///
    /// If the chip is not implemented (see [`Model::is_implemented`]). Use
    /// [`AnyCpu::try_new`] to get an error instead.
    pub fn new(model: Model) -> Self {
        match Self::try_new(model) {
            Ok(cpu) => cpu,
            Err(error) => panic!("m6502: {error}"),
        }
    }

    /// A CPU of the given chip, or an error if it is not implemented.
    pub fn try_new(model: Model) -> Result<Self, NotImplemented> {
        match model {
            Model::Nmos6502 => Ok(AnyCpu::Nmos(Cpu::default())),
            Model::Nmos6502RevA => Ok(AnyCpu::NmosRevA(Cpu::default())),
            Model::Hudson6280 => Ok(AnyCpu::Huc6280(Cpu::default())),
            Model::Mos6510 => Ok(AnyCpu::Mos6510(Cpu::default())),
            Model::Ricoh2A03 => Ok(AnyCpu::Ricoh2A03(Cpu::default())),
            Model::Wdc65C02 => Ok(AnyCpu::Wdc65C02(Cpu::default())),
            Model::Rockwell65C02 => Ok(AnyCpu::Rockwell65C02(Cpu::default())),
            Model::Synertek65C02 => Ok(AnyCpu::Synertek65C02(Cpu::default())),
            Model::Mos65SC02 => Ok(AnyCpu::Mos65SC02(Cpu::default())),
            other => Err(NotImplemented(other)),
        }
    }

    /// Which chip this is.
    pub fn model(&self) -> Model {
        each!(self, cpu => cpu.model())
    }

    pub fn regs(&self) -> &Registers {
        each!(self, cpu => &cpu.regs)
    }

    pub fn regs_mut(&mut self) -> &mut Registers {
        each!(self, cpu => &mut cpu.regs)
    }

    /// Total clock cycles executed so far.
    pub fn cycles(&self) -> u64 {
        each!(self, cpu => cpu.cycles)
    }

    /// See [`Cpu::reset`].
    pub fn reset(&mut self, bus: &mut impl Bus) {
        each!(self, cpu => cpu.reset(bus))
    }

    /// See [`Cpu::step`].
    pub fn step(&mut self, bus: &mut impl Bus) -> u64 {
        each!(self, cpu => cpu.step(bus))
    }

    /// See [`Cpu::took_interrupt`].
    pub fn took_interrupt(&self) -> bool {
        each!(self, cpu => cpu.took_interrupt())
    }
}

// The catalogue and the constructors must agree.
const _: () = {
    assert!(matches!(Nmos::MODEL, Model::Nmos6502));
    assert!(matches!(Huc6280::MODEL, Model::Hudson6280));
    assert!(matches!(NmosRevA::MODEL, Model::Nmos6502RevA));
    assert!(matches!(Mos6510::MODEL, Model::Mos6510));
    assert!(matches!(Ricoh2A03::MODEL, Model::Ricoh2A03));
    assert!(matches!(Wdc65C02::MODEL, Model::Wdc65C02));
    assert!(matches!(Rockwell65C02::MODEL, Model::Rockwell65C02));
    assert!(matches!(Synertek65C02::MODEL, Model::Synertek65C02));
    assert!(matches!(Mos65SC02::MODEL, Model::Mos65SC02));
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RamBus;

    #[test]
    fn the_catalogue_lists_every_chip_once() {
        for (i, a) in Model::ALL.iter().enumerate() {
            for b in &Model::ALL[i + 1..] {
                assert_ne!(a, b);
            }
            assert!(!a.name().is_empty());
        }
        assert_eq!(Model::ALL.len(), 11);
    }

    #[test]
    fn implemented_models_build_and_the_rest_are_refused() {
        for &model in Model::ALL {
            match AnyCpu::try_new(model) {
                Ok(cpu) => {
                    assert!(model.is_implemented(), "{model} built but is not listed");
                    assert_eq!(cpu.model(), model);
                }
                Err(NotImplemented(refused)) => {
                    assert!(!model.is_implemented(), "{model} is listed but refused");
                    assert_eq!(refused, model);
                }
            }
        }
    }

    #[test]
    #[should_panic(expected = "use the m65C816 crate instead")]
    fn asking_for_an_unimplemented_chip_panics() {
        AnyCpu::new(Model::Wdc65C816);
    }

    #[test]
    fn the_error_says_which_chip() {
        let message = AnyCpu::try_new(Model::Wdc65C816).unwrap_err().to_string();
        assert_eq!(
            message,
            "the WDC 65C816 is not implemented in the m6502 crate: use the m65C816 crate instead"
        );
    }

    #[test]
    fn a_runtime_cpu_behaves_like_the_fixed_one() {
        // SED, LDA #$09, CLC, ADC #$01.
        let program = [0xF8, 0xA9, 0x09, 0x18, 0x69, 0x01];
        let mut results = Vec::new();
        for model in [
            Model::Nmos6502,
            Model::Mos6510,
            Model::Ricoh2A03,
            Model::Wdc65C02,
            Model::Rockwell65C02,
            Model::Synertek65C02,
            Model::Mos65SC02,
        ] {
            let mut bus = RamBus::new();
            bus.memory[0x200..0x200 + program.len()].copy_from_slice(&program);
            bus.memory[0xFFFC] = 0x00;
            bus.memory[0xFFFD] = 0x02;
            let mut cpu = AnyCpu::new(model);
            cpu.reset(&mut bus);
            for _ in 0..4 {
                cpu.step(&mut bus);
            }
            // The 65C02 spends an extra cycle on decimal arithmetic.
            let extra = u64::from(!matches!(
                model,
                Model::Nmos6502 | Model::Mos6510 | Model::Ricoh2A03
            ));
            assert_eq!(cpu.cycles(), 7 + 2 + 2 + 2 + 2 + extra);
            results.push(cpu.regs().a);
        }
        // Decimal: 09 + 01 = 10. The 2A03 has no decimal circuit: 09 + 01 = 0A.
        assert_eq!(results, [0x10, 0x10, 0x0A, 0x10, 0x10, 0x10, 0x10]);
    }

    #[test]
    fn a_runtime_cpu_reports_interrupts() {
        let mut bus = RamBus::new();
        bus.memory[0x200] = 0x00; // BRK
        bus.memory[0xFFFC] = 0x00;
        bus.memory[0xFFFD] = 0x02;
        let mut cpu = AnyCpu::new(Model::Wdc65C02);
        cpu.reset(&mut bus);
        assert!(!cpu.took_interrupt());
        cpu.step(&mut bus); // BRK is an instruction, not an interrupt taken
        assert!(!cpu.took_interrupt());
    }

    #[test]
    fn registers_can_be_changed_through_the_runtime_cpu() {
        let mut cpu = AnyCpu::new(Model::Nmos6502);
        cpu.regs_mut().a = 7;
        assert_eq!(cpu.regs().a, 7);
    }
}
