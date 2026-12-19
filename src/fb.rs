use crate::draw;
use crate::sys::{send_signal, SortMode, SysStats};
use crate::theme::Gradients;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::mem::MaybeUninit;
use std::os::unix::io::AsRawFd;
use std::ptr;
use std::time::{Duration, Instant};

#[repr(C)]
#[derive(Clone, Copy)]
struct FbBitfield {
    offset: u32,
    length: u32,
    msb_right: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct FbVarScreenInfo {
    xres: u32,
    yres: u32,
    xres_virtual: u32,
    yres_virtual: u32,
    xoffset: u32,
    yoffset: u32,
    bits_per_pixel: u32,
    grayscale: u32,
    red: FbBitfield,
    green: FbBitfield,
    blue: FbBitfield,
    transp: FbBitfield,
    nonstd: u32,
    activate: u32,
    height: u32,
    width: u32,
    accel_flags: u32,
    pixclock: u32,
    left_margin: u32,
    right_margin: u32,
    upper_margin: u32,
    lower_margin: u32,
    hsync_len: u32,
    vsync_len: u32,
    sync: u32,
    vmode: u32,
    rotate: u32,
    colorspace: u32,
    reserved: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct FbFixScreenInfo {
    id: [u8; 16],
    smem_start: libc::c_ulong,
    smem_len: u32,
    fb_type: u32,
    type_aux: u32,
    visual: u32,
    xpanstep: u16,
    ypanstep: u16,
    ywrapstep: u16,
    line_length: u32,
    mmio_start: libc::c_ulong,
    mmio_len: u32,
    accel: u32,
    capabilities: u16,
    reserved: [u16; 2],
}

struct Framebuffer {
    _file: fs::File,
    ptr: *mut u8,
    map_len: usize,
    w: usize,
    h: usize,
    xoff: usize,
    yoff: usize,
    line_len: usize,
    bpp: u32,
    red: FbBitfield,
    green: FbBitfield,
    blue: FbBitfield,
}

impl Framebuffer {
    fn open() -> Result<Self, String> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/fb0")
            .map_err(|e| {
                format!(
                    "/dev/fb0 acilamadi ({}). Kullaniciyi video grubuna ekle: sudo usermod -aG video $USER (ardindan yeniden oturum ac) veya sudo rtop dene.",
                    e
                )
            })?;

        let fd = file.as_raw_fd();
        let mut vinfo = MaybeUninit::<FbVarScreenInfo>::zeroed();
        let mut finfo = MaybeUninit::<FbFixScreenInfo>::zeroed();

        if unsafe { libc::ioctl(fd, 0x4600 as _, vinfo.as_mut_ptr()) } < 0 {
            return Err("FBIOGET_VSCREENINFO ioctl basarisiz".into());
        }
        if unsafe { libc::ioctl(fd, 0x4602 as _, finfo.as_mut_ptr()) } < 0 {
            return Err("FBIOGET_FSCREENINFO ioctl basarisiz".into());
        }

        let vinfo = unsafe { vinfo.assume_init() };
        let finfo = unsafe { finfo.assume_init() };

        if vinfo.bits_per_pixel != 32 && vinfo.bits_per_pixel != 16 {
            return Err(format!(
                "Desteklenmeyen renk derinligi: {} bpp",
                vinfo.bits_per_pixel
            ));
        }

        let map_len = finfo.smem_len as usize;
        if map_len == 0 || vinfo.xres == 0 || vinfo.yres == 0 {
            return Err("Gecersiz framebuffer boyutu".into());
        }

        let ptr = unsafe {
            libc::mmap(
                ptr::null_mut(),
                map_len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd,
                0,
            )
        };
        if ptr == libc::MAP_FAILED {
            return Err("Framebuffer mmap basarisiz".into());
        }

        Ok(Self {
            _file: file,
            ptr: ptr as *mut u8,
            map_len,
            w: vinfo.xres as usize,
            h: vinfo.yres as usize,
            xoff: vinfo.xoffset as usize,
            yoff: vinfo.yoffset as usize,
            line_len: finfo.line_length as usize,
            bpp: vinfo.bits_per_pixel,
            red: vinfo.red,
            green: vinfo.green,
            blue: vinfo.blue,
        })
    }

    fn blit(&mut self, src: &[u32]) {
        let bytes_per_px = (self.bpp / 8) as usize;
        let fast_xrgb = self.bpp == 32
            && self.red.offset == 16
            && self.green.offset == 8
            && self.blue.offset == 0;

        for y in 0..self.h {
            let row_off = (y + self.yoff) * self.line_len + self.xoff * bytes_per_px;
            let row_bytes = self.w * bytes_per_px;
            if row_off + row_bytes > self.map_len {
                break;
            }
            let src_row = &src[y * self.w..(y + 1) * self.w];
            let dst_row = unsafe { self.ptr.add(row_off) };

            if fast_xrgb {
                unsafe {
                    ptr::copy_nonoverlapping(src_row.as_ptr() as *const u8, dst_row, row_bytes);
                }
            } else if self.bpp == 32 {
                for (x, &px) in src_row.iter().enumerate() {
                    let r = (px >> 16) & 0xFF;
                    let g = (px >> 8) & 0xFF;
                    let b = px & 0xFF;
                    let val = (r << self.red.offset)
                        | (g << self.green.offset)
                        | (b << self.blue.offset);
                    unsafe {
                        ptr::write_unaligned(dst_row.add(x * 4) as *mut u32, val);
                    }
                }
            } else {
                let r_shift = 8u32.saturating_sub(self.red.length);
                let g_shift = 8u32.saturating_sub(self.green.length);
                let b_shift = 8u32.saturating_sub(self.blue.length);
                for (x, &px) in src_row.iter().enumerate() {
                    let r = ((px >> 16) & 0xFF) >> r_shift;
                    let g = ((px >> 8) & 0xFF) >> g_shift;
                    let b = (px & 0xFF) >> b_shift;
                    let val = ((r << self.red.offset)
                        | (g << self.green.offset)
                        | (b << self.blue.offset)) as u16;
                    unsafe {
                        ptr::write_unaligned(dst_row.add(x * 2) as *mut u16, val);
                    }
                }
            }
        }
    }
}

impl Drop for Framebuffer {
    fn drop(&mut self) {
        unsafe {
            libc::munmap(self.ptr as *mut libc::c_void, self.map_len);
        }
    }
}

struct RawTermGuard {
    orig: Option<libc::termios>,
}

impl RawTermGuard {
    fn enter() -> Self {
        let mut orig = MaybeUninit::<libc::termios>::zeroed();
        let saved = if unsafe { libc::tcgetattr(libc::STDIN_FILENO, orig.as_mut_ptr()) } == 0 {
            let orig = unsafe { orig.assume_init() };
            let mut raw = orig;
            raw.c_lflag &= !(libc::ICANON | libc::ECHO | libc::ISIG);
            raw.c_cc[libc::VMIN] = 0;
            raw.c_cc[libc::VTIME] = 0;
            unsafe {
                libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &raw);
            }
            Some(orig)
        } else {
            None
        };
        let _ = write!(io::stdout(), "\x1b[?25l\x1b[2J\x1b[H");
        let _ = io::stdout().flush();
        Self { orig: saved }
    }
}

