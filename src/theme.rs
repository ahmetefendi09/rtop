#![allow(dead_code)]

// btop_theme.cpp -> Default_theme birebir renkleri
pub const MAIN_BG: u32 = 0x000000;
pub const MAIN_FG: u32 = 0xCCCCCC;
pub const TITLE: u32 = 0xEEEEEE;
pub const HI_FG: u32 = 0xB54040;
pub const SELECTED_BG: u32 = 0x6A2F2F;
pub const SELECTED_FG: u32 = 0xEEEEEE;
pub const INACTIVE_FG: u32 = 0x404040;
pub const GRAPH_TEXT: u32 = 0x606060;
pub const METER_BG: u32 = 0x404040;
pub const PROC_MISC: u32 = 0x0DE756;

pub const CPU_BOX: u32 = 0x556D59;
pub const MEM_BOX: u32 = 0x6C6C4B;
pub const NET_BOX: u32 = 0x5C588D;
pub const PROC_BOX: u32 = 0x805252;
pub const DIV_LINE: u32 = 0x303030;

pub const PROC_PAUSE_BG: u32 = 0xB54040;
pub const PROC_BANNER_FG: u32 = 0xEEEEEE;

pub struct Gradients {
    pub cpu: [u32; 101],
    pub temp: [u32; 101],
    pub free: [u32; 101],
    pub cached: [u32; 101],
    pub available: [u32; 101],
    pub used: [u32; 101],
    pub download: [u32; 101],
    pub upload: [u32; 101],
    pub process: [u32; 101],
    pub proc_fade: [u32; 101],
    pub proc_color: [u32; 101],
}

impl Gradients {
    pub fn default_btop() -> Self {
        Self {
            temp: make_grad(0x4897D4, Some(0x5474E8), 0xFF40B6),
            cpu: make_grad(0x77CA9B, Some(0xCBC06C), 0xDC4C4C),
            free: make_grad(0x384F21, Some(0xB5E685), 0xDCFF85),
            cached: make_grad(0x163350, Some(0x74E6FC), 0x26C5FF),
            available: make_grad(0x4E3F0E, Some(0xFFD77A), 0xFFB814),
            used: make_grad(0x592B26, Some(0xD9626D), 0xFF4769),
            download: make_grad(0x291F75, Some(0x4F43A3), 0xB0A9DE),
            upload: make_grad(0x620665, Some(0x7D4180), 0xDCAFDE),
            process: make_grad(0x80D0A3, Some(0xDCD179), 0xD45454),
            proc_fade: make_grad(MAIN_FG, None, INACTIVE_FG),
            proc_color: make_grad(INACTIVE_FG, None, 0x80D0A3),
        }
    }
}

fn unpack(c: u32) -> [i32; 3] {
    [
        ((c >> 16) & 0xFF) as i32,
        ((c >> 8) & 0xFF) as i32,
        (c & 0xFF) as i32,
    ]
}

fn pack(r: i32, g: i32, b: i32) -> u32 {
    let r = r.clamp(0, 255) as u32;
    let g = g.clamp(0, 255) as u32;
    let b = b.clamp(0, 255) as u32;
    (r << 16) | (g << 8) | b
}

// btop_theme.cpp -> generateGradients() birebir 2 gecisli interpolasyon
fn make_grad(start_hex: u32, mid_hex: Option<u32>, end_hex: u32) -> [u32; 101] {
    let s = unpack(start_hex);
    let e = unpack(end_hex);
    let mut out = [0u32; 101];

    match mid_hex {
        Some(m_hex) => {
            let m = unpack(m_hex);
            for i in 0..=100 {
                let (a, b, step) = if i <= 50 {
                    (s, m, i as i32)
                } else {
                    (m, e, (i - 50) as i32)
                };
                out[i] = pack(
                    a[0] + step * (b[0] - a[0]) / 50,
                    a[1] + step * (b[1] - a[1]) / 50,
                    a[2] + step * (b[2] - a[2]) / 50,
                );
            }
        }
        None => {
            for i in 0..=100 {
                let step = i as i32;
                out[i] = pack(
                    s[0] + step * (e[0] - s[0]) / 100,
                    s[1] + step * (e[1] - s[1]) / 100,
                    s[2] + step * (e[2] - s[2]) / 100,
                );
            }
        }
    }
    out
}
