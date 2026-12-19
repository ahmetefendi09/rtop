#![allow(dead_code)]

use crate::sys::{humanize, SortMode, SysStats};
use crate::theme::Gradients;
use noto_sans_mono_bitmap::{get_raster, get_raster_width, FontWeight, RasterHeight};
use std::collections::VecDeque;

const FONT_H: RasterHeight = RasterHeight::Size16;
const CELL_H: i32 = 16;

pub struct UiState<'a> {
    pub show_cpu: bool,
    pub show_mem: bool,
    pub show_net: bool,
    pub show_proc: bool,
    pub show_disks: bool,
    pub net_auto: bool,
    pub net_sync: bool,
    pub sort: SortMode,
    pub reverse: bool,
    pub per_core: bool,
    pub paused: bool,
    pub filtering: bool,
    pub filter: &'a str,
    pub selected: usize, // 0 = secim yok (btop gibi), 1..=N = secili satir
    pub interval_ms: u64,
    pub status_msg: Option<&'a str>,
}

#[derive(Clone, Copy)]
enum BoxGlyph {
    H,
    V,
    TL,
    TR,
    BL,
    BR,
    TitleL,  // ┐
    TitleR,  // ┌
    TitleLD, // ┘
    TitleRD, // └
    DivL,    // ├
    DivR,    // ┤
    DivU,    // ┬
    DivD,    // ┴
}

#[derive(Clone, Copy)]
enum Sym {
    Up,
    Down,
    Left,
    Right,
    TriUp,
    TriDown,
    Enter,
    Meter,
    ScrollThumb,
}

// btop'un terminal hucre izgarasini dogrudan piksel tamponunda cizen motor
struct Grid<'a> {
    buf: &'a mut [u32],
    pw: i32,
    ph: i32,
    cw: i32,
    ch: i32,
    cols: i32,
    rows: i32,
    ox: i32,
    oy: i32,
}

impl<'a> Grid<'a> {
    fn new(buf: &'a mut [u32], w: usize, h: usize) -> Self {
        let cw = get_raster_width(FontWeight::Regular, FONT_H) as i32;
        let ch = CELL_H;
        let pw = w as i32;
        let ph = h as i32;
        let cols = (pw / cw).max(1);
        let rows = (ph / ch).max(1);
        let ox = (pw - cols * cw) / 2;
        let oy = (ph - rows * ch) / 2;
        Self {
            buf,
            pw,
            ph,
            cw,
            ch,
            cols,
            rows,
            ox,
            oy,
        }
    }

    fn clear(&mut self) {
        self.buf.fill(crate::theme::p().main_bg);
    }

    #[inline]
    fn px(&mut self, x: i32, y: i32, col: u32) {
        if x >= 0 && y >= 0 && x < self.pw && y < self.ph {
            self.buf[(y * self.pw + x) as usize] = col;
        }
    }

    #[inline]
    fn blend(&mut self, x: i32, y: i32, fg: u32, alpha: u8) {
        if alpha == 0 || x < 0 || y < 0 || x >= self.pw || y >= self.ph {
            return;
        }
        let idx = (y * self.pw + x) as usize;
        if alpha == 255 {
            self.buf[idx] = fg;
            return;
        }
        let bg = self.buf[idx];
        let a = alpha as u32;
        let inv = 255 - a;
        let r = (((fg >> 16) & 0xFF) * a + ((bg >> 16) & 0xFF) * inv) / 255;
        let g = (((fg >> 8) & 0xFF) * a + ((bg >> 8) & 0xFF) * inv) / 255;
        let b = ((fg & 0xFF) * a + (bg & 0xFF) * inv) / 255;
        self.buf[idx] = (r << 16) | (g << 8) | b;
    }

