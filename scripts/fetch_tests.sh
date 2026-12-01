#!/usr/bin/env bash
# Downloads the external 6502 test suites into testdata/ (git-ignored).
#
#   testdata/65x02/            SingleStepTests (6502, nes6502 and the three 65C02 makers, v1): per-opcode JSON,
#                              cycle-by-cycle
#   testdata/6502_65C02_functional_tests/   Klaus Dormann's functional tests
#   testdata/amb5l_ca65/       ca65 port of Dormann's sources; we build the
#                              decimal test from it (needs `brew install cc65`)
#   testdata/nes/              NES CPU test ROMs (nestest and blargg's CPU tests) from
#                              christopherpow/nes-test-roms, and nestest.log
#   testdata/tom_seddon/       Tom Seddon's undocumented-opcode and BCD tests
#   testdata/huc6280/          SingleStepTests for the Hudson HuC6280 (made with Mesen)
#   testdata/perfect6502/      transistor-level 6502 simulation, and its `trace` driver
#   testdata/mre_interrupt/    prebuilt interrupt test (from the mre/mos6502 repo)
set -euo pipefail

cd "$(dirname "$0")/.."
mkdir -p testdata

clone() { # clone <url> <dir>: shallow clone, or update if already present
    if [ -d "$2/.git" ]; then
        git -C "$2" pull --ff-only
    else
        git clone --depth 1 "$1" "$2"
    fi
}

# The SingleStepTests repo is 5.7 GB, covering many CPU variants, but only the
# plain 6502 folder (1 GB, about 190 MB to download), the NES one (the 2A03) and
# the three 65C02 ones (WDC, Rockwell, Synertek) are used, so fetch only those.
if [ ! -d testdata/65x02/.git ]; then
    git clone --depth 1 --filter=blob:none --sparse \
        https://github.com/SingleStepTests/65x02.git testdata/65x02
    git -C testdata/65x02 sparse-checkout set 6502/v1 nes6502/v1 wdc65c02/v1 \
        rockwell65c02/v1 synertek65c02/v1
else
    git -C testdata/65x02 sparse-checkout set 6502/v1 nes6502/v1 wdc65c02/v1 \
        rockwell65c02/v1 synertek65c02/v1
    git -C testdata/65x02 pull --ff-only
fi
clone https://github.com/Klaus2m5/6502_65C02_functional_tests.git \
    testdata/6502_65C02_functional_tests

# Dormann's repo only ships a binary for the functional test. Bruce Clark's
# decimal test has to be assembled; as65 (Dormann's assembler) is x86-only, so
# use the ca65 port with cc65's ca65/ld65.
clone https://github.com/amb5l/6502_65C02_functional_tests.git testdata/amb5l_ca65
if command -v ca65 >/dev/null && command -v ld65 >/dev/null; then
    (cd testdata/amb5l_ca65/ca65 &&
        ca65 -l 6502_decimal_test.lst 6502_decimal_test.ca65 &&
        ld65 6502_decimal_test.o -o 6502_decimal_test.bin -C example.cfg 2>/dev/null &&
        # The same test for the 65C02 (cputype = 1): N, V and Z are valid in
        # decimal mode there, and the results differ in some cases.
        sed 's/^cputype = 0/cputype = 1/' 6502_decimal_test.ca65 > 65C02_decimal_test.ca65 &&
        ca65 -l 65C02_decimal_test.lst 65C02_decimal_test.ca65 &&
        ld65 65C02_decimal_test.o -o 65C02_decimal_test.bin -C example.cfg 2>/dev/null)
else
    echo "NOTE: ca65 not found (brew install cc65); decimal test will be skipped"
fi

# Tom Seddon's tests of undocumented opcodes and decimal mode (GPL-3.0: fetched,
# never committed). The prebuilt "generic" image in releases/ is what we run.
clone https://github.com/tom-seddon/6502-tests.git testdata/tom_seddon

# The Hudson HuC6280 SingleStepTests (generated with Mesen; about 245 MB).
clone https://github.com/SingleStepTests/huc6280.git testdata/huc6280

# perfect6502: the visual6502 transistor-level simulation of the NMOS 6502 (MIT).
# tests/perfect6502.rs runs random programs, with interrupts, on it and on us and
# compares every cycle. tools/perfect_trace.c is our driver for it.
clone https://github.com/mist64/perfect6502.git testdata/perfect6502
if command -v cc >/dev/null; then
    (cd testdata/perfect6502 &&
        cc -O2 -I. -o trace ../../tools/perfect_trace.c netlist_sim.c 2>/dev/null)
else
    echo "NOTE: no C compiler; the perfect6502 comparison will be skipped"
fi

# Prebuilt interrupt test image (the "concurrent BRK and NMI" check is disabled).
mkdir -p testdata/mre_interrupt
curl -fsSL -o testdata/mre_interrupt/6502_interrupt_test.bin \
    https://raw.githubusercontent.com/mre/mos6502/master/tests/assets/6502_interrupt_test.bin
# The ca65 source and linker config, to build the 65C02 form (D_clear = 1).
for f in 6502_interrupt_test.s linker.cfg; do
    curl -fsSL -o testdata/mre_interrupt/$f \
        https://raw.githubusercontent.com/mre/mos6502/master/tests/assets/$f
done
if command -v ca65 >/dev/null && command -v ld65 >/dev/null; then
    (cd testdata/mre_interrupt &&
        sed 's/^D_clear     = 0/D_clear     = 1/' 6502_interrupt_test.s > 65C02_interrupt_test.s &&
        ca65 -o 65C02_interrupt_test.o 65C02_interrupt_test.s &&
        ld65 -C linker.cfg 65C02_interrupt_test.o -o 65C02_interrupt_test.bin)
fi

# NES test ROMs: only the two we run. No licence is stated for them, so they are
# fetched, never committed.
mkdir -p testdata/nes
if [ ! -d testdata/nes/roms/.git ]; then
    git clone --depth 1 --filter=blob:none --sparse \
        https://github.com/christopherpow/nes-test-roms.git testdata/nes/roms
fi
git -C testdata/nes/roms sparse-checkout set other instr_test-v5 instr_misc instr_timing \
    cpu_timing_test6 branch_timing_tests cpu_dummy_reads cpu_dummy_writes cpu_exec_space \
    cpu_interrupts_v2 cpu_reset
git -C testdata/nes/roms pull --ff-only
curl -fsSL -o testdata/nes/nestest.log https://www.qmtpro.com/~nes/misc/nestest.log

echo "Test data ready in testdata/"
