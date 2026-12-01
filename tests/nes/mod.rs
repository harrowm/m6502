//! Just enough of an NES for the CPU test ROMs: NROM/CNROM cartridge, a PPU
//! with vblank/NMI timing, `$2006`/`$2007`, OAM and open bus (but no rendering),
//! an APU with a frame counter, length counters and the frame IRQ (no sound),
//! and OAM DMA. Everything is clocked from inside `Bus::read`/`write`, one
//! CPU cycle at a time, as the crate intends.
#![allow(dead_code)]

use std::path::Path;

use m6502::Bus;

const LENGTHS: [u8; 32] = [
    10, 254, 20, 2, 40, 4, 80, 6, 160, 8, 60, 10, 14, 12, 26, 14, 12, 16, 24, 18, 48, 20, 96, 22,
    192, 24, 72, 26, 16, 28, 32, 30,
];

pub struct Nes {
    ram: [u8; 0x800],
    pub work_ram: [u8; 0x2000],
    prg: Vec<u8>,
    chr: Vec<u8>,
    chr_ram: bool,
    vertical: bool,
    /// The CPU data bus: what an unmapped read returns.
    latch: u8,
    pub cycles: u64,
    dma: Option<Dma>,
    irq_line: bool,
    // PPU
    ctrl: u8,
    mask: u8,
    vbl: bool,
    nmi_out: bool,
    nmi_edge: bool,
    dot: u32,
    line: u32,
    odd_frame: bool,
    ppu_latch: u8,
    v: u16,
    t: u16,
    w: bool,
    read_buffer: u8,
    oam_addr: u8,
    oam: [u8; 256],
    vram: [u8; 0x800],
    palette: [u8; 32],
    // APU
    length: [u8; 4],
    halt: [bool; 4],
    enabled: [bool; 4],
    frame_cycle: u32,
    five_step: bool,
    irq_inhibit: bool,
    frame_irq: bool,
    pending_4017: Option<(u32, u8)>,
    // Controller 1
    pub buttons: u8,
    shift: u8,
    strobe: bool,
}