impl Drop for RawTermGuard {
    fn drop(&mut self) {
        if let Some(orig) = self.orig {
            unsafe {
                libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &orig);
            }
        }
        let _ = write!(io::stdout(), "\x1b[?25h\x1b[2J\x1b[H");
        let _ = io::stdout().flush();
    }
}

enum KeyEv {
    Char(char),
    Esc,
    Enter,
    Backspace,
    Delete,
    Up,
    Down,
    Left,
    Right,
    PgUp,
    PgDn,
    Home,
    End,
    CtrlC,
}

fn read_keys() -> Vec<KeyEv> {
    let mut raw = [0u8; 32];
    let n = unsafe {
        libc::read(
            libc::STDIN_FILENO,
            raw.as_mut_ptr() as *mut libc::c_void,
            raw.len(),
        )
    };
    if n <= 0 {
        return Vec::new();
    }
    let slice = &raw[..n as usize];
    let mut out = Vec::new();
    let mut i = 0;
    while i < slice.len() {
        match slice[i] {
            0x03 => {
                out.push(KeyEv::CtrlC);
                i += 1;
            }
            b'\r' | b'\n' => {
                out.push(KeyEv::Enter);
                i += 1;
            }
            0x7f | 0x08 => {
                out.push(KeyEv::Backspace);
                i += 1;
            }
            0x1b => {
                if i + 2 < slice.len() && slice[i + 1] == b'[' {
                    match slice[i + 2] {
                        b'A' => { out.push(KeyEv::Up); i += 3; }
                        b'B' => { out.push(KeyEv::Down); i += 3; }
                        b'C' => { out.push(KeyEv::Right); i += 3; }
                        b'D' => { out.push(KeyEv::Left); i += 3; }
                        b'H' => { out.push(KeyEv::Home); i += 3; }
                        b'F' => { out.push(KeyEv::End); i += 3; }
                        b'1' | b'3' | b'4' | b'5' | b'6'
                            if i + 3 < slice.len() && slice[i + 3] == b'~' =>
                        {
                            match slice[i + 2] {
                                b'1' => out.push(KeyEv::Home),
                                b'3' => out.push(KeyEv::Delete),
                                b'4' => out.push(KeyEv::End),
                                b'5' => out.push(KeyEv::PgUp),
                                b'6' => out.push(KeyEv::PgDn),
                                _ => {}
                            }
                            i += 4;
                        }
                        _ => {
                            out.push(KeyEv::Esc);
                            i += 1;
                        }
                    }
                } else {
                    out.push(KeyEv::Esc);
                    i += 1;
                }
            }
            b if b >= 0x20 && b < 0x7f => {
                out.push(KeyEv::Char(b as char));
                i += 1;
            }
            _ => i += 1,
        }
    }
    out
}

