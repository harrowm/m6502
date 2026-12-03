//! Prints every bus cycle of a tiny program: address, value, and whether it was a read, a
//! write or an opcode fetch (SYNC).
//!
//! ```sh
//! cargo run --example trace
//! ```
//!
//! Look at the cycles marked `dummy`: the real chip makes them, so this core does too.
//! `LDA $02FF,X` crosses a page and reads the wrong address first; `INC $10` writes the old
//! value back before the new one.

use m6502::{Bus, Cpu, RamBus};

struct Trace {
    ram: RamBus,
    cycle: u64,
}

impl Trace {
    fn show(&mut self, kind: &str, addr: u16, value: u8, note: &str) {
        self.cycle += 1;
        println!(
            "{:>3}  {kind:<5} ${addr:04X} = ${value:02X}  {note}",
            self.cycle
        );
    }
}

impl Bus for Trace {
    fn read(&mut self, addr: u16) -> u8 {
        let value = self.ram.read(addr);
        self.show("read", addr, value, "");
        value
    }

    fn write(&mut self, addr: u16, value: u8) {
        self.ram.write(addr, value);
        self.show("write", addr, value, "");
    }

    fn read_opcode(&mut self, addr: u16) -> u8 {
        let value = self.ram.read(addr);
        self.show("fetch", addr, value, "(SYNC)");
        value
    }
}

fn main() {
    let mut bus = Trace {
        ram: RamBus::new(),
        cycle: 0,
    };
    // LDX #$01 / LDA $02FF,X / INC $10
    let program = [0xA2, 0x01, 0xBD, 0xFF, 0x02, 0xE6, 0x10];
    bus.ram.memory[0x0200..0x0200 + program.len()].copy_from_slice(&program);
    bus.ram.memory[0xFFFD] = 0x02; // reset vector: $0200
    bus.ram.memory[0x0300] = 0x7F; // the byte LDA $02FF,X really loads
    bus.ram.memory[0x10] = 0x41;

    let mut cpu = Cpu::new();
    println!("reset: 7 cycles, ending with the reset vector at $FFFC/$FFFD");
    cpu.reset(&mut bus);
    for (name, note) in [
        ("LDX #$01", ""),
        (
            "LDA $02FF,X",
            "page crossed: cycle 4 reads $0200 (dummy), cycle 5 reads $0300",
        ),
        (
            "INC $10",
            "read-modify-write: the old value is written back (dummy) first",
        ),
    ] {
        println!("\n{name}   {note}");
        let cycles = cpu.step(&mut bus);
        println!("     -> {cycles} cycles");
    }
    assert_eq!(cpu.regs.a, 0x7F);
    assert_eq!(bus.ram.memory[0x10], 0x42);
}
