use crate::draw;
use crate::sys::{send_signal, SortMode, SysStats};
use crate::theme::Gradients;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::mem::{size_of, MaybeUninit};
use std::os::unix::io::AsRawFd;
use std::ptr;
use std::time::{Duration, Instant};

// ==================== LINUX DRM/KMS DUMB BUFFER ====================

const fn drm_iowr<T>(nr: u32) -> libc::c_ulong {
    (0xC000_0000u64 | ((size_of::<T>() as u64) << 16) | (0x64u64 << 8) | (nr as u64))
        as libc::c_ulong
}

fn drm_ioctl<T>(fd: i32, req: libc::c_ulong, arg: &mut T) -> io::Result<()> {
    loop {
        let ret = unsafe { libc::ioctl(fd, req as _, arg as *mut T) };
        if ret == 0 {
            return Ok(());
        }
        let err = io::Error::last_os_error();
        if err.kind() == io::ErrorKind::Interrupted || err.raw_os_error() == Some(libc::EAGAIN) {
            continue;
        }
        return Err(err);
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct DrmModeCardRes {
    fb_id_ptr: u64,
    crtc_id_ptr: u64,
    connector_id_ptr: u64,
    encoder_id_ptr: u64,
    count_fbs: u32,
    count_crtcs: u32,
    count_connectors: u32,
    count_encoders: u32,
    min_width: u32,
    max_width: u32,
    min_height: u32,
    max_height: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct DrmModeModeInfo {
    clock: u32,
    hdisplay: u16,
    hsync_start: u16,
    hsync_end: u16,
    htotal: u16,
    hskew: u16,
    vdisplay: u16,
    vsync_start: u16,
    vsync_end: u16,
    vtotal: u16,
    vscan: u16,
    vrefresh: u32,
    flags: u32,
    type_: u32,
    name: [u8; 32],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct DrmModeGetConnector {
    encoders_ptr: u64,
    modes_ptr: u64,
    props_ptr: u64,
    prop_values_ptr: u64,
    count_modes: u32,
    count_props: u32,
    count_encoders: u32,
    encoder_id: u32,
    connector_id: u32,
    connector_type: u32,
    connector_type_id: u32,
    connection: u32,
    mm_width: u32,
    mm_height: u32,
    subpixel: u32,
    pad: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct DrmModeGetEncoder {
    encoder_id: u32,
    encoder_type: u32,
    crtc_id: u32,
    possible_crtcs: u32,
    possible_clones: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct DrmModeCrtc {
    set_connectors_ptr: u64,
    count_connectors: u32,
    crtc_id: u32,
    fb_id: u32,
    x: u32,
    y: u32,
    gamma_size: u32,
    mode_valid: u32,
    mode: DrmModeModeInfo,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct DrmModeFbCmd {
    fb_id: u32,
    width: u32,
    height: u32,
    pitch: u32,
    bpp: u32,
    depth: u32,
    handle: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct DrmModeFbDirtyCmd {
    fb_id: u32,
    flags: u32,
    color: u32,
    num_clips: u32,
    clips_ptr: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct DrmModeCreateDumb {
    height: u32,
    width: u32,
    bpp: u32,
    flags: u32,
    handle: u32,
    pitch: u32,
    size: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct DrmModeMapDumb {
    handle: u32,
    pad: u32,
    offset: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct DrmModeDestroyDumb {
    handle: u32,
}

struct DrmScreen {
    file: fs::File,
    ptr: *mut u8,
    map_len: usize,
    w: usize,
    h: usize,
    pitch: usize,
    handle: u32,
    fb_id: u32,
    conn_id: u32,
    saved_crtc: DrmModeCrtc,
}

impl DrmScreen {
    fn open() -> Result<Self, String> {
        let mut last_err = String::from("/dev/dri/card* bulunamadi");
        for idx in 0..4 {
            let path = format!("/dev/dri/card{}", idx);
            if !fs::metadata(&path).is_ok() {
                continue;
            }
            match Self::open_card(&path) {
                Ok(s) => return Ok(s),
                Err(e) => last_err = format!("{}: {}", path, e),
            }
        }
        Err(last_err)
    }

    fn open_card(path: &str) -> Result<Self, String> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .map_err(|e| format!("acilamadi ({})", e))?;
        let fd = file.as_raw_fd();

        let mut res: DrmModeCardRes = unsafe { MaybeUninit::zeroed().assume_init() };
        drm_ioctl(fd, drm_iowr::<DrmModeCardRes>(0xA0), &mut res)
            .map_err(|e| format!("GETRESOURCES hatasi ({})", e))?;
        if res.count_connectors == 0 || res.count_crtcs == 0 {
            return Err("bagli ekran kaynagi yok".into());
        }

        let mut crtcs = vec![0u32; res.count_crtcs as usize];
        let mut conns = vec![0u32; res.count_connectors as usize];
        let mut fbs = vec![0u32; res.count_fbs.max(1) as usize];
        let mut encs = vec![0u32; res.count_encoders.max(1) as usize];
        res.crtc_id_ptr = crtcs.as_mut_ptr() as u64;
        res.connector_id_ptr = conns.as_mut_ptr() as u64;
        res.fb_id_ptr = fbs.as_mut_ptr() as u64;
        res.encoder_id_ptr = encs.as_mut_ptr() as u64;
        drm_ioctl(fd, drm_iowr::<DrmModeCardRes>(0xA0), &mut res)
            .map_err(|e| format!("GETRESOURCES(2) hatasi ({})", e))?;

        let mut chosen: Option<(u32, u32, DrmModeModeInfo)> = None;
        for &cid in &conns {
            let mut conn: DrmModeGetConnector = unsafe { MaybeUninit::zeroed().assume_init() };
            conn.connector_id = cid;
            if drm_ioctl(fd, drm_iowr::<DrmModeGetConnector>(0xA7), &mut conn).is_err() {
                continue;
            }
            if conn.connection != 1 || conn.count_modes == 0 {
                continue;
            }

            let mut modes: Vec<DrmModeModeInfo> =
                vec![unsafe { MaybeUninit::zeroed().assume_init() }; conn.count_modes as usize];
            let mut c_encs = vec![0u32; conn.count_encoders.max(1) as usize];
            conn.modes_ptr = modes.as_mut_ptr() as u64;
            conn.encoders_ptr = c_encs.as_mut_ptr() as u64;
            conn.count_props = 0;
            conn.props_ptr = 0;
            conn.prop_values_ptr = 0;
            if drm_ioctl(fd, drm_iowr::<DrmModeGetConnector>(0xA7), &mut conn).is_err() {
                continue;
            }

            let mut crtc_id = 0u32;
            if conn.encoder_id != 0 {
                let mut enc: DrmModeGetEncoder = unsafe { MaybeUninit::zeroed().assume_init() };
                enc.encoder_id = conn.encoder_id;
                if drm_ioctl(fd, drm_iowr::<DrmModeGetEncoder>(0xA6), &mut enc).is_ok()
                    && enc.crtc_id != 0
                {
                    crtc_id = enc.crtc_id;
                }
            }
            if crtc_id == 0 {
                'enc_loop: for &eid in c_encs.iter().take(conn.count_encoders as usize) {
                    let mut enc: DrmModeGetEncoder =
                        unsafe { MaybeUninit::zeroed().assume_init() };
                    enc.encoder_id = eid;
                    if drm_ioctl(fd, drm_iowr::<DrmModeGetEncoder>(0xA6), &mut enc).is_err() {
                        continue;
                    }
                    for (i, &candidate) in crtcs.iter().enumerate() {
                        if (enc.possible_crtcs & (1u32 << i)) != 0 {
                            crtc_id = candidate;
                            break 'enc_loop;
                        }
                    }
                }
            }

            if crtc_id != 0 {
                chosen = Some((cid, crtc_id, modes[0]));
                break;
            }
        }

        let (conn_id, crtc_id, fallback_mode) =
            chosen.ok_or_else(|| "aktif ekran baglantisi bulunamadi".to_string())?;

        let mut saved_crtc: DrmModeCrtc = unsafe { MaybeUninit::zeroed().assume_init() };
        saved_crtc.crtc_id = crtc_id;
        drm_ioctl(fd, drm_iowr::<DrmModeCrtc>(0xA1), &mut saved_crtc)
            .map_err(|e| format!("GETCRTC hatasi ({})", e))?;

        let mode = if saved_crtc.mode_valid != 0
            && saved_crtc.mode.hdisplay > 0
            && saved_crtc.mode.vdisplay > 0
        {
            saved_crtc.mode
        } else {
            fallback_mode
        };

        let w = mode.hdisplay as u32;
        let h = mode.vdisplay as u32;

        let mut create = DrmModeCreateDumb {
            height: h,
            width: w,
            bpp: 32,
            flags: 0,
            handle: 0,
            pitch: 0,
            size: 0,
        };
        drm_ioctl(fd, drm_iowr::<DrmModeCreateDumb>(0xB2), &mut create)
            .map_err(|e| format!("CREATE_DUMB hatasi ({})", e))?;

        let mut fb = DrmModeFbCmd {
            fb_id: 0,
            width: w,
            height: h,
            pitch: create.pitch,
            bpp: 32,
            depth: 24,
            handle: create.handle,
        };
        if let Err(e) = drm_ioctl(fd, drm_iowr::<DrmModeFbCmd>(0xAE), &mut fb) {
            let mut d = DrmModeDestroyDumb {
                handle: create.handle,
            };
            let _ = drm_ioctl(fd, drm_iowr::<DrmModeDestroyDumb>(0xB4), &mut d);
            return Err(format!("ADDFB hatasi ({})", e));
        }

        let mut map_req = DrmModeMapDumb {
            handle: create.handle,
            pad: 0,
            offset: 0,
        };
        if let Err(e) = drm_ioctl(fd, drm_iowr::<DrmModeMapDumb>(0xB3), &mut map_req) {
            let mut fb_id = fb.fb_id;
            let _ = drm_ioctl(fd, drm_iowr::<u32>(0xAF), &mut fb_id);
            let mut d = DrmModeDestroyDumb {
                handle: create.handle,
            };
            let _ = drm_ioctl(fd, drm_iowr::<DrmModeDestroyDumb>(0xB4), &mut d);
            return Err(format!("MAP_DUMB hatasi ({})", e));
        }

        let map_len = create.size as usize;
        let ptr = unsafe {
            libc::mmap(
                ptr::null_mut(),
                map_len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd,
                map_req.offset as libc::off_t,
            )
        };
        if ptr == libc::MAP_FAILED {
            let mut fb_id = fb.fb_id;
            let _ = drm_ioctl(fd, drm_iowr::<u32>(0xAF), &mut fb_id);
            let mut d = DrmModeDestroyDumb {
                handle: create.handle,
            };
            let _ = drm_ioctl(fd, drm_iowr::<DrmModeDestroyDumb>(0xB4), &mut d);
            return Err("DRM mmap basarisiz".into());
        }

        let mut set_crtc = DrmModeCrtc {
            set_connectors_ptr: &conn_id as *const u32 as u64,
            count_connectors: 1,
            crtc_id,
            fb_id: fb.fb_id,
            x: 0,
            y: 0,
            gamma_size: 0,
            mode_valid: 1,
            mode,
        };
        if let Err(e) = drm_ioctl(fd, drm_iowr::<DrmModeCrtc>(0xA2), &mut set_crtc) {
            unsafe {
                libc::munmap(ptr, map_len);
            }
            let mut fb_id = fb.fb_id;
            let _ = drm_ioctl(fd, drm_iowr::<u32>(0xAF), &mut fb_id);
            let mut d = DrmModeDestroyDumb {
                handle: create.handle,
            };
            let _ = drm_ioctl(fd, drm_iowr::<DrmModeDestroyDumb>(0xB4), &mut d);
            if e.raw_os_error() == Some(libc::EACCES) {
                return Err("DRM master izni reddedildi (baska bir grafik oturumu veya kmscon ekrani tutuyor; tty5 gibi klasik getty konsolunda dene)".into());
            }
            return Err(format!("SETCRTC hatasi ({})", e));
        }

        Ok(Self {
            file,
            ptr: ptr as *mut u8,
            map_len,
            w: w as usize,
            h: h as usize,
            pitch: create.pitch as usize,
            handle: create.handle,
            fb_id: fb.fb_id,
            conn_id,
            saved_crtc,
        })
    }

    fn blit(&mut self, src: &[u32]) {
        let row_bytes = self.w * 4;
        for y in 0..self.h {
            let dst_off = y * self.pitch;
            if dst_off + row_bytes > self.map_len {
                break;
            }
            let src_row = &src[y * self.w..(y + 1) * self.w];
            unsafe {
                ptr::copy_nonoverlapping(
                    src_row.as_ptr() as *const u8,
                    self.ptr.add(dst_off),
                    row_bytes,
                );
            }
        }
        // Intel i915 PSR panellerde ekrani aninda yenilemek icin DIRTYFB bildir
        let mut dirty = DrmModeFbDirtyCmd {
            fb_id: self.fb_id,
            flags: 0,
            color: 0,
            num_clips: 0,
            clips_ptr: 0,
        };
        let _ = drm_ioctl(
            self.file.as_raw_fd(),
            drm_iowr::<DrmModeFbDirtyCmd>(0xB1),
            &mut dirty,
        );
    }
}

impl Drop for DrmScreen {
    fn drop(&mut self) {
        if self.saved_crtc.fb_id != 0 {
            let mut restore = self.saved_crtc;
            let conn = self.conn_id;
            restore.set_connectors_ptr = &conn as *const u32 as u64;
            restore.count_connectors = 1;
            let _ = drm_ioctl(
                self.file.as_raw_fd(),
                drm_iowr::<DrmModeCrtc>(0xA2),
                &mut restore,
            );
        }
        unsafe {
            libc::munmap(self.ptr as *mut libc::c_void, self.map_len);
        }
        let mut fb_id = self.fb_id;
        let _ = drm_ioctl(self.file.as_raw_fd(), drm_iowr::<u32>(0xAF), &mut fb_id);
        let mut destroy = DrmModeDestroyDumb {
            handle: self.handle,
        };
        let _ = drm_ioctl(
            self.file.as_raw_fd(),
            drm_iowr::<DrmModeDestroyDumb>(0xB4),
            &mut destroy,
        );
    }
}

// ==================== YEDEK: KLASIK /dev/fb0 ====================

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

struct LegacyFb {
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

impl LegacyFb {
    fn open() -> Result<Self, String> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/fb0")
            .map_err(|e| format!("/dev/fb0 acilamadi ({})", e))?;
        let fd = file.as_raw_fd();
        let mut vinfo = MaybeUninit::<FbVarScreenInfo>::zeroed();
        let mut finfo = MaybeUninit::<FbFixScreenInfo>::zeroed();
        if unsafe { libc::ioctl(fd, 0x4600 as _, vinfo.as_mut_ptr()) } < 0 {
            return Err("FBIOGET_VSCREENINFO basarisiz".into());
        }
        if unsafe { libc::ioctl(fd, 0x4602 as _, finfo.as_mut_ptr()) } < 0 {
            return Err("FBIOGET_FSCREENINFO basarisiz".into());
        }
        let vinfo = unsafe { vinfo.assume_init() };
        let finfo = unsafe { finfo.assume_init() };
        if vinfo.bits_per_pixel != 32 && vinfo.bits_per_pixel != 16 {
            return Err(format!("Desteklenmeyen bpp: {}", vinfo.bits_per_pixel));
        }
        let map_len = finfo.smem_len as usize;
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
            return Err("fb0 mmap basarisiz".into());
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
        let bpp_bytes = (self.bpp / 8) as usize;
        let fast = self.bpp == 32
            && self.red.offset == 16
            && self.green.offset == 8
            && self.blue.offset == 0;
        for y in 0..self.h {
            let off = (y + self.yoff) * self.line_len + self.xoff * bpp_bytes;
            let row_bytes = self.w * bpp_bytes;
            if off + row_bytes > self.map_len {
                break;
            }
            let srow = &src[y * self.w..(y + 1) * self.w];
            let drow = unsafe { self.ptr.add(off) };
            if fast {
                unsafe {
                    ptr::copy_nonoverlapping(srow.as_ptr() as *const u8, drow, row_bytes);
                }
            } else if self.bpp == 32 {
                for (x, &px) in srow.iter().enumerate() {
                    let v = (((px >> 16) & 0xFF) << self.red.offset)
                        | (((px >> 8) & 0xFF) << self.green.offset)
                        | ((px & 0xFF) << self.blue.offset);
                    unsafe {
                        ptr::write_unaligned(drow.add(x * 4) as *mut u32, v);
                    }
                }
            } else {
                let rs = 8u32.saturating_sub(self.red.length);
                let gs = 8u32.saturating_sub(self.green.length);
                let bs = 8u32.saturating_sub(self.blue.length);
                for (x, &px) in srow.iter().enumerate() {
                    let v = ((((px >> 16) & 0xFF) >> rs) << self.red.offset
                        | (((px >> 8) & 0xFF) >> gs) << self.green.offset
                        | ((px & 0xFF) >> bs) << self.blue.offset)
                        as u16;
                    unsafe {
                        ptr::write_unaligned(drow.add(x * 2) as *mut u16, v);
                    }
                }
            }
        }
    }
}

impl Drop for LegacyFb {
    fn drop(&mut self) {
        unsafe {
            libc::munmap(self.ptr as *mut libc::c_void, self.map_len);
        }
    }
}

enum Screen {
    Drm(DrmScreen),
    Fb(LegacyFb),
}

impl Screen {
    fn open() -> Result<Self, String> {
        match DrmScreen::open() {
            Ok(s) => Ok(Screen::Drm(s)),
            Err(drm_err) => match LegacyFb::open() {
                Ok(fb) => Ok(Screen::Fb(fb)),
                Err(fb_err) => Err(format!("DRM ({}) | FB ({})", drm_err, fb_err)),
            },
        }
    }
    fn size(&self) -> (usize, usize) {
        match self {
            Screen::Drm(s) => (s.w, s.h),
            Screen::Fb(s) => (s.w, s.h),
        }
    }
    fn blit(&mut self, src: &[u32]) {
        match self {
            Screen::Drm(s) => s.blit(src),
            Screen::Fb(s) => s.blit(src),
        }
    }
}

// ==================== HAM KLAVYE OKUYUCU ====================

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
        let _ = write!(io::stdout(), "\x1b[?25l");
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
            0x03 => { out.push(KeyEv::CtrlC); i += 1; }
            b'\r' | b'\n' => { out.push(KeyEv::Enter); i += 1; }
            0x7f | 0x08 => { out.push(KeyEv::Backspace); i += 1; }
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
                        _ => { out.push(KeyEv::Esc); i += 1; }
                    }
                } else {
                    out.push(KeyEv::Esc);
                    i += 1;
                }
            }
            b if b >= 0x20 && b < 0x7f => { out.push(KeyEv::Char(b as char)); i += 1; }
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
                    "Bu konsol '{}' (muhtemelen kmscon) uzerinde calisiyor ve DRM ekran kontrolunu elinde tutuyor. Ctrl+Alt+F5 ile klasik tty5'e gec veya zorlamak icin 'rtop --fb' dene.",
                    t
                ));
            }
        }
    }

    let mut screen = Screen::open()?;
    let (w, h) = screen.size();
    let _term = RawTermGuard::enter();

    let mut backbuf = vec![0u32; w * h];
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
            draw::render(&mut backbuf, w, h, &stats, &grads, &ui, &mut scroll);
            screen.blit(&backbuf);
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
        if unsafe { libc::poll(&mut pfd, 1, wait_ms) } <= 0 {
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
