# m6502

A cycle-accurate 6502 core for emulators, in Rust.

* **Every bus access, in order.** The core makes the same reads and writes, in
  the same order, as the real chip, including the "dummy" cycles (the extra read
  when an indexed address crosses a page, the double write of a
  read-modify-write instruction). Because each access is one clock cycle, your
  machine can advance its video, timers and sound inside `Bus::read` and
  `Bus::write` and stay in step with the processor.
* **Tested against the real thing's behaviour.** It passes Tom Harte's
  SingleStepTests (millions of cases, including the bus cycle of every step) for
  each chip, Klaus Dormann's functional, 65C02 extended-opcode and interrupt
  tests and Bruce Clark's decimal-mode test, and its opcode table and
  instruction times are checked against the WDC W65C02S datasheet. The
  undocumented NMOS opcodes are implemented.
* **Several chips.** The NMOS 6502 (Acorn Atom, Electron, BBC Model B, Apple II,
  PET, Atari...), the 6510 of the Commodore 64, the Ricoh 2A03 of the NES and
  the WDC 65C02 (BBC Master and later machines). Pick the chip at compile time
  (`Cpu<V>`) or at run time (`AnyCpu`).
* **`no_std`**, no `unsafe`, no dependencies. Optional `serde` support saves and
  restores a CPU.
* Interrupts are modelled closely: NMI edges, level-triggered IRQ, the one
  instruction delay after `CLI`, `SEI` and `PLP`, and an NMI that hijacks a
  `BRK` or IRQ in progress.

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
The CPU polls them between instructions, as the chip does.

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
| `Mos6510` | MOS 6510 | Commodore 64 | same core; its I/O port at `$00`/`$01` is for your `Bus` |
| `Ricoh2A03` | Ricoh 2A03 / 2A07 | NES, Famicom | `ADC` and `SBC` are always binary |
| `Wdc65C02` | WDC 65C02 (W65C02S) | BBC Master, Apple IIc/IIe, many others | the CMOS instruction set (`BRA`, `STZ`, `PHX`, `TSB`, `RMB`, `BBR`, `WAI`, `STP`...), valid decimal flags, fixed `JMP (a)`, `D` cleared by interrupts |

### Picking the chip at run time

`Model` lists every 6502-family chip, including ones that are not implemented
yet (the Rockwell and Synertek 65C02s, the 65SC02, the HuC6280, the 65C816).
`AnyCpu` builds one from a
`Model`. It **panics** for a chip that is not implemented, so a missing chip
can never quietly run as the wrong one; `try_new` returns an error instead.

```rust
use m6502::{AnyCpu, Model};

let cpu = AnyCpu::new(Model::Ricoh2A03);
assert_eq!(cpu.model(), Model::Ricoh2A03);

assert!(Model::Mos6510.is_implemented());
assert!(Model::Wdc65C02.is_implemented());
assert!(!Model::Rockwell65C02.is_implemented());
assert!(AnyCpu::try_new(Model::Rockwell65C02).is_err());
```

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
* **The other 65C02 makers, the HuC6280 and the 65C816.** They are in the
  `Model` list and will be added; until then they are refused rather than
  approximated. The Rockwell and Synertek 65C02s differ from the WDC one only in
  which of the extra instructions they have.
* **RDY, SYNC and SO pins.** `Bus` has the IRQ and NMI lines only.

## Testing

The integration tests need data that is not in the repository (about 1 GB);
`scripts/fetch_tests.sh` in the
[atom-rs repository](https://github.com/harrowm/atom-rs) downloads it. Tests that
cannot find their data say `SKIPPED` and pass; set `REQUIRE_TEST_DATA=1` to
make them fail instead.

## Licence

Licensed under either of the [Apache License, Version 2.0](LICENSE-APACHE) or
the [MIT licence](LICENSE-MIT), at your option.

Unless you explicitly state otherwise, any contribution you submit for
inclusion in this crate shall be dual licensed as above, without any additional
terms or conditions.
