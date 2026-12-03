# m6502

[![CI](https://github.com/harrowm/m6502/actions/workflows/ci.yml/badge.svg)](https://github.com/harrowm/m6502/actions/workflows/ci.yml)
![tests](https://raw.githubusercontent.com/harrowm/m6502/main/badges/tests.svg)
![coverage](https://raw.githubusercontent.com/harrowm/m6502/main/badges/coverage.svg)
[![crates.io](https://img.shields.io/crates/v/m6502.svg)](https://crates.io/crates/m6502)
[![docs.rs](https://docs.rs/m6502/badge.svg)](https://docs.rs/m6502)

A cycle-accurate CPU core for 6502-family emulators, in Rust: the NMOS 6502, the
6510, the NES's 2A03, the 65C02 and the PC Engine's HuC6280. It makes every bus access
the real chip makes, in the same order, and it is checked against independent test suites
and a simulation of the original chip's transistors.

| | |
|---|---|
| **Every bus access, in order** | The same reads and writes as the real chip, including the "dummy" cycles (the extra read when an indexed address crosses a page, the double write of a read-modify-write instruction). Each access is one clock cycle, so your machine can advance its video, timers and sound inside `Bus::read` and `Bus::write` and stay in step with the processor. |
| **Chips** | NMOS 6502 (Acorn Atom, Electron, BBC Model B, Apple II, PET, Atari...), the Commodore 64's 6510, the NES's Ricoh 2A03, the CMOS 65C02 from WDC, Rockwell and Synertek (and the 65SC02, the instruction set of the BBC Master's 65C12), and the Hudson HuC6280 of the PC Engine / TurboGrafx-16 and SuperGrafx. Chosen at compile time (`Cpu<V>`) or at run time (`AnyCpu`). The undocumented NMOS opcodes are implemented. |
| **Tested** | Tom Harte's SingleStepTests for every chip (about 2.5 million cases each, checking the bus activity of every cycle); Klaus Dormann's functional, 65C02 extended-opcode and interrupt tests; Bruce Clark's decimal-mode test; nestest and blargg's NES CPU tests; Tom Seddon's undocumented-opcode tests; a cycle-by-cycle comparison with a transistor-level simulation of the NMOS 6502 under random interrupts; and the WDC W65C02S datasheet. See [Testing](#testing). |
| **Interrupts** | NMI edges, level-triggered IRQ, the one-instruction delay after `CLI`, `SEI` and `PLP`, and on the NMOS chips an NMI that hijacks a `BRK` or IRQ in progress. |
| **Fast** | About 1,000 to 1,100 million cycles a second (over a thousand times a 1 MHz 6502) on an Apple M4 with a plain RAM bus, and about 900 million with real IRQ and NMI lines. A real machine's bus is slower; see [Speed](#speed). |
| **Portable** | `no_std`, no `unsafe`, no required dependencies. Optional `serde` support saves and restores a CPU. |
| **Used by** | [atom-rs](https://github.com/harrowm/atom-rs), an Acorn Atom emulator. |

To see the cycles for yourself, run `cargo run --example trace`: it prints every bus
access of a few instructions, dummy cycles included.

## A first program

```rust
use m6502::{Cpu, RamBus};

let mut bus = RamBus::new(); // 64 KiB of RAM and nothing else

// LDA #$40 / CLC / ADC #$02 / STA $10
let program = [0xA9, 0x40, 0x18, 0x69, 0x02, 0x85, 0x10];
bus.memory[0x0200..0x0200 + program.len()].copy_from_slice(&program);
bus.memory[0xFFFC] = 0x00; // the reset vector points at $0200
bus.memory[0xFFFD] = 0x02;

let mut cpu = Cpu::new();
cpu.reset(&mut bus);
for _ in 0..4 {
    cpu.step(&mut bus); // one instruction
}

assert_eq!(bus.memory[0x10], 0x42);
assert_eq!(cpu.regs.pc, 0x0207);
assert_eq!(cpu.cycles, 16); // 7 for the reset, then 2 + 2 + 2 + 3
```

`step` runs one whole instruction (or one interrupt entry) and returns how many
cycles it took.

## Your machine is the bus

Implement `Bus` for your computer. Every call is exactly one clock cycle, so
this is where the rest of the machine is advanced.

```rust
use m6502::{Bus, Cpu};

struct Machine {
    ram: Box<[u8; 0x10000]>,
    cycles: u64,
    output: Vec<u8>,
}

impl Bus for Machine {
    fn read(&mut self, addr: u16) -> u8 {
        self.cycles += 1; // advance your timers, video and sound here
        self.ram[addr as usize]
    }

    fn write(&mut self, addr: u16, value: u8) {
        self.cycles += 1;
        if addr == 0xD000 {
            self.output.push(value); // a memory-mapped output port
        } else {
            self.ram[addr as usize] = value;
        }
    }
}

let mut machine = Machine { ram: Box::new([0; 0x10000]), cycles: 0, output: vec![] };
// LDA #'H' / STA $D000 / LDA #'i' / STA $D000
let program = [0xA9, b'H', 0x8D, 0x00, 0xD0, 0xA9, b'i', 0x8D, 0x00, 0xD0];
machine.ram[0x0200..0x0200 + program.len()].copy_from_slice(&program);
machine.ram[0xFFFD] = 0x02; // reset vector: $0200

let mut cpu = Cpu::new();
cpu.reset(&mut machine);
for _ in 0..4 {
    cpu.step(&mut machine);
}
assert_eq!(machine.output, b"Hi");
// The machine's clock and the CPU's own count agree.
assert_eq!(machine.cycles, cpu.cycles);
```

## Interrupts

Override `irq_asserted` (a level: true while the line is held low) and
`take_nmi_edge` (true once per falling edge; clear your flag when it is read).
The CPU polls both lines once per instruction, just before its last clock cycle,
as the chip does, and takes an interrupt when the instruction ends. So a line that
goes active during an instruction's last cycle waits for the next instruction, the
first instruction of an interrupt handler always runs before another interrupt is
taken, an NMI that arrives early enough in a `BRK` or IRQ entry hijacks its vector,
and a taken branch that stays on its page polls a cycle earlier than other
instructions. This is documented for the NMOS
chips; the 65C02 is assumed to behave the same, apart from `BRK` not being hijacked.

```rust
use m6502::{Bus, Cpu, RamBus};

struct WithIrq {
    ram: RamBus,
    irq: bool,
}

impl Bus for WithIrq {
    fn read(&mut self, addr: u16) -> u8 { self.ram.read(addr) }
    fn write(&mut self, addr: u16, value: u8) { self.ram.write(addr, value) }
    fn irq_asserted(&mut self) -> bool { self.irq }
}

let mut bus = WithIrq { ram: RamBus::new(), irq: false };
bus.ram.memory[0x0200..0x0203].copy_from_slice(&[0x58, 0xEA, 0xEA]); // CLI, NOP, NOP
bus.ram.memory[0x0300..0x0305].copy_from_slice(&[0xA9, 0x01, 0x85, 0x10, 0x40]); // handler: LDA #1, STA $10, RTI
bus.ram.memory[0xFFFC..0xFFFE].copy_from_slice(&[0x00, 0x02]); // reset vector
bus.ram.memory[0xFFFE..0x10000].copy_from_slice(&[0x00, 0x03]); // IRQ vector

let mut cpu = Cpu::new();
cpu.reset(&mut bus);
cpu.step(&mut bus); // CLI: interrupts are enabled one instruction later
bus.irq = true;     // a device pulls the line low
for _ in 0..3 {
    cpu.step(&mut bus);
    if cpu.took_interrupt() {
        break;
    }
}
assert!(cpu.took_interrupt());
assert_eq!(cpu.regs.pc, 0x0300); // at the handler
```

## Choosing the chip

The type parameter of `Cpu` is the chip. It defaults to the NMOS 6502, so `Cpu`
and `Cpu::new()` mean that. For another chip, name it:

```rust
use m6502::{Cpu, Nmos, Ricoh2A03, RamBus, Variant};

// SED / LDA #$09 / CLC / ADC #$01: decimal mode adds 09 + 01 as BCD.
fn run<V: Variant>() -> u8 {
    let mut bus = RamBus::new();
    bus.memory[0x0200..0x0206].copy_from_slice(&[0xF8, 0xA9, 0x09, 0x18, 0x69, 0x01]);
    bus.memory[0xFFFD] = 0x02;
    let mut cpu = Cpu::<V>::default();
    cpu.reset(&mut bus);
    for _ in 0..4 {
        cpu.step(&mut bus);
    }
    cpu.regs.a
}

assert_eq!(run::<Nmos>(), 0x10);      // BCD: 09 + 01 = 10
assert_eq!(run::<Ricoh2A03>(), 0x0A); // the NES has no decimal circuit
```

The chips so far:

| Type | Chip | Where | What differs |
|---|---|---|---|
| `Nmos` | MOS 6502 (and 6502A/B, 6512, 6503, 6507) | Atom, Electron, BBC B, Apple II, PET, Atari | the reference |
| `NmosRevA` | the earliest MOS 6502 (before about mid-1976) | the first KIM-1s and Apple Is | `ROR` does not work: it shifts left and leaves the carry alone (measured for `ROR A` only; the memory forms are assumed to match) |
| `Mos6510` | MOS 6510 | Commodore 64 | same core; its I/O port at `$00`/`$01` is for your `Bus` |
| `Ricoh2A03` | Ricoh 2A03 / 2A07 | NES, Famicom | `ADC` and `SBC` are always binary |
| `Wdc65C02` | WDC 65C02 (W65C02S) | Apple IIc and enhanced IIe, many later machines | the CMOS instruction set (`BRA`, `STZ`, `PHX`, `TSB`, `RMB`, `BBR`, `WAI`, `STP`...), valid decimal flags, fixed `JMP (a)`, `D` cleared by interrupts, no NMI hijack of `BRK` |
| `Rockwell65C02` | Rockwell 65C02 | | the WDC chip without `WAI` and `STP` |
| `Synertek65C02` | Synertek 65C02 | | also without the bit instructions (`RMB`, `SMB`, `BBR`, `BBS`); the opcodes become NOPs |
| `Huc6280` | Hudson HuC6280 (and the HuC6280A, which differs only in its sound unit) | PC Engine, TurboGrafx-16, SuperGrafx | a 65C02 with the Rockwell bit instructions, about twenty more instructions (block transfers `TII`/`TAI`/..., `SXY`, `BSR`, `TST`, `TAM`/`TMA`, `ST0`-`ST2`, the `T` flag), its own timing, eight memory-mapping registers, the zero page and stack at `$2000`/`$2100`, and its own vectors. See below |
| `Mos65SC02` | 65SC02 (GTE, CMD), and the 65C12 of the BBC Master 128 and Compact | BBC Master 128, Master Compact | the same instruction set as the Synertek chip (no `RMB`, `SMB`, `BBR`, `BBS`, `WAI` or `STP`); tested with its data, as there is none of its own |

### The HuC6280

The HuC6280 sees a 64 KB address space, but eight mapping registers turn each 8 KB
slice of it into a bank of a 2 MB physical space. So your `Bus` is asked for
**physical** addresses, through three methods you override instead of `read` and
`write`:

- `read_physical(addr: u32)` and `write_physical(addr: u32, value)`: every memory access.
- `internal_cycle()`: a clock cycle in which the chip uses no bus (it has many).
  Tick your timer and video chip here, as you do in a read or write.

```rust
use m6502::{Bus, Cpu, Huc6280};

struct PcEngine {
    rom: Vec<u8>,
    ram: [u8; 0x8000], // banks $F8-$FB
}

impl Bus for PcEngine {
    // Never called for this chip, but the trait requires them.
    fn read(&mut self, _: u16) -> u8 { unreachable!() }
    fn write(&mut self, _: u16, _: u8) { unreachable!() }

    fn read_physical(&mut self, addr: u32) -> u8 {
        match addr {
            0x00_0000..=0x0F_FFFF => self.rom[addr as usize % self.rom.len()],
            0x1F_0000..=0x1F_7FFF => self.ram[(addr & 0x7FFF) as usize],
            _ => 0xFF, // the VDC, VCE, timer, I/O port and so on go here
        }
    }
    fn write_physical(&mut self, addr: u32, value: u8) {
        if let 0x1F_0000..=0x1F_7FFF = addr {
            self.ram[(addr & 0x7FFF) as usize] = value;
        }
    }
    fn internal_cycle(&mut self) {}
}

let mut bus = PcEngine { rom: vec![0xEA; 0x2000], ram: [0; 0x8000] };
let mut cpu = Cpu::<Huc6280>::default();
cpu.reset(&mut bus); // maps bank $00 into the top 8 KB, then reads the reset vector
cpu.step(&mut bus);  // runs one instruction
```

Things to know:

- `cpu.mpr()` and `cpu.set_mpr()` read and set the mapping registers. A program
  changes them with `TAM` and `TMA`.
- Zero page is at `$2000` and the stack at `$2100` (logical), as on the real chip.
- Vectors: IRQ2 and `BRK` `$FFF6`, IRQ1 `$FFF8`, timer `$FFFA`, NMI `$FFFC`, reset
  `$FFFE`. The core takes IRQ1 unless your `Bus::irq_vector` returns another.
- `cpu.high_speed()` says whether `CSH` chose the 7.16 MHz clock.
- Not in the CPU, so yours to provide: the timer, the interrupt masks, the I/O port,
  the VDC, the VCE and the sound unit.

The tests are Mesen-generated data, so the chip is only as accurate as Mesen. Not
checked: interrupt timing (the data has none, so the core assumes the NMOS polling),
the reset sequence, and a `TMA` with a mask of zero (undefined).

**Open questions.** There is no public datasheet, and the emulators disagree on
four points. We follow the Mesen data in each case.

| | Mesen (we follow) | MAME and Mednafen | Real hardware |
|---|---|---|---|
| `TMA` with several mask bits | ORs the registers | highest bit wins | unknown |
| `TSB`/`TRB` Z flag | `A & M` before the change | zero test of the new value | unknown |
| `CSH`/`CSL` clear T | yes | no | unknown |
| `PLP`/`RTI` B bit | cleared | MAME sets it, Mednafen keeps it | not a real bit |

`TSB`/`TRB` setting N and V from the operand is agreed by all three.

There is no public datasheet for this chip. Besides the Mesen data, the T flag, the
power-up state, the interrupt entry and the `ST0`-`ST2` addressing follow Charles
MacDonald's notes on the PC Engine / TurboGrafx-16, which he tested on a real console,
and the MAME and Mednafen HuC6280 cores were used to cross-check timings. Our thanks
to him and to those projects.

### Picking the chip at run time

`Model` lists every 6502-family chip, including two that are not in this crate:
the 65C816 and 65C802 are a different core with 24-bit addresses and live in the
separate [`m65c816`](https://crates.io/crates/m65c816) crate
([source](https://github.com/harrowm/m65c816)). `AnyCpu` builds the others from a `Model`. It **panics**
for a chip that is not here (the message says to use the `m65c816` crate), so a
missing chip can never quietly run as the wrong one; `try_new` returns an error
instead.

```rust
use m6502::{AnyCpu, Model};

let cpu = AnyCpu::new(Model::Ricoh2A03);
assert_eq!(cpu.model(), Model::Ricoh2A03);

assert!(Model::Mos6510.is_implemented());
assert!(Model::Wdc65C02.is_implemented());
assert!(Model::Hudson6280.is_implemented());
// The 65C816 is a different core, in the `m65c816` crate.
assert!(!Model::Wdc65C816.is_implemented());
assert!(AnyCpu::try_new(Model::Wdc65C816).is_err());
```

## The control pins: SYNC, RDY and SO

Beyond `IRQ` and `NMI`, the chip has three control pins that machines use. They
are optional methods on `Bus` with do-nothing defaults, so a machine that ignores
them pays nothing (the benchmark below is unchanged by them).

| Pin | Method | What it does | Who uses it |
|---|---|---|---|
| `SYNC` | `read_opcode(addr)` | called instead of `read` for the cycle that fetches an opcode | debuggers and tracers, and hooks such as fast tape loading |
| `RDY` | `rdy()` and `stalled(addr, write)` | while `rdy()` is false the processor waits, one clock cycle at a time, and calls `stalled` for each | video chips and DMA that steal cycles: the C64's VIC-II, the Atari's ANTIC, the NES, the Atari 2600's TIA |
| `SO` | `take_so_edge()` | a falling edge sets the V flag, in the cycle it arrives | the Commodore 1541 disk drive (`BVC *` waits for it) |

```rust
use m6502::{Bus, Cpu, RamBus};

/// A machine whose video chip holds RDY low for the first 20 cycles of every 100.
struct Machine {
    ram: RamBus,
    clock: u64,
    opcode_fetches: u32,
}

impl Bus for Machine {
    fn read(&mut self, addr: u16) -> u8 {
        self.clock += 1;
        self.ram.read(addr)
    }
    fn write(&mut self, addr: u16, value: u8) {
        self.clock += 1;
        self.ram.write(addr, value)
    }
    fn read_opcode(&mut self, addr: u16) -> u8 {
        self.opcode_fetches += 1; // SYNC: count instructions
        self.read(addr)
    }
    fn rdy(&mut self) -> bool {
        self.clock % 100 >= 20
    }
}

let mut machine = Machine { ram: RamBus::new(), clock: 0, opcode_fetches: 0 };
machine.ram.memory[0x0200..0x0300].fill(0xEA); // NOPs
let mut cpu = Cpu::new();
cpu.regs.pc = 0x0200;
while cpu.cycles < 1000 {
    cpu.step(&mut machine);
}
// Every clock cycle is counted, whether the processor ran or waited, and the
// video chip's share is lost: only about 80 cycles in 100 are the program's.
assert_eq!(cpu.cycles, machine.clock);
assert!(machine.opcode_fetches < 450);
```

Details that matter:

* **The NMOS chips (6502, 6510, 2A03) only wait before a read.** A write always
  goes ahead. The 65C02 waits before every cycle, writes included (as its
  datasheet says).
* **A waiting cycle repeats the pending read**, as the real address bus does, so
  the default `stalled` calls `read` and throws the result away. That also makes
  time pass in a machine that ticks its devices in `read`. Override `stalled` if
  repeated reads would have effects you do not want, or to count the stolen
  cycles yourself.
* **RDY has no effect during `reset`.**
* **`RDY` must go high again as time passes**, or the processor waits forever.
* **`SYNC` is the fetch of an instruction's opcode only.** The cycles that start
  an interrupt, an instruction's operand bytes and its data accesses are
  ordinary reads.
* **`SO` is sampled after every cycle**, so V changes in the cycle the edge
  arrives.

## Disassembling

```rust
use m6502::disasm::disassemble;

let memory = [0xB1, 0x20, 0x4C, 0x00, 0x03]; // LDA ($20),Y / JMP $0300
let first = disassemble(0, |addr| memory[addr as usize]);
assert_eq!(first.text, "LDA ($20),Y");
assert_eq!(first.length, 2);
let second = disassemble(first.length, |addr| memory[addr as usize]);
assert_eq!(second.text, "JMP $0300");
```

## Features

| Feature | Default | What it does |
|---|---|---|
| `std` | yes | Without it the crate is `no_std` (it still uses `alloc`). |
| `serde` | no | `Serialize` and `Deserialize` for `Cpu` and `Registers`. |

## What is not here

* **Timing of the rest of the machine.** The core knows nothing of video, sound
  or timers; they belong in your `Bus`.
* **The 65C816 and 65C802.** They are in the `Model` list but live in a separate
  crate, [`m65c816`](https://crates.io/crates/m65c816) ([source](https://github.com/harrowm/m65c816)):
  asking for one here is refused rather than approximated.
* **Anything beyond the pins above**: no `BE` (bus enable), `MLB` (memory lock)
  or `VPB` (vector pull) outputs, and no `PHI1`/`PHI2` clock phases. The core
  works in whole clock cycles.

## Speed

```sh
cargo run --release --example bench
```

runs 200 million emulated cycles of a mixed program (most addressing modes, a
taken branch, a call and return, a read-modify-write) on each chip and reports
the best of three runs. On an Apple M4 it manages about 1,000 to 1,120 million
cycles a second depending on model, and about 890 to 930 million with `--lines`, which
gives the bus real IRQ and NMI lines. Note however, this is on a plain RAM model.
Implementing a real bus for a memory mapped computer will reduce this figure.  The Acorn 
Atom emulator [atom-rs](https://github.com/harrowm/atom-rs) that uses this repo runs at about 200MHz.


## Testing

### The suites

Nothing here is checked against the author's own idea of how a 6502 behaves.
Each chip is run against established, independent test suites:

| Suite | What it checks | Chips |
|---|---|---|
| [SingleStepTests](https://github.com/SingleStepTests/65x02) (Tom Harte and others) | 10,000 cases for each opcode, about 2.5 million per chip. Each gives the complete registers and memory before and after one instruction **and the address, value and direction of every bus cycle**; we compare all three | NMOS 6502 and 6510 (`6502`), 2A03 (`nes6502`), WDC (`wdc65c02`), Rockwell (`rockwell65c02`), Synertek and 65SC02 (`synertek65c02`) |
| [Klaus Dormann's functional test](https://github.com/Klaus2m5/6502_65C02_functional_tests) | a 96-million-cycle program that exercises every documented instruction and flag, and traps at the first wrong result | NMOS 6502 |
| Dormann's 65C02 extended opcodes test | every instruction and addressing mode the 65C02 adds, including the bit instructions, and the changed decimal and `JMP` behaviour; 67 million cycles | WDC, Rockwell |
| Dormann's interrupt test | IRQ, NMI and `BRK` handling (a prebuilt image from the [mre/mos6502](https://github.com/mre/mos6502) project, with its concurrent BRK-and-NMI check switched off) | NMOS 6502 |
| Bruce Clark's decimal test | every `ADC` and `SBC` for every pair of operands and both carry values, checking A, N, V, Z and C (in its NMOS and 65C02 forms) | NMOS 6502, all 65C02s |
| [nestest](https://www.nesdev.org/wiki/Emulator_tests) (kevtris) | official and unofficial opcodes, run from `$C000` and compared line by line with the known-good Nintendulator log: PC, registers, flags, stack pointer and cycle count for all 8,991 instructions | 2A03 |
| blargg's NES CPU tests ([instr_test-v5, instr_misc, instr_timing, cpu_timing_test6, branch_timing_tests, cpu_dummy_reads, cpu_dummy_writes, cpu_exec_space, cpu_reset, cpu_interrupts_v2](https://github.com/christopherpow/nes-test-roms)) | every official and unofficial instruction over many combinations of registers, flags and operands, instruction and branch timing, dummy reads and writes, execution from I/O space, state after reset, and interrupt timing (CLI latency, NMI during BRK, IRQ around OAM DMA, branch delays). All five interrupt ROMs pass, with the test model's APU and PPU timing calibrated to them. They run on a small NES model (PPU vblank and NMI, APU frame counter, OAM DMA) built for the tests | 2A03 |
| [Tom Seddon's 6502 tests](https://github.com/tom-seddon/6502-tests) | the undocumented NMOS opcodes (`anc`, `arr`, `asr`, `dcp`, `isb`, `lax`, `rla`, `rra`, `sax`, `slo`, `sre`, `usbc`...) and decimal-mode `ADC`/`SBC` with invalid BCD operands, compared with a simulation from documented instructions; 1.9 billion cycles on the NMOS chip; and decimal `ADC`/`SBC` on the 65C02 | NMOS 6502, all 65C02s |
| [perfect6502](https://github.com/mist64/perfect6502), a simulation of the original 6502's transistors (the visual6502 netlist) | thousands of random programs, run with IRQ and NMI raised and dropped at random cycles, comparing the address, data and direction of every cycle. This is what checks when an interrupt is taken, `BRK` hijacking, and the delays after `CLI` and branches. Opcodes that jam the chip or that the simulation and the SingleStepTests disagree on (`ANC`, `ALR`, `ARR`, `LAS`...) are left out | NMOS 6502 |
| Michael Steil's [measurement of the early 6502's `ROR`](https://www.pagetable.com/?p=406), plus the SingleStepTests for every other opcode | `ROR A` shifts left with the carry unchanged (every input value, both carries, and the flags as the chip's PHP/PLA output recorded them). Every opcode but the rotate-right ones passes the NMOS data | the earliest 6502 |
| [SingleStepTests for the HuC6280](https://github.com/SingleStepTests/huc6280) (generated with Mesen, so only as accurate as Mesen) | every opcode, 2,500 cases each, with the registers, the eight mapping registers, memory and every bus cycle (read, write or none). Block transfers are checked for their first 500 cycles and total length. Not checked: interrupts, reset, and `TMA` with a zero mask | HuC6280 |
| The [WDC W65C02S datasheet](https://www.westerndesigncenter.com/wdc/documentation/w65c02s.pdf) | the opcode matrix (all 212 defined opcodes, and that every other opcode is a NOP), and the instruction times of Table 4-1 and Table 7-1 | WDC |

Some behaviour no suite reaches, so the crate's own tests (in `tests/`) cover it:

* `interrupts.rs`: when an NMOS 6502 takes an interrupt, which flags it pushes,
  the delay after `CLI`/`SEI`/`PLP`, and an NMI arriving during an interrupt
  entry. The SingleStepTests run one instruction at a time and cannot raise an
  interrupt at a chosen cycle.
* `cmos.rs`: each difference between the NMOS and CMOS chips, run on both side
  by side (decimal flags, `JMP ($xxFF)`, read-modify-write bus traces, the `D`
  flag after interrupts and reset, an NMI during `BRK`, `BIT #`, the undefined
  opcodes), and which chips have which of the extra instructions.
* `pins.rs`: the `SYNC`, `RDY` and `SO` pins, on every chip (which cycles are
  `SYNC`, waiting costs cycles, the NMOS/65C02 difference over writes, reset
  ignoring `RDY`, a `BVC *` wait ended by `SO`).
* `wai_stp.rs`: `WAI` and `STP`, which the SingleStepTests leave out (they cannot
  be tested one instruction at a time) and Dormann's test is built without.
* `state.rs` and `traces.rs`: the reset sequence, the power-up status, the
  `XAA`/`LXA` constant, the HuC6280's mapping registers and clock speed, and
  hand-checked bus traces for branches (including the second interrupt poll of a
  page-crossing branch), `JMP`, `JSR`/`RTS`/`RTI`, the stack instructions, the
  status pushed by `BRK` and interrupts, the 65C02 bit instructions and indexed
  addressing.
* Unit tests for the chip catalogue, the opcode tables and the disassembler, and
  every example in this README, which is run as a doctest.

These hand-written tests were checked with mutation testing
([`cargo-mutants`](https://mutants.rs)): it changes the crate's code one small
step at a time (flipping an operator, swapping a constant, emptying a function)
and counts how many changes the tests notice. Run against the source files these
tests are meant to cover (everything except the instruction ALU, which the
SingleStepTests check, and the HuC6280's instruction file), every change is caught
except those that cannot change the program's behaviour, such as `a | b` becoming
`a ^ b` when the two share no bits. Those are listed, with the reason for each,
in `.cargo/mutants.toml`.

Where the real chip and the datasheet disagree, the tests follow the chip (the
SingleStepTests were recorded from real chips) and say so: opcode `5C` takes 4
cycles where Table 7-1 says 8, and `INC abs,X` and `DEC abs,X` take 7 cycles
within a page where the datasheet's notes imply 6.

### Running them

The suites' data is not in this repository (about 1 GB); `scripts/fetch_tests.sh`
downloads it into `testdata/`. Tests that cannot find their data print `SKIPPED` and pass, so a
plain `cargo test` always works; set `REQUIRE_TEST_DATA=1` to make a missing file
a failure instead (continuous integration does).

```sh
cargo test                       # everything
cargo test --test single_step    # the SingleStepTests, every chip
OPCODE=a9 cargo test --test single_step -- --nocapture   # one opcode
cargo test --test dormann -- --nocapture                 # Dormann and Clark
cargo test --test nes_roms                               # nestest and blargg's NES tests
cargo test --test tom_seddon                             # undocumented opcodes and BCD (about 2 minutes unoptimised)
PERFECT_CASES=4000 PERFECT_SEED=2 cargo test --release --test perfect6502   # more random programs against the simulation
```

To repeat the mutation check of the hand-written tests (it takes a while: every change
rebuilds the crate):

```sh
cargo install cargo-mutants
cargo mutants --all-features -f src/lib.rs -f src/control.rs -f src/addressing.rs \
    -f src/opcodes.rs -f src/model.rs -f src/bus.rs -f src/registers.rs \
    -f src/variant.rs -f src/disasm.rs -- --lib --test interrupts --test cmos \
    --test pins --test wai_stp --test datasheet --test rev_a --test dispatch \
    --test state --test traces
```

### Coverage

```sh
cargo install cargo-llvm-cov
cargo llvm-cov
```

Line coverage of this crate is about 95% as `cargo-llvm-cov` reports it, and 99%
when the copies of the generic code for each chip are merged. Every line the
tests do not reach is an `unreachable!()` arm that guards against an impossible
combination of opcode and addressing mode. The continuous-integration job
fails if the crate drops below its floor (currently 95%), and the floor only goes
up. Coverage shows which code ran, not that it is right: that is what the suites
above are for.

## Licence

Licensed under either of the [Apache License, Version 2.0](LICENSE-APACHE) or
the [MIT licence](LICENSE-MIT), at your option.

Unless you explicitly state otherwise, any contribution you submit for
inclusion in this crate shall be dual licensed as above, without any additional
terms or conditions.