    fn rect_px(&mut self, x: i32, y: i32, w: i32, h: i32, col: u32) {
        if w <= 0 || h <= 0 {
            return;
        }
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + w).min(self.pw);
        let y1 = (y + h).min(self.ph);
        for py in y0..y1 {
            let row = (py * self.pw) as usize;
            for px in x0..x1 {
                self.buf[row + px as usize] = col;
            }
        }
    }

    fn cell_xy(&self, col: i32, row: i32) -> Option<(i32, i32)> {
        if col < 0 || row < 0 || col >= self.cols || row >= self.rows {
            return None;
        }
        Some((self.ox + col * self.cw, self.oy + row * self.ch))
    }

    fn fill_cells(&mut self, col: i32, row: i32, w: i32, h: i32, bg: u32) {
        if w <= 0 || h <= 0 {
            return;
        }
        let c0 = col.max(0);
        let r0 = row.max(0);
        let c1 = (col + w).min(self.cols);
        let r1 = (row + h).min(self.rows);
        if c0 >= c1 || r0 >= r1 {
            return;
        }
        self.rect_px(
            self.ox + c0 * self.cw,
            self.oy + r0 * self.ch,
            (c1 - c0) * self.cw,
            (r1 - r0) * self.ch,
            bg,
        );
    }

    fn put_char(&mut self, col: i32, row: i32, ch: char, fg: u32, bg: Option<u32>, bold: bool) {
        let Some((x, y)) = self.cell_xy(col, row) else {
            return;
        };
        if let Some(b) = bg {
            self.rect_px(x, y, self.cw, self.ch, b);
        }
        if ch == ' ' {
            return;
        }
        if ch == '°' {
            let cx = x as f32 + self.cw as f32 * 0.5;
            let cy = y as f32 + self.ch as f32 * 0.28;
            let r = (self.cw as f32 * 0.22).clamp(1.6, 2.4);
            let x0 = (cx - r - 1.5).floor() as i32;
            let x1 = (cx + r + 1.5).ceil() as i32;
            let y0 = (cy - r - 1.5).floor() as i32;
            let y1 = (cy + r + 1.5).ceil() as i32;
            for py in y0..=y1 {
                for px in x0..=x1 {
                    let dx = px as f32 - cx;
                    let dy = py as f32 - cy;
                    let diff = ((dx * dx + dy * dy).sqrt() - r).abs();
                    if diff < 0.9 {
                        let alpha = ((1.0 - diff / 0.9) * 255.0).round() as u8;
                        self.blend(px, py, fg, alpha);
                    }
                }
            }
            return;
        }
        if let Some(raster) = get_raster(ch, FontWeight::Regular, FONT_H) {
            for (ry, rrow) in raster.raster().iter().enumerate() {
                for (rx, &alpha) in rrow.iter().enumerate() {
                    if alpha > 0 {
                        self.blend(x + rx as i32, y + ry as i32, fg, alpha);
                        if bold {
                            self.blend(x + rx as i32 + 1, y + ry as i32, fg, (alpha as u16 * 3 / 4) as u8);
                        }
                    }
                }
            }
        }
    }

    fn put_str(&mut self, col: i32, row: i32, s: &str, fg: u32, bg: Option<u32>, bold: bool) -> i32 {
        let mut c = col;
        for ch in s.chars() {
            if c >= self.cols {
                break;
            }
            self.put_char(c, row, ch, fg, bg, bold);
            c += 1;
        }
        c
    }

    fn put_str_r(&mut self, right_col: i32, row: i32, s: &str, fg: u32, bg: Option<u32>, bold: bool) {
        let len = s.chars().count() as i32;
        self.put_str(right_col - len, row, s, fg, bg, bold);
    }

    fn put_box(&mut self, col: i32, row: i32, g: BoxGlyph, fg: u32) {
        let Some((x, y)) = self.cell_xy(col, row) else {
            return;
        };
        self.rect_px(x, y, self.cw, self.ch, crate::theme::p().main_bg);
        let mx = x + self.cw / 2;
        let my = y + self.ch / 2;
        let rx = x + self.cw;
        let by = y + self.ch;

        match g {
            BoxGlyph::H => self.rect_px(x, my, self.cw, 1, fg),
            BoxGlyph::V => self.rect_px(mx, y, 1, self.ch, fg),
            BoxGlyph::TL | BoxGlyph::TR | BoxGlyph::BL | BoxGlyph::BR => {
                if !crate::theme::p().rounded_corners {
                    match g {
                        BoxGlyph::TL => {
                            self.rect_px(mx, my, rx - mx, 1, fg);
                            self.rect_px(mx, my, 1, by - my, fg);
                        }
                        BoxGlyph::TR => {
                            self.rect_px(x, my, (mx - x) + 1, 1, fg);
                            self.rect_px(mx, my, 1, by - my, fg);
                        }
                        BoxGlyph::BL => {
                            self.rect_px(mx, my, rx - mx, 1, fg);
                            self.rect_px(mx, y, 1, (my - y) + 1, fg);
                        }
                        BoxGlyph::BR => {
                            self.rect_px(x, my, (mx - x) + 1, 1, fg);
                            self.rect_px(mx, y, 1, (my - y) + 1, fg);
                        }
                        _ => {}
                    }
                } else {
                    let r = ((self.cw / 2) - 1).min((self.ch / 2) - 1).clamp(2, 4);
                    let rf = r as f32;
                    let (cx, cy, x0, x1, y0, y1) = match g {
                        BoxGlyph::TL => {
                            if rx > mx + r + 1 {
                                self.rect_px(mx + r + 1, my, rx - (mx + r + 1), 1, fg);
                            }
                            if by > my + r + 1 {
                                self.rect_px(mx, my + r + 1, 1, by - (my + r + 1), fg);
                            }
                            (mx + r, my + r, mx, mx + r, my, my + r)
                        }
                        BoxGlyph::TR => {
                            if mx - r > x {
                                self.rect_px(x, my, (mx - r) - x, 1, fg);
                            }
                            if by > my + r + 1 {
                                self.rect_px(mx, my + r + 1, 1, by - (my + r + 1), fg);
                            }
                            (mx - r, my + r, mx - r, mx, my, my + r)
                        }
                        BoxGlyph::BL => {
                            if rx > mx + r + 1 {
                                self.rect_px(mx + r + 1, my, rx - (mx + r + 1), 1, fg);
                            }
                            if my - r > y {
                                self.rect_px(mx, y, 1, (my - r) - y, fg);
                            }
                            (mx + r, my - r, mx, mx + r, my - r, my)
                        }
                        BoxGlyph::BR => {
                            if mx - r > x {
                                self.rect_px(x, my, (mx - r) - x, 1, fg);
                            }
                            if my - r > y {
                                self.rect_px(mx, y, 1, (my - r) - y, fg);
                            }
                            (mx - r, my - r, mx - r, mx, my - r, my)
                        }
                        _ => unreachable!(),
                    };
                    for py in y0..=y1 {
                        for px in x0..=x1 {
                            let dx = (px - cx) as f32;
                            let dy = (py - cy) as f32;
                            let diff = ((dx * dx + dy * dy).sqrt() - rf).abs();
                            if diff < 1.0 {
                                let alpha = ((1.0 - diff) * 255.0).round() as u8;
                                self.blend(px, py, fg, alpha);
                            }
                        }
                    }
                }
            }
            BoxGlyph::TitleL => {
                self.rect_px(x, my, (mx - x) + 1, 1, fg);
                self.rect_px(mx, my, 1, by - my, fg);
            }
            BoxGlyph::TitleR => {
                self.rect_px(mx, my, rx - mx, 1, fg);
                self.rect_px(mx, my, 1, by - my, fg);
            }
            BoxGlyph::TitleLD => {
                self.rect_px(x, my, (mx - x) + 1, 1, fg);
                self.rect_px(mx, y, 1, (my - y) + 1, fg);
            }
            BoxGlyph::TitleRD => {
                self.rect_px(mx, my, rx - mx, 1, fg);
                self.rect_px(mx, y, 1, (my - y) + 1, fg);
            }
            BoxGlyph::DivL => {
                self.rect_px(mx, y, 1, self.ch, fg);
                self.rect_px(mx, my, rx - mx, 1, fg);
            }
            BoxGlyph::DivR => {
                self.rect_px(mx, y, 1, self.ch, fg);
                self.rect_px(x, my, (mx - x) + 1, 1, fg);
            }
            BoxGlyph::DivU => {
                self.rect_px(x, my, self.cw, 1, fg);
                self.rect_px(mx, my, 1, by - my, fg);
            }
            BoxGlyph::DivD => {
                self.rect_px(x, my, self.cw, 1, fg);
                self.rect_px(mx, y, 1, (my - y) + 1, fg);
            }
        }
    }

    fn put_superscript(&mut self, col: i32, row: i32, num: u8, fg: u32) {
        let Some((x, y)) = self.cell_xy(col, row) else {
            return;
        };
        self.rect_px(x, y, self.cw, self.ch, crate::theme::p().main_bg);
        let bits: [u8; 5] = match num {
            1 => [0b010, 0b110, 0b010, 0b010, 0b111],
            2 => [0b110, 0b001, 0b010, 0b100, 0b111],
            3 => [0b110, 0b001, 0b010, 0b001, 0b110],
            4 => [0b101, 0b101, 0b111, 0b001, 0b001],
            _ => [0b111, 0b101, 0b101, 0b101, 0b111],
        };
        let sx = x + 3;
        let sy = y + 2;
        for (ry, &mask) in bits.iter().enumerate() {
            for rx in 0..3 {
                if (mask >> (2 - rx)) & 1 == 1 {
                    self.px(sx + rx, sy + ry as i32, fg);
                }
            }
        }
    }

    fn put_sym(&mut self, col: i32, row: i32, sym: Sym, fg: u32, bg: Option<u32>) {
        let Some((x, y)) = self.cell_xy(col, row) else {
            return;
        };
        if let Some(b) = bg {
            self.rect_px(x, y, self.cw, self.ch, b);
        }
        let mx = x + self.cw / 2;
        let my = y + self.ch / 2;
        match sym {
            Sym::Meter => {
                // btop'taki ■ karakteri
                self.rect_px(x + 1, y + 4, (self.cw - 2).max(3), (self.ch - 8).max(4), fg);
            }
            Sym::ScrollThumb => {
                self.rect_px(x + 1, y, (self.cw - 2).max(4), self.ch, fg);
            }
            Sym::Up => {
                self.rect_px(mx, y + 3, 1, self.ch - 6, fg);
                self.px(mx - 1, y + 4, fg);
                self.px(mx + 1, y + 4, fg);
                self.px(mx - 2, y + 5, fg);
                self.px(mx + 2, y + 5, fg);
            }
            Sym::Down => {
                let by = y + self.ch - 4;
                self.rect_px(mx, y + 3, 1, self.ch - 6, fg);
                self.px(mx - 1, by - 1, fg);
                self.px(mx + 1, by - 1, fg);
                self.px(mx - 2, by - 2, fg);
                self.px(mx + 2, by - 2, fg);
            }
            Sym::Left => {
                self.rect_px(x + 1, my, self.cw - 2, 1, fg);
                self.px(x + 2, my - 1, fg);
                self.px(x + 2, my + 1, fg);
                self.px(x + 3, my - 2, fg);
                self.px(x + 3, my + 2, fg);
            }
            Sym::Right => {
                let rx = x + self.cw - 2;
                self.rect_px(x + 1, my, self.cw - 2, 1, fg);
                self.px(rx - 1, my - 1, fg);
                self.px(rx - 1, my + 1, fg);
                self.px(rx - 2, my - 2, fg);
                self.px(rx - 2, my + 2, fg);
            }
            Sym::TriUp => {
                for r in 0..4 {
                    self.rect_px(mx - r, y + 5 + r, r * 2 + 1, 1, fg);
                }
            }
            Sym::TriDown => {
                for r in 0..4 {
                    let w = (3 - r) * 2 + 1;
                    self.rect_px(mx - (3 - r), y + 6 + r, w, 1, fg);
                }
            }
            Sym::Enter => {
                self.rect_px(x + self.cw - 2, y + 4, 1, my - (y + 4) + 1, fg);
                self.rect_px(x + 2, my, self.cw - 3, 1, fg);
                self.px(x + 3, my - 1, fg);
                self.px(x + 3, my + 1, fg);
                self.px(x + 4, my - 2, fg);
                self.px(x + 4, my + 2, fg);
            }
        }
    }

    // btop'un 2x4 Braille karakterini hucreye birebir cizer
    fn put_braille(
        &mut self,
        col: i32,
        row: i32,
        left_lvl: i32,
        right_lvl: i32,
        invert: bool,
        fg: u32,
        bg_dots: bool,
    ) {
        let Some((x, y)) = self.cell_xy(col, row) else {
            return;
        };
        let lx = x + 1;
        let rx = (x + self.cw - 3).max(lx + 2);
        let ys = [y + 1, y + 5, y + 9, y + 13];

        if bg_dots {
            // btop graph_bg = "⣀" (en alttaki 2 nokta, inactive_fg)
            self.rect_px(lx, ys[3], 2, 2, crate::theme::p().inactive_fg);
            self.rect_px(rx, ys[3], 2, 2, crate::theme::p().inactive_fg);
        }

        let ll = left_lvl.clamp(0, 4);
        let rl = right_lvl.clamp(0, 4);

        for k in 0..ll {
            let py = if invert { ys[k as usize] } else { ys[(3 - k) as usize] };
            self.rect_px(lx, py, 2, 2, fg);
        }
        for k in 0..rl {
            let py = if invert { ys[k as usize] } else { ys[(3 - k) as usize] };
            self.rect_px(rx, py, 2, 2, fg);
        }
    }

    // btop_draw.cpp -> Draw::createBox()
    fn create_box(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        line_col: u32,
        fill: bool,
        title: &str,
        title2: &str,
        num: u8,
    ) {
        if w < 4 || h < 3 {
            return;
        }
        if fill {
            self.fill_cells(x + 1, y + 1, w - 2, h - 2, crate::theme::p().main_bg);
        }
        for c in (x + 1)..(x + w - 1) {
            self.put_box(c, y, BoxGlyph::H, line_col);
            self.put_box(c, y + h - 1, BoxGlyph::H, line_col);
        }
        for r in (y + 1)..(y + h - 1) {
            self.put_box(x, r, BoxGlyph::V, line_col);
            self.put_box(x + w - 1, r, BoxGlyph::V, line_col);
        }
        self.put_box(x, y, BoxGlyph::TL, line_col);
        self.put_box(x + w - 1, y, BoxGlyph::TR, line_col);
        self.put_box(x, y + h - 1, BoxGlyph::BL, line_col);
        self.put_box(x + w - 1, y + h - 1, BoxGlyph::BR, line_col);

        if !title.is_empty() {
            let mut cx = x + 2;
            self.put_box(cx, y, BoxGlyph::TitleL, line_col);
            cx += 1;
            if num > 0 {
                self.put_superscript(cx, y, num, crate::theme::p().hi_fg);
                cx += 1;
            }
            cx = self.put_str(cx, y, title, crate::theme::p().title, Some(crate::theme::p().main_bg), true);
            self.put_box(cx, y, BoxGlyph::TitleR, line_col);
        }

        if !title2.is_empty() {
            let mut cx = x + 2;
            self.put_box(cx, y + h - 1, BoxGlyph::TitleLD, line_col);
            cx += 1;
            cx = self.put_str(cx, y + h - 1, title2, crate::theme::p().title, Some(crate::theme::p().main_bg), true);
            self.put_box(cx, y + h - 1, BoxGlyph::TitleRD, line_col);
        }
    }

    // btop_draw.cpp -> Draw::Meter::operator()
    fn draw_meter(&mut self, x: i32, y: i32, width: i32, value: i32, grad: &[u32; 101], invert: bool) {
        if width < 1 {
            return;
        }
        let val = value.clamp(0, 100);
        for i in 1..=width {
            let pct = ((i as f64) * 100.0 / (width as f64)).round() as i32;
            let col = if val >= pct {
                let gi = if invert { 100 - pct } else { pct }.clamp(0, 100) as usize;
                grad[gi]
            } else {
                crate::theme::p().meter_bg
            };
            self.put_sym(x + i - 1, y, Sym::Meter, col, Some(crate::theme::p().main_bg));
        }
    }

    // btop_draw.cpp -> Draw::Graph::_create() birebir algoritmasi
    fn draw_graph_f32(
        &mut self,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        data: &VecDeque<f32>,
        grad: &[u32; 101],
        invert: bool,
        no_zero: bool,
        bg_dots: bool,
    ) {
        if width < 1 || height < 1 {
            return;
        }
        let need = (width as usize) * 2;
        let len = data.len();
        let mod_v: f32 = if height == 1 { 0.3 } else { 0.1 };

        let sample = |slot: usize| -> Option<f32> {
            // Saga hizali ornek okuyucu (henuz veri olmayan sol kisim bos kalir)
            if len >= need {
                Some(data[len - need + slot])
            } else {
                let pad = need - len;
                if slot < pad {
                    None
                } else {
                    Some(data[slot - pad])
                }
            }
        };

        for c in 0..(width as usize) {
            let s0 = sample(c * 2).map(|v| v.clamp(0.0, 100.0));
            let s1 = sample(c * 2 + 1).map(|v| v.clamp(0.0, 100.0));

            if s0.is_none() && s1.is_none() {
                if height == 1 && bg_dots {
                    self.put_braille(x + c as i32, y, 0, 0, invert, grad[0], true);
                }
                continue;
            }

            if height == 1 {
                let l0 = s0.map_or(0, |v| quantize(v, 0.0, 100.0, mod_v, if no_zero { 1 } else { 0 }));
                let l1 = s1.map_or(0, |v| quantize(v, 0.0, 100.0, mod_v, if no_zero { 1 } else { 0 }));
                let gi = s0.unwrap_or(0.0).max(s1.unwrap_or(0.0)).round().clamp(0.0, 100.0) as usize;
                self.put_braille(x + c as i32, y, l0, l1, invert, grad[gi], bg_dots);
            } else {
                for row_i in 0..height {
                    let horizon = if invert { height - 1 - row_i } else { row_i };
                    let cur_high = (100.0 * (height - horizon) as f32 / height as f32).round();
                    let cur_low = (100.0 * (height - (horizon + 1)) as f32 / height as f32).round();
                    let cmin = if no_zero && horizon == height - 1 { 1 } else { 0 };
                    let l0 = s0.map_or(0, |v| quantize(v, cur_low, cur_high, mod_v, cmin));
                    let l1 = s1.map_or(0, |v| quantize(v, cur_low, cur_high, mod_v, cmin));
                    if l0 == 0 && l1 == 0 {
                        continue;
                    }

                    let gi = if invert {
                        ((row_i + 1) * 100 / height).clamp(0, 100) as usize
                    } else {
                        (100 - (row_i * 100 / height)).clamp(0, 100) as usize
                    };
                    self.put_braille(x + c as i32, y + row_i, l0, l1, invert, grad[gi], false);
                }
            }
        }
    }
}

