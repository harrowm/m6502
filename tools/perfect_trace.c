/* Runs the visual6502 transistor-level simulation of the NMOS 6502
 * (perfect6502, https://github.com/mist64/perfect6502) on test cases from
 * stdin and prints its bus activity, one line per clock cycle. Used by
 * tests/perfect6502.rs; built by scripts/fetch_tests.sh. Not part of the crate.
 *
 * Input, repeated until end of file (all integers little-endian):
 *   65536 bytes   initial memory
 *   u32           number of cycles to trace
 *   u32           number of pin events
 *   events:       u32 cycle, u8 pin (0 = IRQ, 1 = NMI), u8 level (0 = low = asserted)
 *                 the pin changes at the start of that cycle, counted from the
 *                 first opcode fetch
 *
 * Output per case: a header line "R a x y sp p pc" (the registers at the first
 * opcode fetch), then per cycle "AAAA DD r|w".
 */
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "perfect6502.c"

#define SYNC_NODE 539

static int read_exact(void *buf, size_t n)
{
	return fread(buf, 1, n, stdin) == n;
}

int main(void)
{
	static uint8_t initial[65536];
	while (read_exact(initial, sizeof initial)) {
		uint32_t ncycles, nevents;
		if (!read_exact(&ncycles, 4) || !read_exact(&nevents, 4)) return 1;
		uint32_t ev_cycle[256];
		uint8_t ev_pin[256], ev_level[256];
		if (nevents > 256) return 1;
		for (uint32_t i = 0; i < nevents; i++) {
			if (!read_exact(&ev_cycle[i], 4) || !read_exact(&ev_pin[i], 1) ||
			    !read_exact(&ev_level[i], 1)) return 1;
		}

		memcpy(memory, initial, sizeof initial);
		void *state = initAndResetChip();

		/* Run the reset sequence (it ends by reading the vector at $FFFC/$FFFD)
		 * and stop in the first half of the first opcode fetch. */
		int guard = 0, vector_read = 0;
		for (;;) {
			BOOL clk = isNodeHigh(state, clk0);
			step(state);
			if (clk) { /* first half of a cycle: the clock is now low */
				if (vector_read && isNodeHigh(state, SYNC_NODE)) break;
			} else if (readAddressBus(state) == 0xFFFD) {
				vector_read = 1;
			}
			if (++guard > 1000) { printf("NOSYNC\n"); return 1; }
		}
		/* The first half-cycle of cycle 0 has been done. */
		printf("R %02x %02x %02x %02x %02x %04x\n", readA(state), readX(state),
		       readY(state), readSP(state), readP(state), readPC(state));

		for (uint32_t c = 0; c < ncycles; c++) {
			if (c > 0) step(state); /* first half (cycle 0's was done above) */
			for (uint32_t i = 0; i < nevents; i++) {
				if (ev_cycle[i] == c) {
					setNode(state, ev_pin[i] ? nmi : irq, ev_level[i]);
					recalcNodeList(state);
				}
			}
			step(state); /* second half: memory is handled here */
			printf("%04x %02x %c\n", readAddressBus(state), readDataBus(state),
			       readRW(state) ? 'r' : 'w');
		}
		destroyChip(state);
		printf("END\n");
		fflush(stdout);
	}
	return 0;
}