pub fn run(force_fb: bool) -> Result<(), String> {
    if !force_fb {
        if let Ok(tty) = fs::read_link("/proc/self/fd/0") {
            let t = tty.to_string_lossy();
            if t.starts_with("/dev/pts/") {
                return Err(format!(
                    "Bu konsol '{}' (muhtemelen kmscon) uzerinde calisiyor. kmscon ekran kontrolunu tuttugu icin /dev/fb0 ekranda gorunmez. Klasik bir TTY'ye (ornegin tty5) gec veya zorlamak icin 'rtop --fb' kullan.",
                    t
                ));
            }
        }
    }

    let mut fb = Framebuffer::open()?;
    let _term = RawTermGuard::enter();

    let mut backbuf = vec![0u32; fb.w * fb.h];
    let mut stats = SysStats::new();
    let grads = Gradients::default_btop();

    let mut show_cpu = true;
    let mut show_mem = true;
    let mut show_net = true;
    let mut show_proc = true;
    let mut show_disks = true;
    let mut net_auto = true;
    let mut net_sync = true;

    let mut sort = SortMode::Mem;
    let mut reverse = false;
    let mut per_core = false;
    let mut paused = false;
    let mut filtering = false;
    let mut filter = String::new();
    let mut old_filter = String::new();

    let mut selected: usize = 0;
    let mut scroll: usize = 0;
    let mut interval_ms: u64 = 1500;
    let mut status_msg: Option<(String, Instant)> = None;

    let now = Instant::now();
    let mut next_tick = now + Duration::from_millis(200);
    let mut next_clock = now + Duration::from_secs(1);
    let mut dirty = true;

    loop {
        let now = Instant::now();
        if matches!(&status_msg, Some((_, exp)) if *exp <= now) {
            status_msg = None;
            dirty = true;
        }

        if now >= next_tick {
            if !paused {
                stats.refresh(sort, reverse, per_core, &filter);
                if selected > stats.procs.len() {
                    selected = stats.procs.len();
                }
            }
            next_tick = now + Duration::from_millis(interval_ms);
            dirty = true;
        }

        if now >= next_clock {
            stats.update_clock_only();
            next_clock = now + Duration::from_secs(1);
            dirty = true;
        }

        if dirty {
            let active_msg = status_msg.as_ref().map(|(m, _)| m.as_str());
            let ui = draw::UiState {
                show_cpu,
                show_mem,
                show_net,
                show_proc,
                show_disks,
                net_auto,
                net_sync,
                sort,
                reverse,
                per_core,
                paused,
                filtering,
                filter: &filter,
                selected: selected.min(stats.procs.len()),
                interval_ms,
                status_msg: active_msg,
            };
            draw::render(&mut backbuf, fb.w, fb.h, &stats, &grads, &ui, &mut scroll);
            fb.blit(&backbuf);
            dirty = false;
        }

        let wake = next_tick.min(next_clock);
        let wait_ms = wake
            .saturating_duration_since(Instant::now())
            .as_millis()
            .min(250) as i32;

        let mut pfd = libc::pollfd {
            fd: libc::STDIN_FILENO,
            events: libc::POLLIN,
            revents: 0,
        };
        let ready = unsafe { libc::poll(&mut pfd, 1, wait_ms) };
        if ready <= 0 {
            continue;
        }

        for ev in read_keys() {
            if matches!(ev, KeyEv::CtrlC) {
                return Ok(());
            }

            if filtering {
                match ev {
                    KeyEv::Esc => {
                        filter = old_filter.clone();
                        filtering = false;
                        stats.refresh(sort, reverse, per_core, &filter);
                    }
                    KeyEv::Enter => filtering = false,
                    KeyEv::Backspace => {
                        filter.pop();
                        selected = 0;
                        scroll = 0;
                        stats.refresh(sort, reverse, per_core, &filter);
                    }
                    KeyEv::Char(ch) => {
                        filter.push(ch);
                        selected = 0;
                        scroll = 0;
                        stats.refresh(sort, reverse, per_core, &filter);
                    }
                    _ => {}
                }
                dirty = true;
                continue;
            }

            let max_p = stats.procs.len();
            let toggle = |flag: &mut bool, others: u8| {
                if !*flag || others > 0 {
                    *flag = !*flag;
                }
            };

            match ev {
                KeyEv::Char('q') | KeyEv::Char('Q') => return Ok(()),
                KeyEv::Esc => {
                    if selected > 0 {
                        selected = 0;
                    } else {
                        return Ok(());
                    }
                }
                KeyEv::Char('1') => {
                    let o = (show_mem as u8) + (show_net as u8) + (show_proc as u8);
                    toggle(&mut show_cpu, o);
                }
                KeyEv::Char('2') => {
                    let o = (show_cpu as u8) + (show_net as u8) + (show_proc as u8);
                    toggle(&mut show_mem, o);
                }
                KeyEv::Char('3') => {
                    let o = (show_cpu as u8) + (show_mem as u8) + (show_proc as u8);
                    toggle(&mut show_net, o);
                }
                KeyEv::Char('4') => {
                    let o = (show_cpu as u8) + (show_mem as u8) + (show_net as u8);
                    toggle(&mut show_proc, o);
                }
                KeyEv::Char('d') => show_disks = !show_disks,
                KeyEv::Char('b') => stats.cycle_iface(-1),
                KeyEv::Char('n') => stats.cycle_iface(1),
                KeyEv::Char('a') => net_auto = !net_auto,
                KeyEv::Char('y') => net_sync = !net_sync,
                KeyEv::Char('z') => stats.toggle_net_zero(),
                KeyEv::Char('f') | KeyEv::Char('/') => {
                    old_filter = filter.clone();
                    filtering = true;
                }
                KeyEv::Delete => {
                    if !filter.is_empty() {
                        filter.clear();
                        selected = 0;
                        scroll = 0;
                        stats.refresh(sort, reverse, per_core, &filter);
                    }
                }
                KeyEv::Down | KeyEv::Char('j') => {
                    if max_p > 0 {
                        selected = (selected + 1).min(max_p);
                    }
                }
                KeyEv::Up => selected = selected.saturating_sub(1),
                KeyEv::PgDn => {
                    if max_p > 0 {
                        selected = (selected + 12).min(max_p);
                    }
                }
                KeyEv::PgUp => selected = selected.saturating_sub(12),
                KeyEv::Home => {
                    scroll = 0;
                    if selected > 0 {
                        selected = 1;
                    }
                }
                KeyEv::End => {
                    if max_p > 0 {
                        selected = max_p;
                    }
                }
                KeyEv::Right => {
                    sort = sort.next();
                    stats.resort(sort, reverse);
                }
                KeyEv::Left => {
                    sort = sort.prev();
                    stats.resort(sort, reverse);
                }
                KeyEv::Char('r') => {
                    reverse = !reverse;
                    stats.resort(sort, reverse);
                }
                KeyEv::Char('c') => {
                    per_core = !per_core;
                    stats.refresh(sort, reverse, per_core, &filter);
                }
                KeyEv::Char('u') | KeyEv::Char(' ') => paused = !paused,
                KeyEv::Char('t') => {
                    if selected > 0 {
                        if let Some(p) = stats.procs.get(selected - 1) {
                            let pid = p.pid;
                            let name = p.name.clone();
                            send_signal(pid, libc::SIGTERM);
                            status_msg = Some((
                                format!("SIGTERM -> {} ({})", pid, name),
                                Instant::now() + Duration::from_secs(2),
                            ));
                        }
                    }
                }
                KeyEv::Char('k') | KeyEv::Char('K') => {
                    if selected > 0 {
                        if let Some(p) = stats.procs.get(selected - 1) {
                            let pid = p.pid;
                            let name = p.name.clone();
                            send_signal(pid, libc::SIGKILL);
                            status_msg = Some((
                                format!("SIGKILL -> {} ({})", pid, name),
                                Instant::now() + Duration::from_secs(2),
                            ));
                        }
                    }
                }
                KeyEv::Char('+') | KeyEv::Char('=') => {
                    interval_ms = (interval_ms + 100).min(10_000);
                }
                KeyEv::Char('-') => {
                    interval_ms = interval_ms.saturating_sub(100).max(200);
                }
                _ => continue,
            }
            dirty = true;
        }
    }
}
