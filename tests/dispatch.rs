//! The generated dispatch (src/dispatch.rs) decides "does this instruction change I after the
//! interrupt poll?" from the opcode byte alone. Check that matches the mnemonic in every table.

use m6502::opcodes::{Mnemonic, OPCODES, ROCKWELL_OPCODES, SYNERTEK_OPCODES, WDC_OPCODES};

#[test]
fn the_late_i_change_opcodes_are_exactly_cli_sei_plp() {
    for (name, table) in [
        ("nmos", &OPCODES),
        ("wdc", &WDC_OPCODES),
        ("rockwell", &ROCKWELL_OPCODES),
        ("synertek", &SYNERTEK_OPCODES),
    ] {
        for (opcode, (mnemonic, _)) in table.iter().enumerate() {
            let by_mnemonic = matches!(mnemonic, Mnemonic::CLI | Mnemonic::SEI | Mnemonic::PLP);
            let by_opcode = matches!(opcode, 0x58 | 0x78 | 0x28);
            assert_eq!(
                by_mnemonic, by_opcode,
                "{name} opcode {opcode:#04x} ({mnemonic:?})"
            );
        }
    }
}