fn quantize(val: f32, low: f32, high: f32, mod_v: f32, clamp_min: i32) -> i32 {
    if val >= high {
        4
    } else if val <= low {
        clamp_min
    } else {
        let span = (high - low).max(1.0);
        (((val - low) * 4.0 / span) + mod_v).round() as i32
    }
    .clamp(clamp_min, 4)
}

fn trunc_plus(s: &str, max_len: usize) -> String {
    if max_len == 0 {
        return String::new();
    }
    let cnt = s.chars().count();
    if cnt <= max_len {
        return s.to_string();
    }
    if max_len == 1 {
        return "+".into();
    }
    let mut out: String = s.chars().take(max_len - 1).collect();
    out.push('+');
    out
}

fn trunc_plain(s: &str, max_len: usize) -> String {
    s.chars().take(max_len).collect()
}

pub fn render(
    buf: &mut [u32],
    w: usize,
    h: usize,
    stats: &SysStats,
    grads: &Gradients,
    ui: &UiState<'_>,
    scroll: &mut usize,
) {
    let mut g = Grid::new(buf, w, h);
    g.clear();

    if g.cols < 64 || g.rows < 20 {
        g.put_str(1, 1, "Pencere cok kucuk (en az 64x20 hucre)", crate::theme::p().hi_fg, None, true);
        return;
    }

    // ==================== btop_draw.cpp -> Draw::calcSizes() ====================
    let tw = g.cols;
    let th = g.rows;

    let any_lower = ui.show_mem || ui.show_net || ui.show_proc;
    let cpu_h = if ui.show_cpu {
        if !any_lower {
            th
        } else {
            ((th as f64) * 0.32).ceil().max(8.0) as i32
        }
    } else {
        0
    };

    let mem_w = if ui.show_mem || ui.show_net {
        if ui.show_proc {
            ((tw as f64) * 0.45).round() as i32
        } else {
            tw
        }
    } else {
        0
    };

    let mem_h = if ui.show_mem {
        if ui.show_net {
            ((th as f64) * (100.0 - (if ui.show_cpu { 32.0 } else { 0.0 }) - 28.0) / 100.0)
                .floor()
                .max(8.0) as i32
        } else {
            th - cpu_h
        }
    } else {
        0
    };

    let net_h = if ui.show_net {
        (th - cpu_h - mem_h).max(6)
    } else {
        0
    };

    let proc_x = mem_w;
    let proc_w = tw - mem_w;
    let proc_y = cpu_h;
    let proc_h = th - cpu_h;

    // ==================== 1. CPU BOX ====================
    if ui.show_cpu && cpu_h >= 6 {
        draw_cpu(&mut g, 0, 0, tw, cpu_h, stats, grads, ui);
    }

    // ==================== 2. MEM + DISKS BOX ====================
    if ui.show_mem && mem_w >= 24 && mem_h >= 6 {
        draw_mem(&mut g, 0, cpu_h, mem_w, mem_h, stats, grads, ui);
    }

    // ==================== 3. NET BOX ====================
    if ui.show_net && mem_w >= 24 && net_h >= 6 {
        draw_net(&mut g, 0, cpu_h + mem_h, mem_w, net_h, stats, grads, ui);
    }

    // ==================== 4. PROC BOX ====================
    if ui.show_proc && proc_w >= 34 && proc_h >= 8 {
        draw_proc(&mut g, proc_x, proc_y, proc_w, proc_h, stats, grads, ui, scroll);
    }
}

