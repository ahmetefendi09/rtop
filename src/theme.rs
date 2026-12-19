#![allow(dead_code)]

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::OnceLock;

#[derive(Clone, Copy)]
pub struct Palette {
    pub main_bg: u32,
    pub main_fg: u32,
    pub title: u32,
    pub hi_fg: u32,
    pub selected_bg: u32,
    pub selected_fg: u32,
    pub inactive_fg: u32,
    pub graph_text: u32,
    pub meter_bg: u32,
    pub proc_misc: u32,
    pub cpu_box: u32,
    pub mem_box: u32,
    pub net_box: u32,
    pub proc_box: u32,
    pub div_line: u32,
    pub proc_pause_bg: u32,
    pub proc_banner_fg: u32,
    pub rounded_corners: bool,
}

#[derive(Clone)]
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

static LOADED: OnceLock<(Palette, Gradients)> = OnceLock::new();

pub fn p() -> &'static Palette {
    &load_all().0
}

impl Gradients {
    pub fn default_btop() -> Self {
        load_all().1.clone()
    }
}

fn parse_hex(raw: &str) -> Option<u32> {
    let s = raw.trim().trim_matches('"').trim_matches('\'').trim();
    let h = s.strip_prefix('#').unwrap_or(s);
    if h.len() == 6 {
        u32::from_str_radix(h, 16).ok()
    } else if h.len() == 3 {
        let mut out = String::with_capacity(6);
        for ch in h.chars() {
            out.push(ch);
            out.push(ch);
        }
        u32::from_str_radix(&out, 16).ok()
    } else {
        None
    }
}

fn read_btop_config() -> (Option<String>, bool) {
    let mut theme_name: Option<String> = None;
    let mut rounded = true;

    let home = match std::env::var("HOME") {
        Ok(h) => PathBuf::from(h),
        Err(_) => return (None, rounded),
    };

    let conf_path = home.join(".config/btop/btop.conf");
    let Ok(content) = fs::read_to_string(conf_path) else {
        return (None, rounded);
    };

    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let key = k.trim();
            let val = v.trim().trim_matches('"').trim_matches('\'').trim();
            if key == "color_theme" && !val.is_empty() && val != "Default" && val != "TTY" {
                theme_name = Some(val.to_string());
            } else if key == "rounded_corners" {
                rounded = val.eq_ignore_ascii_case("true");
            }
        }
    }

    (theme_name, rounded)
}

fn find_theme_file(name: &str) -> Option<PathBuf> {
    let direct = PathBuf::from(name);
    if direct.is_file() {
        return Some(direct);
    }

    let mut candidates = Vec::new();
    if let Ok(home) = std::env::var("HOME") {
        let h = PathBuf::from(home);
        candidates.push(h.join(format!(".config/btop/themes/{}.theme", name)));
        candidates.push(h.join(format!(".config/btop/themes/{}", name)));
    }
    candidates.push(PathBuf::from(format!("/usr/share/btop/themes/{}.theme", name)));
    candidates.push(PathBuf::from(format!("/usr/local/share/btop/themes/{}.theme", name)));

    candidates.into_iter().find(|p| p.is_file())
}

fn parse_theme_file(path: &PathBuf) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Ok(content) = fs::read_to_string(path) else {
        return map;
    };
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("theme[") {
            if let Some((key, after)) = rest.split_once(']') {
                if let Some((_, val)) = after.split_once('=') {
                    let clean = val.trim().trim_matches('"').trim_matches('\'').trim();
                    map.insert(key.trim().to_string(), clean.to_string());
                }
            }
        }
    }
    map
}

fn load_all() -> &'static (Palette, Gradients) {
    LOADED.get_or_init(|| {
        let (theme_name, rounded_corners) = read_btop_config();
        let map = theme_name
            .as_deref()
            .and_then(find_theme_file)
            .map(|p| parse_theme_file(&p))
            .unwrap_or_default();

        let col = |k: &str, def: u32| -> u32 {
            map.get(k).and_then(|v| parse_hex(v)).unwrap_or(def)
        };
        let opt_col = |k: &str, def: Option<u32>| -> Option<u32> {
            match map.get(k) {
                Some(v) if v.is_empty() => None,
                Some(v) => parse_hex(v).or(def),
                None => def,
            }
        };

        let main_bg = col("main_bg", 0x000000);
        let main_fg = col("main_fg", 0xCCCCCC);
        let title = col("title", 0xEEEEEE);
        let hi_fg = col("hi_fg", 0xB54040);
        let selected_bg = col("selected_bg", 0x6A2F2F);
        let selected_fg = col("selected_fg", 0xEEEEEE);
        let inactive_fg = col("inactive_fg", 0x404040);
        let graph_text = col("graph_text", 0x606060);
        let meter_bg = col("meter_bg", 0x404040);
        let proc_misc = col("proc_misc", 0x0DE756);
        let cpu_box = col("cpu_box", 0x556D59);
        let mem_box = col("mem_box", 0x6C6C4B);
        let net_box = col("net_box", 0x5C588D);
        let proc_box = col("proc_box", 0x805252);
        let div_line = col("div_line", 0x303030);

        let pal = Palette {
            main_bg,
            main_fg,
            title,
            hi_fg,
            selected_bg,
            selected_fg,
            inactive_fg,
            graph_text,
            meter_bg,
            proc_misc,
            cpu_box,
            mem_box,
            net_box,
            proc_box,
            div_line,
            proc_pause_bg: hi_fg,
            proc_banner_fg: selected_fg,
            rounded_corners,
        };

        let cpu_s = col("cpu_start", 0x77CA9B);
        let cpu_m = opt_col("cpu_mid", Some(0xCBC06C));
        let cpu_e = col("cpu_end", 0xDC4C4C);

        let proc_s = col("process_start", 0x80D0A3);
        let proc_m = opt_col("process_mid", Some(0xDCD179));
        let proc_e = col("process_end", 0xD45454);

        let grads = Gradients {
            temp: make_grad(
                col("temp_start", 0x4897D4),
                opt_col("temp_mid", Some(0x5474E8)),
                col("temp_end", 0xFF40B6),
            ),
            cpu: make_grad(cpu_s, cpu_m, cpu_e),
            free: make_grad(
                col("free_start", 0x384F21),
                opt_col("free_mid", Some(0xB5E685)),
                col("free_end", 0xDCFF85),
            ),
            cached: make_grad(
                col("cached_start", 0x163350),
                opt_col("cached_mid", Some(0x74E6FC)),
                col("cached_end", 0x26C5FF),
            ),
            available: make_grad(
                col("available_start", 0x4E3F0E),
                opt_col("available_mid", Some(0xFFD77A)),
                col("available_end", 0xFFB814),
            ),
            used: make_grad(
                col("used_start", 0x592B26),
                opt_col("used_mid", Some(0xD9626D)),
                col("used_end", 0xFF4769),
            ),
            download: make_grad(
                col("download_start", 0x291F75),
                opt_col("download_mid", Some(0x4F43A3)),
                col("download_end", 0xB0A9DE),
            ),
            upload: make_grad(
                col("upload_start", 0x620665),
                opt_col("upload_mid", Some(0x7D4180)),
                col("upload_end", 0xDCAFDE),
            ),
            process: make_grad(proc_s, proc_m, proc_e),
            proc_fade: make_grad(main_fg, None, inactive_fg),
            proc_color: make_grad(inactive_fg, None, proc_s),
        };

        (pal, grads)
    })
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