impl Nes {
    /// Load an iNES file (mapper 0 or 3, which behave the same with one CHR bank).
    pub fn from_ines(path: &Path) -> Self {
        let rom = std::fs::read(path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
        assert_eq!(&rom[..4], b"NES\x1a", "{path:?} is not an iNES file");
        let mapper = (rom[6] >> 4) | (rom[7] & 0xF0);
        assert!(mapper == 0 || mapper == 3, "{path:?}: mapper {mapper}");
        let prg_len = usize::from(rom[4]) * 0x4000;
        let start = 16 + if rom[6] & 4 != 0 { 512 } else { 0 };
        let chr_len = usize::from(rom[5]) * 0x2000;
        let chr_ram = chr_len == 0;
        let chr = if chr_ram {
            vec![0; 0x2000]
        } else {
            rom[start + prg_len..start + prg_len + chr_len].to_vec()
        };
        Nes {
            ram: [0; 0x800],
            work_ram: [0; 0x2000],
            prg: rom[start..start + prg_len].to_vec(),
            chr,
            chr_ram,
            vertical: rom[6] & 1 != 0,
            latch: 0,
            cycles: 0,
            dma: None,
            irq_line: false,
            ctrl: 0,
            mask: 0,
            vbl: false,
            nmi_out: false,
            nmi_edge: false,
            dot: 0,
            line: 0,
            odd_frame: false,
            ppu_latch: 0,
            v: 0,
            t: 0,
            w: false,
            read_buffer: 0,
            oam_addr: 0,
            oam: [0; 256],
            vram: [0; 0x800],
            palette: [0; 32],
            length: [0; 4],
            halt: [false; 4],
            enabled: [false; 4],
            frame_cycle: 0,
            five_step: false,
            irq_inhibit: false,
            frame_irq: false,
            pending_4017: None,
            buttons: 0,
            shift: 0,
            strobe: false,
        }
    }

    pub fn ram(&self) -> &[u8] {
        &self.ram
    }

    /// What is on the first nametable as text (tile numbers are ASCII in
    /// blargg's ROMs), one line per row, blank rows dropped.
    pub fn screen_text(&self) -> String {
        let mut out = String::new();
        for row in 0..30 {
            let line: String = (0..32)
                .map(
                    |col| match self.vram[self.nt_index(0x2000 + row * 32 + col)] {
                        c @ 0x20..=0x7E => c as char,
                        _ => ' ',
                    },
                )
                .collect();
            if !line.trim().is_empty() {
                out += line.trim_end();
                out.push('\n');
            }
        }
        out
    }

    // ---- clocking ---------------------------------------------------------

    /// Where in a CPU cycle the CPU's access happens, in PPU dots (of 3). The
    /// PPU is two dots into the cycle when a register is read or written, and
    /// the third dot, the APU's step and the CPU's interrupt sampling come
    /// after. Blargg's interrupt ROMs only pass with this phase (0 and 1 do
    /// not; 3 fails `3-nmi_and_irq`).
    const DOTS_BEFORE_ACCESS: u32 = 2;

    /// Start a CPU cycle: the PPU runs up to the point of the access.
    fn tick(&mut self) {
        self.cycles += 1;
        for _ in 0..Self::DOTS_BEFORE_ACCESS {
            self.ppu_dot();
        }
    }

    /// Finish a CPU cycle: the rest of the PPU's dots, and the APU's cycle.
    fn finish_cycle(&mut self) {
        for _ in Self::DOTS_BEFORE_ACCESS..3 {
            self.ppu_dot();
        }
        self.apu_cycle();
    }

    fn ppu_dot(&mut self) {
        self.dot += 1;
        let rendering = self.mask & 0x18 != 0;
        if self.line == 261 && self.dot == 339 && self.odd_frame && rendering {
            self.dot = 340; // the pre-render line is a dot shorter on odd frames
        }
        if self.dot == 341 {
            self.dot = 0;
            self.line += 1;
            if self.line == 262 {
                self.line = 0;
                self.odd_frame = !self.odd_frame;
            }
        }
        if self.line == 241 && self.dot == 1 {
            self.vbl = true;
        } else if self.line == 261 && self.dot == 1 {
            self.vbl = false;
        }
        self.update_nmi();
    }

    fn update_nmi(&mut self) {
        let out = self.vbl && self.ctrl & 0x80 != 0;
        if out && !self.nmi_out {
            self.nmi_edge = true;
        }
        self.nmi_out = out;
    }

    fn apu_cycle(&mut self) {
        self.irq_line = self.frame_irq;
        if let Some((delay, value)) = self.pending_4017 {
            if delay == 1 {
                self.pending_4017 = None;
                self.frame_cycle = 0;
                self.five_step = value & 0x80 != 0;
                if self.five_step {
                    self.half_frame();
                }
            } else {
                self.pending_4017 = Some((delay - 1, value));
            }
        }
        self.frame_cycle += 1;
        let (half_at, last) = if self.five_step {
            (37281, 37282)
        } else {
            (29829, 29830)
        };
        if self.frame_cycle == 14913 || self.frame_cycle == half_at {
            self.half_frame();
        }
        if !self.five_step && !self.irq_inhibit && (29828..=29830).contains(&self.frame_cycle) {
            self.frame_irq = true;
        }
        if self.frame_cycle == last {
            self.frame_cycle = 0;
        }
    }

    fn half_frame(&mut self) {
        for i in 0..4 {
            if !self.halt[i] && self.length[i] > 0 {
                self.length[i] -= 1;
            }
        }
    }

    // ---- PPU memory -------------------------------------------------------

    fn nt_index(&self, addr: u16) -> usize {
        let table = if self.vertical {
            (addr >> 10) & 1
        } else {
            (addr >> 11) & 1
        };
        usize::from(table << 10 | (addr & 0x3FF))
    }

    fn palette_index(addr: u16) -> usize {
        let i = usize::from(addr & 0x1F);
        if i & 0x13 == 0x10 { i & !0x10 } else { i }
    }

    fn ppu_read(&self, addr: u16) -> u8 {
        match addr & 0x3FFF {
            a @ 0..=0x1FFF => self.chr[usize::from(a)],
            a @ 0x2000..=0x3EFF => self.vram[self.nt_index(a)],
            a => self.palette[Self::palette_index(a)],
        }
    }

    fn ppu_write(&mut self, addr: u16, value: u8) {
        match addr & 0x3FFF {
            a @ 0..=0x1FFF => {
                if self.chr_ram {
                    self.chr[usize::from(a)] = value;
                }
            }
            a @ 0x2000..=0x3EFF => {
                let i = self.nt_index(a);
                self.vram[i] = value;
            }
            a => self.palette[Self::palette_index(a)] = value,
        }
    }

    fn ppu_reg_read(&mut self, reg: u16) -> u8 {
        let value = match reg {
            2 => {
                let status = u8::from(self.vbl) << 7 | self.ppu_latch & 0x1F;
                self.vbl = false;
                self.w = false;
                self.update_nmi();
                status
            }
            4 => {
                let v = self.oam[usize::from(self.oam_addr)];
                if self.oam_addr & 3 == 2 { v & 0xE3 } else { v }
            }
            7 => {
                let addr = self.v & 0x3FFF;
                let v = if addr >= 0x3F00 {
                    self.read_buffer = self.vram[self.nt_index(addr - 0x1000)];
                    self.ppu_read(addr) & 0x3F | self.ppu_latch & 0xC0
                } else {
                    let next = self.ppu_read(addr);
                    std::mem::replace(&mut self.read_buffer, next)
                };
                self.v = self.v.wrapping_add(if self.ctrl & 4 != 0 { 32 } else { 1 });
                v
            }
            _ => self.ppu_latch, // write-only registers read as the PPU's open bus
        };
        self.ppu_latch = value;
        value
    }

    fn ppu_reg_write(&mut self, reg: u16, value: u8) {
        self.ppu_latch = value;
        match reg {
            0 => {
                self.ctrl = value;
                self.t = self.t & !0x0C00 | u16::from(value & 3) << 10;
                self.update_nmi();
            }
            1 => self.mask = value,
            3 => self.oam_addr = value,
            4 => {
                self.oam[usize::from(self.oam_addr)] = value;
                self.oam_addr = self.oam_addr.wrapping_add(1);
            }
            5 => {
                if self.w {
                    self.t =
                        self.t & !0x73E0 | u16::from(value & 7) << 12 | u16::from(value >> 3) << 5;
                } else {
                    self.t = self.t & !0x1F | u16::from(value >> 3);
                }
                self.w = !self.w;
            }
            6 => {
                if self.w {
                    self.t = self.t & 0xFF00 | u16::from(value);
                    self.v = self.t;
                } else {
                    self.t = self.t & 0x00FF | u16::from(value & 0x3F) << 8;
                }
                self.w = !self.w;
            }
            7 => {
                self.ppu_write(self.v, value);
                self.v = self.v.wrapping_add(if self.ctrl & 4 != 0 { 32 } else { 1 });
            }
            _ => {}
        }
    }

    // ---- the CPU's view ---------------------------------------------------

    fn access_read(&mut self, addr: u16) -> u8 {
        match addr {
            0x0000..=0x1FFF => self.ram[usize::from(addr) & 0x7FF],
            0x2000..=0x3FFF => self.ppu_reg_read(addr & 7),
            0x4015 => {
                let status = (0..4).fold(0, |s, i| s | u8::from(self.length[i] > 0) << i)
                    | u8::from(self.frame_irq) << 6
                    | self.latch & 0x20;
                self.frame_irq = false;
                status
            }
            0x4016 => {
                if self.strobe {
                    self.shift = self.buttons;
                }
                let bit = self.shift & 1;
                self.shift = self.shift >> 1 | 0x80;
                0x40 | bit
            }
            0x4017 => 0x40, // no second controller
            0x6000..=0x7FFF => self.work_ram[usize::from(addr) - 0x6000],
            0x8000..=0xFFFF => self.prg[usize::from(addr - 0x8000) % self.prg.len()],
            _ => self.latch,
        }
    }

    fn access_write(&mut self, addr: u16, value: u8) {
        match addr {
            0x0000..=0x1FFF => self.ram[usize::from(addr) & 0x7FF] = value,
            0x2000..=0x3FFF => self.ppu_reg_write(addr & 7, value),
            0x4000 | 0x4004 | 0x400C => {
                self.halt[usize::from((addr - 0x4000) / 4)] = value & 0x20 != 0
            }
            0x4008 => self.halt[2] = value & 0x80 != 0,
            0x4003 | 0x4007 | 0x400B | 0x400F => {
                let i = usize::from((addr - 0x4000) / 4);
                if self.enabled[i] {
                    self.length[i] = LENGTHS[usize::from(value >> 3)];
                }
            }
            0x4014 => self.oam_dma(value),
            0x4015 => {
                for i in 0..4 {
                    self.enabled[i] = value >> i & 1 != 0;
                    if !self.enabled[i] {
                        self.length[i] = 0;
                    }
                }
            }
            0x4016 => {
                self.strobe = value & 1 != 0;
                self.shift = self.buttons;
            }
            0x4017 => {
                self.irq_inhibit = value & 0x40 != 0;
                if self.irq_inhibit {
                    self.frame_irq = false;
                }
                // The counter restarts three or four cycles later, by cycle parity.
                // (A write on an even cycle takes effect after 3 cycles and on
                // an odd one after 4, on the wiki's count; these are one more,
                // which is what the interrupt ROMs' timing needs given how
                // this model counts the cycle of the write itself.)
                self.pending_4017 = Some((if self.cycles % 2 == 0 { 4 } else { 5 }, value));
            }
            0x6000..=0x7FFF => self.work_ram[usize::from(addr) - 0x6000] = value,
            _ => {}
        }
    }

    /// Start copying a page to OAM. The CPU is held through RDY, for 513 cycles
    /// (514 if the halt starts on an odd cycle).
    fn oam_dma(&mut self, page: u8) {
        self.dma = Some(Dma {
            page,
            left: 513 + ((self.cycles + 1) % 2) as u32,
            byte: 0,
        });
    }

    /// One cycle of DMA: halt (and align), then 256 pairs of read and write.
    fn dma_cycle(&mut self) {
        self.tick();
        self.finish_cycle();
        let Some(mut dma) = self.dma.take() else {
            return;
        };
        dma.left -= 1;
        if dma.left < 512 {
            let i = 511 - dma.left;
            if i % 2 == 0 {
                let addr = u16::from(dma.page) << 8 | (i / 2) as u16;
                dma.byte = self.access_read(addr);
            } else {
                self.ppu_reg_write(4, dma.byte);
            }
        }
        if dma.left > 0 {
            self.dma = Some(dma);
        }
    }
}

struct Dma {
    page: u8,
    left: u32,
    byte: u8,
}

impl Bus for Nes {
    fn read(&mut self, addr: u16) -> u8 {
        self.tick();
        self.latch = self.access_read(addr);
        self.finish_cycle();
        self.latch
    }

    fn write(&mut self, addr: u16, value: u8) {
        self.tick();
        self.latch = value;
        self.access_write(addr, value);
        self.finish_cycle();
    }

    fn rdy(&mut self) -> bool {
        self.dma.is_none()
    }

    fn stalled(&mut self, _addr: u16, _write: bool) {
        self.dma_cycle();
    }

    fn irq_asserted(&mut self) -> bool {
        // The CPU sees the APU's IRQ a cycle after the flag is set.
        self.irq_line
    }

    fn take_nmi_edge(&mut self) -> bool {
        std::mem::take(&mut self.nmi_edge)
    }
}