fn draw_cpu(
    g: &mut Grid<'_>,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    stats: &SysStats,
    grads: &Gradients,
    ui: &UiState<'_>,
) {
    let show_temp = stats.cpu_temp_c.is_some();
    let core_count = stats.cpu_cores.len().max(1) as i32;

    // btop_draw.cpp -> Cpu inner box olculeri
    let max_b_w = w - (w / 3);
    let mut b_cols = ((core_count + 1) as f64 / (h - 5).max(1) as f64).ceil().max(1.0) as i32;
    if b_cols == 1 && core_count >= 2 && 2 * (15 + 6 * (show_temp as i32)) < max_b_w {
        b_cols = 2;
    }
    let b_col_size;
    let b_width;
    if b_cols * (21 + 12 * (show_temp as i32)) < max_b_w {
        b_col_size = 2;
        b_width = ((21 + 12 * (show_temp as i32)) * b_cols - (b_cols - 1)).max(29);
    } else if b_cols * (15 + 6 * (show_temp as i32)) < max_b_w {
        b_col_size = 1;
        b_width = (15 + 6 * (show_temp as i32)) * b_cols - (b_cols - 1);
    } else {
        b_col_size = 0;
        let step = 8 + 6 * (show_temp as i32);
        b_cols = (max_b_w / step).max(1);
        b_width = (step * b_cols + 1).min(max_b_w);
    }
    let b_height = ((core_count as f64 / b_cols as f64).ceil() as i32 + 4).min(h - 2);
    let b_x = x + w - b_width - 1;
    let b_y = y + ((h - 2) as f64 / 2.0).ceil() as i32 - (b_height as f64 / 2.0).ceil() as i32 + 1;

    g.create_box(x, y, w, h, crate::theme::p().cpu_box, true, "cpu", "", 1);

    // Ust sekmeler: menu, preset *, saat, pil, - 1000ms +
    let mut cx = x + 9;
    g.put_box(cx, y, BoxGlyph::TitleL, crate::theme::p().cpu_box);
    cx += 1;
    cx = g.put_str(cx, y, "m", crate::theme::p().hi_fg, Some(crate::theme::p().main_bg), true);
    cx = g.put_str(cx, y, "enu", crate::theme::p().title, Some(crate::theme::p().main_bg), true);
    g.put_box(cx, y, BoxGlyph::TitleR, crate::theme::p().cpu_box);

    cx = x + 15;
    g.put_box(cx, y, BoxGlyph::TitleL, crate::theme::p().cpu_box);
    cx += 1;
    cx = g.put_str(cx, y, "p", crate::theme::p().hi_fg, Some(crate::theme::p().main_bg), true);
    cx = g.put_str(cx, y, "reset *", crate::theme::p().title, Some(crate::theme::p().main_bg), true);
    g.put_box(cx, y, BoxGlyph::TitleR, crate::theme::p().cpu_box);
    let left_used_end = cx + 2;

    // Sag ust: - 1000ms +
    let upd_s = format!("{}ms", ui.interval_ms);
    let upd_x = x + w - upd_s.len() as i32 - 7;
    let mut ux = upd_x;
    g.put_box(ux, y, BoxGlyph::TitleL, crate::theme::p().cpu_box);
    ux += 1;
    ux = g.put_str(ux, y, "- ", crate::theme::p().hi_fg, Some(crate::theme::p().main_bg), true);
    ux = g.put_str(ux, y, &upd_s, crate::theme::p().title, Some(crate::theme::p().main_bg), true);
    ux = g.put_str(ux, y, " +", crate::theme::p().hi_fg, Some(crate::theme::p().main_bg), true);
    g.put_box(ux, y, BoxGlyph::TitleR, crate::theme::p().cpu_box);

    let mut right_limit = upd_x - 1;

    // Pil gostergesi (btop stili: BATv 54% ■■■■■■ 04:50 4.61W)
    if let Some(bat) = &stats.battery {
        let show_meter = w >= 100;
        let pct_s = format!("{}%", bat.pct);
        let watt_s = bat
            .watts
            .filter(|&wt| wt > 0.05)
            .map(|wt| format!(" {:.2}W", wt))
            .unwrap_or_default();
        let time_s = if bat.time_str.is_empty() {
            String::new()
        } else {
            format!(" {}", bat.time_str)
        };
        let total_len = 4 + 1 + pct_s.len() as i32
            + if show_meter { 11 } else { 0 }
            + time_s.len() as i32
            + watt_s.len() as i32
            + 2;
        let bx = right_limit - total_len;
        if bx > left_used_end + 14 {
            let mut p = bx;
            g.put_box(p, y, BoxGlyph::TitleL, crate::theme::p().cpu_box);
            p += 1;
            p = g.put_str(p, y, "BAT", crate::theme::p().title, Some(crate::theme::p().main_bg), true);
            match bat.status {
                '^' => g.put_sym(p, y, Sym::TriUp, crate::theme::p().title, Some(crate::theme::p().main_bg)),
                'v' => g.put_sym(p, y, Sym::TriDown, crate::theme::p().title, Some(crate::theme::p().main_bg)),
                '#' => g.put_sym(p, y, Sym::Meter, crate::theme::p().title, Some(crate::theme::p().main_bg)),
                _ => g.put_char(p, y, 'o', crate::theme::p().title, Some(crate::theme::p().main_bg), true),
            }
            p += 1;
            p = g.put_str(p, y, &format!(" {}", pct_s), crate::theme::p().title, Some(crate::theme::p().main_bg), true);
            if show_meter {
                g.put_char(p, y, ' ', crate::theme::p().title, Some(crate::theme::p().main_bg), false);
                p += 1;
                g.draw_meter(p, y, 10, bat.pct, &grads.cpu, true);
                p += 10;
            }
            if !time_s.is_empty() {
                p = g.put_str(p, y, &time_s, crate::theme::p().title, Some(crate::theme::p().main_bg), true);
            }
            if !watt_s.is_empty() {
                p = g.put_str(p, y, &watt_s, crate::theme::p().title, Some(crate::theme::p().main_bg), true);
            }
            g.put_box(p, y, BoxGlyph::TitleR, crate::theme::p().cpu_box);
            right_limit = bx - 1;
        }
    }

    // Ortada canli saat (btop imzasi)
    let clk_w = stats.clock.len() as i32 + 2;
    let clk_x = x + (w - clk_w) / 2;
    if clk_x > left_used_end && clk_x + clk_w < right_limit {
        let mut p = clk_x;
        g.put_box(p, y, BoxGlyph::TitleL, crate::theme::p().cpu_box);
        p += 1;
        p = g.put_str(p, y, &stats.clock, crate::theme::p().title, Some(crate::theme::p().main_bg), true);
        g.put_box(p, y, BoxGlyph::TitleR, crate::theme::p().cpu_box);
    }

    // Sol alan: Aynali ust + alt Braille CPU grafigi (btop varsayilani)
    let graph_w = (w - b_width - 3).max(4);
    let inner_h = h - 2;
    let up_h = ((inner_h as f64) / 2.0).ceil() as i32;
    let lo_h = inner_h - up_h;

    g.draw_graph_f32(x + 1, y + 1, graph_w, up_h, &stats.cpu_history, &grads.cpu, false, true, false);
    if lo_h > 0 {
        g.draw_graph_f32(x + 1, y + 1 + up_h, graph_w, lo_h, &stats.cpu_history, &grads.cpu, true, true, false);
    }

    // Uptime (sol alt, graph_text rengi)
    let up_s = format!("up {}", stats.uptime);
    g.put_str(x + 2, y + h - 2, &up_s, crate::theme::p().graph_text, None, false);

    // Sag ic kutu (div_line #303030)
    let max_title = (b_width - stats.cpu_freq_str.len() as i32 - 8).max(6) as usize;
    let cpu_title = trunc_plain(&stats.cpu_model, max_title);
    g.create_box(b_x, b_y, b_width, b_height, crate::theme::p().div_line, true, &cpu_title, "", 0);

    // Sag ustte CPU frekansi
    if !stats.cpu_freq_str.is_empty() {
        let fx = b_x + b_width - stats.cpu_freq_str.len() as i32 - 3;
        if fx > b_x + cpu_title.len() as i32 + 4 {
            g.put_box(fx, b_y, BoxGlyph::TitleL, crate::theme::p().div_line);
            let end = g.put_str(fx + 1, b_y, &stats.cpu_freq_str, crate::theme::p().title, Some(crate::theme::p().main_bg), true);
            g.put_box(end, b_y, BoxGlyph::TitleR, crate::theme::p().div_line);
        }
    }

    // Satir 1: CPU [meter] 12% [temp graph] 34°C
    let r1 = b_y + 1;
    g.put_str(b_x + 1, r1, "CPU ", crate::theme::p().main_fg, None, true);
    let show_tgraph = show_temp && (b_col_size > 1 || b_cols > 1);
    let right_reserved = 5 + if show_temp { 6 + if show_tgraph { 6 } else { 0 } } else { 0 };
    let meter_w = (b_width - 6 - right_reserved).max(3);
    let tot_i = stats.cpu_total.round() as i32;
    g.draw_meter(b_x + 5, r1, meter_w, tot_i, &grads.cpu, false);

    let mut rx = b_x + 5 + meter_w;
    let pct_col = grads.cpu[tot_i.clamp(0, 100) as usize];
    rx = g.put_str(rx, r1, &format!("{:>4}", tot_i), pct_col, None, false);
    rx = g.put_str(rx, r1, "%", crate::theme::p().main_fg, None, false);

    if let Some(t) = stats.cpu_temp_c {
        let ti = ((t * 100.0 / stats.cpu_temp_max).round() as i32).clamp(0, 100) as usize;
        let tcol = grads.temp[ti];
        if show_tgraph {
            rx += 1;
            g.draw_graph_f32(rx, r1, 5, 1, &stats.temp_history, &grads.temp, false, false, true);
            rx += 5;
        }
        rx = g.put_str(rx, r1, &format!("{:>3}", t.round() as i32), tcol, None, false);
        g.put_str(rx, r1, "°C", crate::theme::p().main_fg, None, false);
    }

    // Cekirdek satirlari: C0 [5-cell mini braille]  2%  28C
    let hide_core_temps = !stats.core_temps.iter().any(|t| t.is_some());
    let extra_w = if b_cols == 1 && (!show_temp || hide_core_temps) { 6 } else { 0 };
    let col_w = (b_width - 2) / b_cols.max(1);
    let max_core_rows = (b_height - 3).max(1);
    let per_col = ((core_count as f64 / b_cols as f64).ceil() as i32).min(max_core_rows);

    for (i, &pct) in stats.cpu_cores.iter().enumerate() {
        let ii = i as i32;
        let col = ii / per_col.max(1);
        let row = ii % per_col.max(1);
        if col >= b_cols || row >= max_core_rows {
            break;
        }
        let cx0 = b_x + 1 + col * col_w;
        let cy0 = b_y + 2 + row;
        if col > 0 && cx0 - 1 > b_x + 1 {
            g.put_box(cx0 - 1, cy0, BoxGlyph::V, crate::theme::p().div_line);
        }
        let mut p = g.put_str(cx0, cy0, "C", crate::theme::p().main_fg, None, true);
        p = g.put_str(p, cy0, &format!("{:<2}", i), crate::theme::p().main_fg, None, false);

        let mini_w = if b_col_size == 0 { 0 } else { (col_w - 10 - if !hide_core_temps { 6 } else { 0 } + extra_w).clamp(3, (col_w - 10 - if !hide_core_temps { 6 } else { 0 }).max(3)) };
        if mini_w > 0 {
            if let Some(chist) = stats.core_histories.get(i) {
                g.draw_graph_f32(p, cy0, mini_w, 1, chist, &grads.cpu, false, false, true);
            }
            p += mini_w;
        }

        let pi = pct.round() as i32;
        let pcol = grads.cpu[pi.clamp(0, 100) as usize];
        p = g.put_str(p, cy0, &format!("{:>3}", pi), pcol, None, false);
        p = g.put_str(p, cy0, "%", crate::theme::p().main_fg, None, false);

        if let Some(Some(ct)) = stats.core_temps.get(i) {
            if p + 5 < cx0 + col_w {
                let ci = ((ct * 100.0 / stats.cpu_temp_max).round() as i32).clamp(0, 100) as usize;
                let ccol = grads.temp[ci];
                p = g.put_str(p, cy0, &format!("{:>3}", ct.round() as i32), ccol, None, false);
                g.put_str(p, cy0, "°C", crate::theme::p().main_fg, None, false);
            }
        }
    }

    // Alt satir: saga hizali Load avg
    let load_lbl = "Load avg:";
    let load_val = format!(" {}", stats.load_avg);
    let total_l = (load_lbl.len() + load_val.len()) as i32;
    let lx = (b_x + b_width - 1 - total_l).max(b_x + 1);
    let ly = b_y + b_height - 2;
    let end = g.put_str(lx, ly, load_lbl, crate::theme::p().main_fg, None, true);
    g.put_str(end, ly, &load_val, crate::theme::p().main_fg, None, false);
}

