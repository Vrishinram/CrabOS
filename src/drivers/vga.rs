use crate::arch::io::outb;

pub const VGA_WIDTH: usize = 80;
pub const VGA_HEIGHT: usize = 25;
const VGA_BUFFER: *mut u16 = 0xB8000 as *mut u16;

#[allow(dead_code)]
#[repr(u8)]
#[derive(Clone, Copy)]
pub enum Color {
    Black = 0,
    Blue = 1,
    Green = 2,
    Cyan = 3,
    Red = 4,
    Magenta = 5,
    Brown = 6,
    LightGray = 7,
    DarkGray = 8,
    LightBlue = 9,
    LightGreen = 10,
    LightCyan = 11,
    LightRed = 12,
    Pink = 13,
    Yellow = 14,
    White = 15,
}

#[inline(always)]
pub const fn color_attr(fg: Color, bg: Color) -> u8 {
    ((bg as u8) << 4) | (fg as u8)
}

pub struct VgaWriter {
    col: usize,
    row: usize,
    attr: u8,
}

impl VgaWriter {
    pub const fn new() -> Self {
        Self {
            col: 0,
            row: 0,
            attr: color_attr(Color::LightGray, Color::Black),
        }
    }

    pub fn set_color(&mut self, fg: Color, bg: Color) {
        self.attr = color_attr(fg, bg);
    }

    pub fn clear(&mut self) {
        let blank = ((self.attr as u16) << 8) | (b' ' as u16);
        unsafe {
            for i in 0..(VGA_WIDTH * VGA_HEIGHT) {
                VGA_BUFFER.add(i).write_volatile(blank);
            }
        }
        self.col = 0;
        self.row = 0;
        self.update_cursor();
    }

    pub fn write_byte(&mut self, byte: u8) {
        match byte {
            b'\n' => {
                self.col = 0;
                self.row += 1;
                if self.row >= VGA_HEIGHT {
                    self.scroll();
                }
            }
            b'\r' => {
                self.col = 0;
            }
            0x08 => {
                if self.col > 0 {
                    self.col -= 1;
                    self.put_cell(self.row, self.col, b' ');
                }
            }
            b'\t' => {
                let next = (self.col + 4) & !3;
                while self.col < next {
                    self.write_byte(b' ');
                }
            }
            0x20..=0x7E => {
                if self.col >= VGA_WIDTH {
                    self.col = 0;
                    self.row += 1;
                    if self.row >= VGA_HEIGHT {
                        self.scroll();
                    }
                }
                self.put_cell(self.row, self.col, byte);
                self.col += 1;
            }
            _ => {}
        }
        self.update_cursor();
    }

    pub fn write_str(&mut self, s: &str) {
        for b in s.bytes() {
            self.write_byte(b);
        }
    }

    #[inline(always)]
    fn put_cell(&self, row: usize, col: usize, ch: u8) {
        let cell = ((self.attr as u16) << 8) | (ch as u16);
        unsafe {
            VGA_BUFFER.add(row * VGA_WIDTH + col).write_volatile(cell);
        }
    }

    fn scroll(&mut self) {
        let blank = ((self.attr as u16) << 8) | (b' ' as u16);
        unsafe {
            for r in 1..VGA_HEIGHT {
                for c in 0..VGA_WIDTH {
                    let val = VGA_BUFFER.add(r * VGA_WIDTH + c).read_volatile();
                    VGA_BUFFER.add((r - 1) * VGA_WIDTH + c).write_volatile(val);
                }
            }
            for c in 0..VGA_WIDTH {
                VGA_BUFFER
                    .add((VGA_HEIGHT - 1) * VGA_WIDTH + c)
                    .write_volatile(blank);
            }
        }
        self.row = VGA_HEIGHT - 1;
    }

    fn update_cursor(&self) {
        let pos = (self.row * VGA_WIDTH + self.col.min(VGA_WIDTH - 1)) as u16;
        unsafe {
            outb(0x3D4, 0x0F);
            outb(0x3D5, (pos & 0xFF) as u8);
            outb(0x3D4, 0x0E);
            outb(0x3D5, ((pos >> 8) & 0xFF) as u8);
        }
    }
}