fn draw_mem(
    g: &mut Grid<'_>,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    stats: &SysStats,
    grads: &Gradients,
    ui: &UiState<'_>,
) {
    let show_disks = ui.show_disks && w >= 42;
    let mem_w = if show_disks {
        let mut mw = ((w - 3) as f64 / 2.0).ceil() as i32;
        mw += mw % 2;
        mw
    } else {
        w - 1
    };
    let div_x = x + mem_w;
    let disks_w = w - mem_w - 2;

    g.create_box(x, y, w, h, crate::theme::p().mem_box, true, "mem", "", 2);

    // "disks" sekmesi
    let dtab_x = if show_disks { div_x + 2 } else { x + w - 9 };
    g.put_box(dtab_x, y, BoxGlyph::TitleL, crate::theme::p().mem_box);
    let mut p = g.put_str(dtab_x + 1, y, "d", crate::theme::p().hi_fg, Some(crate::theme::p().main_bg), show_disks);
    p = g.put_str(p, y, "isks", crate::theme::p().title, Some(crate::theme::p().main_bg), show_disks);
    g.put_box(p, y, BoxGlyph::TitleR, crate::theme::p().mem_box);

    if show_disks {
        g.put_box(div_x, y, BoxGlyph::DivU, crate::theme::p().mem_box);
        g.put_box(div_x, y + h - 1, BoxGlyph::DivD, crate::theme::p().mem_box);
        for r in (y + 1)..(y + h - 1) {
            g.put_box(div_x, r, BoxGlyph::V, crate::theme::p().div_line);
        }
    }

    // ---- SOL YARI: RAM + GECMIS BRAILLE GRAFIKLERI ----
    let inner_w = mem_w - 2;
    let mut cy = y + 1;

    g.put_str(x + 2, cy, "Total:", crate::theme::p().title, None, true);
    g.put_str_r(
        x + mem_w - 1,
        cy,
        &humanize(stats.mem_total_kb * 1024, false, false, false),
        crate::theme::p().title,
        None,
        true,
    );
    cy += 1;

    let items: [(&str, u64, &VecDeque<f32>, &[u32; 101]); 4] = [
        ("Used", stats.mem_used_kb, &stats.mem_used_hist, &grads.used),
        ("Available", stats.mem_avail_kb, &stats.mem_avail_hist, &grads.available),
        ("Cached", stats.mem_cached_kb, &stats.mem_cached_hist, &grads.cached),
        ("Free", stats.mem_free_kb, &stats.mem_free_hist, &grads.free),
    ];

    let rows_left = h - 3;
    let gh = ((rows_left - 4) / 4).clamp(1, 3);
    let big_mem = mem_w > 21;

    for (label, kb, hist, grad) in items {
        if cy + 1 >= y + h - 1 {
            break;
        }
        // Ayirici cizgi uzerine baslik ve boyut (btop_draw.cpp birebir)
        g.put_box(x, cy, BoxGlyph::DivL, crate::theme::p().mem_box);
        for c in (x + 1)..(x + mem_w) {
            g.put_box(c, cy, BoxGlyph::H, crate::theme::p().div_line);
        }
        g.put_box(
            x + mem_w,
            cy,
            BoxGlyph::DivR,
            if show_disks { crate::theme::p().div_line } else { crate::theme::p().mem_box },
        );

        let short_lbl = if big_mem {
            format!("{}:", label)
        } else {
            format!("{}:", &label[..label.len().min(5)])
        };
        g.put_str(x + 2, cy, &short_lbl, crate::theme::p().main_fg, Some(crate::theme::p().main_bg), false);
        let h_str = humanize(kb * 1024, false, false, false);
        g.put_str_r(x + mem_w - 1, cy, &h_str, crate::theme::p().main_fg, Some(crate::theme::p().main_bg), false);
        cy += 1;

        let pct = ((kb as f64 / stats.mem_total_kb.max(1) as f64) * 100.0).round() as i32;
        let pct_s = format!("{:>3}%", pct);
        let draw_h = gh.min((y + h - 1 - cy).max(1));

        let gw = (mem_w - 8).max(3);
        g.draw_graph_f32(x + 2, cy, gw, draw_h, hist, grad, false, false, false);
        g.put_str_r(x + mem_w - 1, cy, &pct_s, crate::theme::p().main_fg, None, false);
        cy += draw_h;
    }

    if cy < y + h - 1 {
        g.put_box(x, cy, BoxGlyph::DivL, crate::theme::p().mem_box);
        for c in (x + 1)..(x + mem_w) {
            g.put_box(c, cy, BoxGlyph::H, crate::theme::p().div_line);
        }
        g.put_box(
            x + mem_w,
            cy,
            BoxGlyph::DivR,
            if show_disks { crate::theme::p().div_line } else { crate::theme::p().mem_box },
        );
    }

    // ---- SAG YARI: DISKS + SWAP ----
    if show_disks {
        let mut dy = y + 1;
        let big_disk = disks_w >= 25;
        let show_free_row = (stats.disks.len() as i32) * 3 <= h - 2;

        for d in &stats.disks {
            if dy + 1 >= y + h - 1 {
                break;
            }
            // Disk ust ayirici cizgisi: ├root────────113 GiB┤
            g.put_box(div_x, dy, BoxGlyph::DivL, crate::theme::p().div_line);
            for c in (div_x + 1)..(x + w - 1) {
                g.put_box(c, dy, BoxGlyph::H, crate::theme::p().div_line);
            }
            g.put_box(x + w - 1, dy, BoxGlyph::DivR, crate::theme::p().mem_box);

            g.put_str(
                div_x + 1,
                dy,
                &trunc_plain(&d.name, (disks_w - 8).max(4) as usize),
                crate::theme::p().title,
                Some(crate::theme::p().main_bg),
                true,
            );
            let tot_s = humanize(d.total_b, !big_disk, false, false);
            g.put_str_r(x + w - 2, dy, &tot_s, crate::theme::p().title, Some(crate::theme::p().main_bg), true);
            dy += 1;

            if dy >= y + h - 1 {
                break;
            }
            let used_s = humanize(d.used_b, !big_disk, false, false);
            if big_disk {
                let pre = format!(" Used: {:>3}% ", d.used_pct);
                let px = g.put_str(div_x + 1, dy, &pre, crate::theme::p().main_fg, None, false);
                let val_w = 10;
                let mw = (x + w - 1 - val_w - px).max(3);
                g.draw_meter(px, dy, mw, d.used_pct, &grads.used, false);
                g.put_str_r(x + w - 2, dy, &used_s, crate::theme::p().main_fg, None, false);
            } else {
                let px = g.put_str(div_x + 1, dy, "U ", crate::theme::p().main_fg, None, false);
                let mw = (x + w - 7 - px).max(3);
                g.draw_meter(px, dy, mw, d.used_pct, &grads.used, false);
                g.put_str_r(x + w - 2, dy, &used_s, crate::theme::p().main_fg, None, false);
            }
            dy += 1;

            if show_free_row && dy < y + h - 1 {
                let free_s = humanize(d.free_b, !big_disk, false, false);
                if big_disk {
                    let pre = format!(" Free: {:>3}% ", d.free_pct);
                    let px = g.put_str(div_x + 1, dy, &pre, crate::theme::p().main_fg, None, false);
                    let val_w = 10;
                    let mw = (x + w - 1 - val_w - px).max(3);
                    g.draw_meter(px, dy, mw, d.free_pct, &grads.free, false);
                    g.put_str_r(x + w - 2, dy, &free_s, crate::theme::p().main_fg, None, false);
                } else {
                    let px = g.put_str(div_x + 1, dy, "F ", crate::theme::p().main_fg, None, false);
                    let mw = (x + w - 7 - px).max(3);
                    g.draw_meter(px, dy, mw, d.free_pct, &grads.free, false);
                    g.put_str_r(x + w - 2, dy, &free_s, crate::theme::p().main_fg, None, false);
                }
                dy += 1;
            }
        }

        if dy < y + h - 1 {
            g.put_box(div_x, dy, BoxGlyph::DivL, crate::theme::p().div_line);
            for c in (div_x + 1)..(x + w - 1) {
                g.put_box(c, dy, BoxGlyph::H, crate::theme::p().div_line);
            }
            g.put_box(x + w - 1, dy, BoxGlyph::DivR, crate::theme::p().mem_box);
        }
    }
}

fn draw_net(
    g: &mut Grid<'_>,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    stats: &SysStats,
    grads: &Gradients,
    ui: &UiState<'_>,
) {
    let b_width = if w > 45 { 27 } else { 19 };
    let b_height = if h > 10 { 9 } else { (h - 2).max(4) };
    let b_x = x + w - b_width - 1;
    let b_y = y + ((h - 2) / 2) - b_height / 2 + 1;
    let d_h = ((h - 2) as f64 / 2.0).round() as i32;
    let u_h = (h - 2 - d_h).max(1);

    g.create_box(x, y, w, h, crate::theme::p().net_box, true, "net", "", 3);

    // Sag ustte arayuz secici ve sekmeler: sync, auto, zero, <-b iface n->
    let iface = trunc_plain(&stats.net_iface, 12);
    let isize = iface.len() as i32;
    let mut rx = x + w - isize - 9;

    g.put_box(rx, y, BoxGlyph::TitleL, crate::theme::p().net_box);
    let mut p = rx + 1;
    g.put_sym(p, y, Sym::Left, crate::theme::p().hi_fg, Some(crate::theme::p().main_bg));
    p += 1;
    p = g.put_str(p, y, "b ", crate::theme::p().hi_fg, Some(crate::theme::p().main_bg), true);
    p = g.put_str(p, y, &iface, crate::theme::p().title, Some(crate::theme::p().main_bg), true);
    p = g.put_str(p, y, " n", crate::theme::p().hi_fg, Some(crate::theme::p().main_bg), true);
    g.put_sym(p, y, Sym::Right, crate::theme::p().hi_fg, Some(crate::theme::p().main_bg));
    g.put_box(p + 1, y, BoxGlyph::TitleR, crate::theme::p().net_box);

    // zero
    rx -= 6;
    if rx > x + 10 {
        g.put_box(rx, y, BoxGlyph::TitleL, crate::theme::p().net_box);
        let q = g.put_str(rx + 1, y, "z", crate::theme::p().hi_fg, Some(crate::theme::p().main_bg), stats.net_zero_active);
        let q = g.put_str(q, y, "ero", crate::theme::p().title, Some(crate::theme::p().main_bg), stats.net_zero_active);
        g.put_box(q, y, BoxGlyph::TitleR, crate::theme::p().net_box);
    }
    // auto
    rx -= 6;
    if rx > x + 10 {
        g.put_box(rx, y, BoxGlyph::TitleL, crate::theme::p().net_box);
        let q = g.put_str(rx + 1, y, "a", crate::theme::p().hi_fg, Some(crate::theme::p().main_bg), ui.net_auto);
        let q = g.put_str(q, y, "uto", crate::theme::p().title, Some(crate::theme::p().main_bg), ui.net_auto);
        g.put_box(q, y, BoxGlyph::TitleR, crate::theme::p().net_box);
    }
    // sync
    rx -= 6;
    if rx > x + 10 {
        g.put_box(rx, y, BoxGlyph::TitleL, crate::theme::p().net_box);
        let q = g.put_str(rx + 1, y, "s", crate::theme::p().title, Some(crate::theme::p().main_bg), ui.net_sync);
        let q = g.put_str(q, y, "y", crate::theme::p().hi_fg, Some(crate::theme::p().main_bg), ui.net_sync);
        let q = g.put_str(q, y, "nc", crate::theme::p().title, Some(crate::theme::p().main_bg), ui.net_sync);
        g.put_box(q, y, BoxGlyph::TitleR, crate::theme::p().net_box);
    }

    // Sol tarafta IP adresi (yer varsa)
    if !stats.net_ipv4.is_empty() && x + 8 + stats.net_ipv4.len() as i32 + 2 < rx {
        g.put_box(x + 8, y, BoxGlyph::TitleL, crate::theme::p().net_box);
        let q = g.put_str(x + 9, y, &stats.net_ipv4, crate::theme::p().title, Some(crate::theme::p().main_bg), true);
        g.put_box(q, y, BoxGlyph::TitleR, crate::theme::p().net_box);
    }

    // Grafikler: ustte download (normal), altta upload (ters)
    let gw = (w - b_width - 2).max(4);
    let mut down_max = if ui.net_auto {
        stats.net_rx_hist.iter().copied().fold(10_240.0_f64, f64::max)
    } else {
        12_500_000.0
    };
    let mut up_max = if ui.net_auto {
        stats.net_tx_hist.iter().copied().fold(10_240.0_f64, f64::max)
    } else {
        12_500_000.0
    };
    if ui.net_sync {
        let m = down_max.max(up_max);
        down_max = m;
        up_max = m;
    }

    let rx_pct: VecDeque<f32> = stats
        .net_rx_hist
        .iter()
        .map(|&v| ((v / down_max) * 100.0) as f32)
        .collect();
    let tx_pct: VecDeque<f32> = stats
        .net_tx_hist
        .iter()
        .map(|&v| ((v / up_max) * 100.0) as f32)
        .collect();

    g.draw_graph_f32(x + 1, y + 1, gw, u_h, &rx_pct, &grads.download, false, true, false);
    g.draw_graph_f32(x + 1, y + 1 + u_h, gw, d_h, &tx_pct, &grads.upload, true, true, false);

    // Grafik olcek etiketleri (graph_text)
    g.put_str(x + 1, y + 1, &humanize(down_max as u64, true, false, false), crate::theme::p().graph_text, None, false);
    g.put_str(x + 1, y + h - 2, &humanize(up_max as u64, true, false, false), crate::theme::p().graph_text, None, false);

    // Sag ic kutu: ustte "download", altta "upload" baslikli
    g.create_box(b_x, b_y, b_width, b_height, crate::theme::p().div_line, true, "download", "upload", 0);

    let wide = b_width >= 24;
    let draw_dir = |g: &mut Grid<'_>, sy: i32, sym: Sym, bps: f64, top: f64, total: u64| {
        let sp = humanize(bps as u64, false, false, true);
        let sp_b = format!("({})", humanize(bps as u64, false, true, true));
        g.put_sym(b_x + 1, sy, sym, crate::theme::p().main_fg, None);
        g.put_str(b_x + 3, sy, &sp, crate::theme::p().main_fg, None, false);
        if wide {
            g.put_str_r(b_x + b_width - 1, sy, &sp_b, crate::theme::p().main_fg, None, false);
        }
        if b_height >= 8 {
            let t_str = format!("({})", humanize(top as u64, false, true, true));
            g.put_sym(b_x + 1, sy + 1, sym, crate::theme::p().main_fg, None);
            g.put_str(b_x + 3, sy + 1, "Top:", crate::theme::p().main_fg, None, false);
            g.put_str_r(b_x + b_width - 1, sy + 1, &t_str, crate::theme::p().main_fg, None, false);
        }
        if b_height >= 6 {
            let ty = sy + if b_height >= 8 { 2 } else { 1 };
            let tot_s = humanize(total, false, false, false);
            g.put_sym(b_x + 1, ty, sym, crate::theme::p().main_fg, None);
            g.put_str(b_x + 3, ty, "Total:", crate::theme::p().main_fg, None, false);
            g.put_str_r(b_x + b_width - 1, ty, &tot_s, crate::theme::p().main_fg, None, false);
        }
    };

    draw_dir(g, b_y + 1, Sym::TriDown, stats.net_rx_bps, stats.net_rx_top, stats.net_rx_total);
    let up_y = b_y + b_height - (b_height / 2);
    draw_dir(g, up_y, Sym::TriUp, stats.net_tx_bps, stats.net_tx_top, stats.net_tx_total);
}

fn draw_proc(
    g: &mut Grid<'_>,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    stats: &SysStats,
    grads: &Gradients,
    ui: &UiState<'_>,
    scroll: &mut usize,
) {
    g.create_box(x, y, w, h, crate::theme::p().proc_box, true, "proc", "", 4);

    // Filter sekmesi
    let fx = x + 9;
    g.put_box(fx, y, BoxGlyph::TitleL, crate::theme::p().proc_box);
    let mut fp = g.put_str(
        fx + 1,
        y,
        "f",
        crate::theme::p().hi_fg,
        Some(crate::theme::p().main_bg),
        ui.filtering || !ui.filter.is_empty(),
    );
    if ui.filtering {
        let shown_f = trunc_plain(ui.filter, (w - 48).max(6) as usize);
        fp = g.put_str(fp, y, &format!(" {}_", shown_f), crate::theme::p().title, Some(crate::theme::p().main_bg), true);
        g.put_sym(fp, y, Sym::Enter, crate::theme::p().hi_fg, Some(crate::theme::p().main_bg));
        fp += 1;
    } else if !ui.filter.is_empty() {
        let shown_f = trunc_plain(ui.filter, (w - 48).max(6) as usize);
        fp = g.put_str(fp, y, &format!(" {}", shown_f), crate::theme::p().title, Some(crate::theme::p().main_bg), true);
        fp = g.put_str(fp, y, " del", crate::theme::p().hi_fg, Some(crate::theme::p().main_bg), true);
    } else {
        fp = g.put_str(fp, y, "ilter", crate::theme::p().title, Some(crate::theme::p().main_bg), false);
    }
    g.put_box(fp, y, BoxGlyph::TitleR, crate::theme::p().proc_box);
    let filter_end = fp + 2;

    // Sag ust sekmeler: [pause] [per-core] [reverse] [<- memory ->]
    let sort_s = ui.sort.label();
    let sort_len = sort_s.len() as i32;
    let mut rx = x + w - sort_len - 7;

    g.put_box(rx, y, BoxGlyph::TitleL, crate::theme::p().proc_box);
    let mut sp = rx + 1;
    g.put_sym(sp, y, Sym::Left, crate::theme::p().hi_fg, Some(crate::theme::p().main_bg));
    sp += 1;
    sp = g.put_str(sp, y, &format!(" {} ", sort_s), crate::theme::p().title, Some(crate::theme::p().main_bg), true);
    g.put_sym(sp, y, Sym::Right, crate::theme::p().hi_fg, Some(crate::theme::p().main_bg));
    g.put_box(sp + 1, y, BoxGlyph::TitleR, crate::theme::p().proc_box);

    // reverse
    rx -= 9;
    if rx > filter_end {
        g.put_box(rx, y, BoxGlyph::TitleL, crate::theme::p().proc_box);
        let q = g.put_str(rx + 1, y, "r", crate::theme::p().hi_fg, Some(crate::theme::p().main_bg), ui.reverse);
        let q = g.put_str(q, y, "everse", crate::theme::p().title, Some(crate::theme::p().main_bg), ui.reverse);
        g.put_box(q, y, BoxGlyph::TitleR, crate::theme::p().proc_box);
    }
    // per-core
    rx -= 10;
    if rx > filter_end {
        g.put_box(rx, y, BoxGlyph::TitleL, crate::theme::p().proc_box);
        let q = g.put_str(rx + 1, y, "per-", crate::theme::p().title, Some(crate::theme::p().main_bg), ui.per_core);
        let q = g.put_str(q, y, "c", crate::theme::p().hi_fg, Some(crate::theme::p().main_bg), ui.per_core);
        let q = g.put_str(q, y, "ore", crate::theme::p().title, Some(crate::theme::p().main_bg), ui.per_core);
        g.put_box(q, y, BoxGlyph::TitleR, crate::theme::p().proc_box);
    }
    // pause
    rx -= 7;
    if rx > filter_end {
        g.put_box(rx, y, BoxGlyph::TitleL, crate::theme::p().proc_box);
        let q = g.put_str(rx + 1, y, "pa", crate::theme::p().title, Some(crate::theme::p().main_bg), ui.paused);
        let q = g.put_str(q, y, "u", crate::theme::p().hi_fg, Some(crate::theme::p().main_bg), ui.paused);
        let q = g.put_str(q, y, "se", crate::theme::p().title, Some(crate::theme::p().main_bg), ui.paused);
        g.put_box(q, y, BoxGlyph::TitleR, crate::theme::p().proc_box);
    }

    // Sutun olculeri (btop_draw.cpp -> Proc::draw)
    let user_size = if w < 75 { 5 } else { 10 };
    let thread_size = if w < 75 { 0 } else { 4 };
    let show_graphs = w >= 52;
    let graph_col = if show_graphs { 6 } else { 0 };
    let prog_size = if w > 70 {
        16
    } else if w > 55 {
        10
    } else {
        (w - user_size - thread_size - 24 - graph_col).max(8)
    };
    let fixed_right = (if thread_size > 0 { thread_size + 1 } else { 0 }) + user_size + 1 + 5 + 1 + graph_col + 5 + 2;
    let cmd_size = (w - 2 - 9 - prog_size - 1 - fixed_right).max(0);

    // Tablo basligi (satir y + 1)
    let hy = y + 1;
    let mut cx = x + 1;
    g.put_str_r(cx + 8, hy, "Pid:", crate::theme::p().title, None, true);
    cx += 9;
    g.put_str(cx, hy, "Program:", crate::theme::p().title, None, true);
    cx += prog_size + 1;
    if cmd_size > 4 {
        g.put_str(cx, hy, "Command:", crate::theme::p().title, None, true);
        cx += cmd_size + 1;
    }
    if thread_size > 0 {
        g.put_str_r(cx + thread_size, hy, "Threads:", crate::theme::p().title, None, true);
        cx += thread_size + 1;
    }
    g.put_str(cx, hy, "User:", crate::theme::p().title, None, true);
    cx += user_size + 1;
    g.put_str_r(cx + 5, hy, "MemB", crate::theme::p().title, None, true);
    cx += 6;
    g.put_str_r(cx + graph_col + 4, hy, "Cpu%", crate::theme::p().title, None, true);

    // Gorunur satir sayisi ve kaydirma
    let banner_rows = if ui.paused || ui.status_msg.is_some() { 1 } else { 0 };
    let select_max = (h - 3 - banner_rows).max(1) as usize;
    let numpids = stats.procs.len();

    if ui.selected > 0 && numpids > 0 {
        let sel0 = (ui.selected - 1).min(numpids - 1);
        if sel0 < *scroll {
            *scroll = sel0;
        } else if sel0 >= *scroll + select_max {
            *scroll = sel0 + 1 - select_max;
        }
    }
    let max_scroll = numpids.saturating_sub(select_max);
    if *scroll > max_scroll {
        *scroll = max_scroll;
    }

    let total_mem_kb = stats.mem_total_kb.max(1) as f64;
    let sel_vis = if ui.selected > 0 && ui.selected - 1 >= *scroll {
        (ui.selected - 1 - *scroll) as i32
    } else {
        0
    };

    // Surec satirlari (btop_draw.cpp -> proc_gradient + proc_color birebir!)
    for (lc, p) in stats.procs.iter().skip(*scroll).take(select_max).enumerate() {
        let ry = y + 2 + lc as i32;
        let abs_1 = *scroll + lc + 1;
        let is_sel = ui.selected == abs_1;

        let row_bg = if is_sel { Some(crate::theme::p().selected_bg) } else { None };
        if is_sel {
            g.fill_cells(x + 1, ry, w - 3, 1, crate::theme::p().selected_bg);
        }

        let calc = (sel_vis - lc as i32).abs();
        let fade_pct = (calc * 100 / (select_max.max(1) as i32)).clamp(0, 100);

        let color_for = |val: i32| -> u32 {
            if is_sel {
                return crate::theme::p().selected_fg;
            }
            let combined = (val.min(100) + 100) - fade_pct;
            if combined < 100 {
                grads.proc_color[combined.max(0) as usize]
            } else {
                grads.process[(combined - 100).clamp(0, 100) as usize]
            }
        };

        let g_col = if is_sel {
            crate::theme::p().selected_fg
        } else {
            grads.proc_fade[fade_pct as usize]
        };
        let c_col = color_for(p.cpu_pct.round() as i32);
        let mem_pct = ((p.mem_kb as f64 * 100.0) / total_mem_kb).round() as i32;
        let m_col = color_for(mem_pct);
        let t_col = color_for((p.threads / 3) as i32);

        let mut col = x + 1;
        let pid_s = format!("{:>8}", p.pid);
        g.put_str(col, ry, &pid_s, g_col, row_bg, is_sel);
        col += 9;

        let prog_s = trunc_plus(&p.name, prog_size as usize);
        g.put_str(col, ry, &prog_s, c_col, row_bg, is_sel);
        col += prog_size + 1;

        if cmd_size > 4 {
            let cmd_s = trunc_plain(&p.cmd, cmd_size as usize);
            g.put_str(col, ry, &cmd_s, g_col, row_bg, is_sel);
            col += cmd_size + 1;
        }
        if thread_size > 0 {
            let ts = if p.threads > 9999 {
                format!("{}K", p.threads / 1000)
            } else {
                p.threads.to_string()
            };
            g.put_str_r(col + thread_size, ry, &ts, t_col, row_bg, is_sel);
            col += thread_size + 1;
        }
        let usr_s = trunc_plus(&p.user, user_size as usize);
        g.put_str(col, ry, &usr_s, g_col, row_bg, is_sel);
        col += user_size + 1;

        let mem_s = humanize(p.mem_kb * 1024, true, false, false);
        g.put_str_r(col + 5, ry, &mem_s, m_col, row_bg, is_sel);
        col += 6;

        if show_graphs {
            let has_act = p.cpu_hist.iter().any(|&v| v > 0.0);
            if has_act {
                // 5 hucrelik surec CPU sparkline'i (tabanda ⣀ noktalari)
                let len = p.cpu_hist.len();
                for gc in 0..5usize {
                    let i0 = len.saturating_sub(10) + gc * 2;
                    let i1 = i0 + 1;
                    let v0 = p.cpu_hist.get(i0).copied().unwrap_or(0.0);
                    let v1 = p.cpu_hist.get(i1).copied().unwrap_or(0.0);
                    let l0 = quantize(v0, 0.0, 100.0, 0.3, 0);
                    let l1 = quantize(v1, 0.0, 100.0, 0.3, 0);
                    g.put_braille(col + gc as i32, ry, l0, l1, false, c_col, !is_sel);
                }
            } else if !is_sel {
                for gc in 0..5 {
                    g.put_braille(col + gc, ry, 0, 0, false, c_col, true);
                }
            }
            col += 6;
        }

        let cpu_s = if p.cpu_pct < 10.0 {
            format!("{:>4.1}", p.cpu_pct)
        } else {
            format!("{:>4.0}", p.cpu_pct)
        };
        g.put_str(col, ry, &cpu_s, c_col, row_bg, is_sel);
    }

    // Duraklatma / sinyal bildirimi bandi (btop_draw.cpp birebir)
    if let Some(msg) = ui.status_msg {
        let by = y + h - 2;
        g.fill_cells(x + 1, by, w - 3, 1, crate::theme::p().proc_pause_bg);
        let mx = x + 1 + ((w - 3 - msg.len() as i32) / 2).max(0);
        g.put_str(mx, by, msg, crate::theme::p().proc_banner_fg, Some(crate::theme::p().proc_pause_bg), true);
    } else if ui.paused {
        let by = y + h - 2;
        let msg = "Process list paused";
        g.fill_cells(x + 1, by, w - 3, 1, crate::theme::p().proc_pause_bg);
        let mx = x + 1 + ((w - 3 - msg.len() as i32) / 2).max(0);
        g.put_str(mx, by, msg, crate::theme::p().proc_banner_fg, Some(crate::theme::p().proc_pause_bg), true);
    }

    // Kaydirma cubugu (sag kenar: ↑ █ ↓)
    if numpids > select_max {
        let sx = x + w - 2;
        g.put_sym(sx, y + 1, Sym::Up, crate::theme::p().main_fg, None);
        g.put_sym(sx, y + h - 2, Sym::Down, crate::theme::p().main_fg, None);
        let track_h = (h - 4).max(1);
        let pos = ((*scroll as f64 / max_scroll.max(1) as f64) * (track_h - 1) as f64).round() as i32;
        g.put_sym(sx, y + 2 + pos.clamp(0, track_h - 1), Sym::ScrollThumb, crate::theme::p().main_fg, None);
    }

    // Alt cerceve sekmeleri: ↑ select ↓ | terminate | kill | 3/143
    let by = y + h - 1;
    let hi = if ui.selected == 0 { crate::theme::p().inactive_fg } else { crate::theme::p().hi_fg };
    let tc = if ui.selected == 0 { crate::theme::p().inactive_fg } else { crate::theme::p().title };

    let loc_s = format!("{}/{}", ui.selected.min(numpids), numpids);
    let loc_x = x + w - loc_s.len() as i32 - 3;
    g.put_box(loc_x, by, BoxGlyph::TitleLD, crate::theme::p().proc_box);
    let le = g.put_str(loc_x + 1, by, &loc_s, crate::theme::p().title, Some(crate::theme::p().main_bg), true);
    g.put_box(le, by, BoxGlyph::TitleRD, crate::theme::p().proc_box);

    let mut bx = x + 1;
    g.put_box(bx, by, BoxGlyph::TitleLD, crate::theme::p().proc_box);
    bx += 1;
    g.put_sym(bx, by, Sym::Up, if ui.selected > 0 { crate::theme::p().hi_fg } else { crate::theme::p().inactive_fg }, Some(crate::theme::p().main_bg));
    bx += 1;
    bx = g.put_str(bx, by, " select ", crate::theme::p().title, Some(crate::theme::p().main_bg), true);
    g.put_sym(bx, by, Sym::Down, crate::theme::p().hi_fg, Some(crate::theme::p().main_bg));
    bx += 1;
    g.put_box(bx, by, BoxGlyph::TitleRD, crate::theme::p().proc_box);
    bx += 1;

    if bx + 11 < loc_x {
        g.put_box(bx, by, BoxGlyph::TitleLD, crate::theme::p().proc_box);
        bx += 1;
        bx = g.put_str(bx, by, "t", hi, Some(crate::theme::p().main_bg), true);
        bx = g.put_str(bx, by, "erminate", tc, Some(crate::theme::p().main_bg), true);
        g.put_box(bx, by, BoxGlyph::TitleRD, crate::theme::p().proc_box);
        bx += 1;
    }
    if bx + 6 < loc_x {
        g.put_box(bx, by, BoxGlyph::TitleLD, crate::theme::p().proc_box);
        bx += 1;
        bx = g.put_str(bx, by, "k", hi, Some(crate::theme::p().main_bg), true);
        bx = g.put_str(bx, by, "ill", tc, Some(crate::theme::p().main_bg), true);
        g.put_box(bx, by, BoxGlyph::TitleRD, crate::theme::p().proc_box);
    }
}
