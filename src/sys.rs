#![allow(dead_code)]

use std::collections::{HashMap, VecDeque};
use std::ffi::{CStr, CString};
use std::fs;
use std::mem::MaybeUninit;
use std::net::Ipv4Addr;
use std::os::unix::fs::MetadataExt;
use std::time::Instant;

pub const HISTORY_LEN: usize = 320;
pub const MINI_HIST_LEN: usize = 20;

#[derive(Clone, Copy, Default)]
struct CpuTimes {
    total: u64,
    idle: u64,
}

#[derive(Clone)]
pub struct ProcInfo {
    pub pid: u32,
    pub name: String,
    pub cmd: String,
    pub threads: u32,
    pub user: String,
    pub mem_kb: u64,
    pub cpu_pct: f32,
    pub cpu_hist: VecDeque<f32>,
}

#[derive(Clone)]
pub struct DiskInfo {
    pub name: String,
    pub used_b: u64,
    pub free_b: u64,
    pub total_b: u64,
    pub used_pct: i32,
    pub free_pct: i32,
    pub is_swap: bool,
}

#[derive(Clone)]
pub struct BatteryInfo {
    pub pct: i32,
    pub status: char, // '^' charging, 'v' discharging, '#' full, 'o' unknown
    pub watts: Option<f32>,
    pub time_str: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SortMode {
    Pid,
    Program,
    Command,
    Threads,
    User,
    Mem,
    Cpu,
}

impl SortMode {
    pub fn label(self) -> &'static str {
        match self {
            SortMode::Pid => "pid",
            SortMode::Program => "program",
            SortMode::Command => "arguments",
            SortMode::Threads => "threads",
            SortMode::User => "user",
            SortMode::Mem => "memory",
            SortMode::Cpu => "cpu lazy",
        }
    }

    pub fn next(self) -> Self {
        match self {
            SortMode::Pid => SortMode::Program,
            SortMode::Program => SortMode::Command,
            SortMode::Command => SortMode::Threads,
            SortMode::Threads => SortMode::User,
            SortMode::User => SortMode::Mem,
            SortMode::Mem => SortMode::Cpu,
            SortMode::Cpu => SortMode::Pid,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            SortMode::Pid => SortMode::Cpu,
            SortMode::Program => SortMode::Pid,
            SortMode::Command => SortMode::Program,
            SortMode::Threads => SortMode::Command,
            SortMode::User => SortMode::Threads,
            SortMode::Mem => SortMode::User,
            SortMode::Cpu => SortMode::Mem,
        }
    }
}

struct NetDevState {
    prev_rx: u64,
    prev_tx: u64,
    offset_rx: u64,
    offset_tx: u64,
    top_rx: f64,
    top_tx: f64,
    rx_hist: VecDeque<f64>,
    tx_hist: VecDeque<f64>,
    initialized: bool,
}

impl NetDevState {
    fn new() -> Self {
        Self {
            prev_rx: 0,
            prev_tx: 0,
            offset_rx: 0,
            offset_tx: 0,
            top_rx: 0.0,
            top_tx: 0.0,
            rx_hist: VecDeque::from(vec![0.0; HISTORY_LEN]),
            tx_hist: VecDeque::from(vec![0.0; HISTORY_LEN]),
            initialized: false,
        }
    }
}

pub struct SysStats {
    pub cpu_model: String,
    pub cpu_total: f32,
    pub cpu_cores: Vec<f32>,
    pub cpu_history: VecDeque<f32>,
    pub core_histories: Vec<VecDeque<f32>>,
    pub cpu_temp_c: Option<f32>,
    pub cpu_temp_max: f32,
    pub temp_history: VecDeque<f32>,
    pub core_temps: Vec<Option<f32>>,
    pub cpu_freq_str: String,
    pub load_avg: String,
    pub uptime: String,
    pub clock: String,
    pub battery: Option<BatteryInfo>,

    pub mem_total_kb: u64,
    pub mem_used_kb: u64,
    pub mem_avail_kb: u64,
    pub mem_cached_kb: u64,
    pub mem_free_kb: u64,
    pub swap_total_kb: u64,
    pub swap_used_kb: u64,
    pub swap_free_kb: u64,
    pub mem_used_hist: VecDeque<f32>,
    pub mem_avail_hist: VecDeque<f32>,
    pub mem_cached_hist: VecDeque<f32>,
    pub mem_free_hist: VecDeque<f32>,

    pub disks: Vec<DiskInfo>,

    pub net_ifaces: Vec<String>,
    pub net_iface: String,
    pub net_ipv4: String,
    pub net_rx_bps: f64,
    pub net_tx_bps: f64,
    pub net_rx_top: f64,
    pub net_tx_top: f64,
    pub net_rx_total: u64,
    pub net_tx_total: u64,
    pub net_rx_hist: VecDeque<f64>,
    pub net_tx_hist: VecDeque<f64>,
    pub net_zero_active: bool,

    pub procs: Vec<ProcInfo>,
    pub total_procs: usize,

    page_kb: u64,
    uid_map: HashMap<u32, String>,
    prev_cpu_total: CpuTimes,
    prev_cpu_cores: Vec<CpuTimes>,
    prev_proc_ticks: HashMap<u32, u64>,
    proc_hist_map: HashMap<u32, VecDeque<f32>>,
    net_states: HashMap<String, NetDevState>,
    prev_net_time: Instant,
}

impl SysStats {
    pub fn new() -> Self {
        let (total, cores) = read_cpu_times();
        let core_count = cores.len().max(1);
        let page_kb = unsafe { (libc::sysconf(libc::_SC_PAGESIZE).max(4096) as u64) / 1024 };

        let mut s = Self {
            cpu_model: read_cpu_model(),
            cpu_total: 0.0,
            cpu_cores: vec![0.0; core_count],
            cpu_history: VecDeque::from(vec![0.0; HISTORY_LEN]),
            core_histories: vec![VecDeque::from(vec![0.0; MINI_HIST_LEN]); core_count],
            cpu_temp_c: None,
            cpu_temp_max: 95.0,
            temp_history: VecDeque::from(vec![0.0; MINI_HIST_LEN]),
            core_temps: vec![None; core_count],
            cpu_freq_str: String::new(),
            load_avg: String::new(),
            uptime: String::new(),
            clock: read_clock(),
            battery: None,

            mem_total_kb: 1,
            mem_used_kb: 0,
            mem_avail_kb: 0,
            mem_cached_kb: 0,
            mem_free_kb: 0,
            swap_total_kb: 0,
            swap_used_kb: 0,
            swap_free_kb: 0,
            mem_used_hist: VecDeque::from(vec![0.0; HISTORY_LEN]),
            mem_avail_hist: VecDeque::from(vec![0.0; HISTORY_LEN]),
            mem_cached_hist: VecDeque::from(vec![0.0; HISTORY_LEN]),
            mem_free_hist: VecDeque::from(vec![0.0; HISTORY_LEN]),

            disks: Vec::new(),

            net_ifaces: Vec::new(),
            net_iface: String::new(),
            net_ipv4: String::new(),
            net_rx_bps: 0.0,
            net_tx_bps: 0.0,
            net_rx_top: 0.0,
            net_tx_top: 0.0,
            net_rx_total: 0,
            net_tx_total: 0,
            net_rx_hist: VecDeque::from(vec![0.0; HISTORY_LEN]),
            net_tx_hist: VecDeque::from(vec![0.0; HISTORY_LEN]),
            net_zero_active: false,

            procs: Vec::new(),
            total_procs: 0,

            page_kb,
            uid_map: read_passwd(),
            prev_cpu_total: total,
            prev_cpu_cores: cores,
            prev_proc_ticks: HashMap::new(),
            proc_hist_map: HashMap::new(),
            net_states: HashMap::new(),
            prev_net_time: Instant::now(),
        };
        s.refresh(SortMode::Mem, false, false, "");
        s
    }

    pub fn refresh(&mut self, sort: SortMode, reverse: bool, per_core: bool, filter: &str) {
        let (curr_total, curr_cores) = read_cpu_times();
        let delta_total = curr_total.total.saturating_sub(self.prev_cpu_total.total);

        self.cpu_total = delta_pct(self.prev_cpu_total, curr_total);
        if self.cpu_cores.len() != curr_cores.len() {
            self.cpu_cores.resize(curr_cores.len(), 0.0);
            self.core_histories
                .resize(curr_cores.len(), VecDeque::from(vec![0.0; MINI_HIST_LEN]));
            self.core_temps.resize(curr_cores.len(), None);
        }
        for (i, &c) in curr_cores.iter().enumerate() {
            let prev = self.prev_cpu_cores.get(i).copied().unwrap_or_default();
            let pct = delta_pct(prev, c);
            self.cpu_cores[i] = pct;
            push_f32(&mut self.core_histories[i], pct, MINI_HIST_LEN);
        }
        self.prev_cpu_total = curr_total;
        self.prev_cpu_cores = curr_cores;
        push_f32(&mut self.cpu_history, self.cpu_total, HISTORY_LEN);

        let (pkg_t, c_temps) = read_cpu_temps(self.cpu_cores.len());
        self.cpu_temp_c = pkg_t;
        self.core_temps = c_temps;
        if let Some(t) = pkg_t {
            let scaled = ((t - 23.0) * 100.0 / (self.cpu_temp_max - 23.0).max(1.0)).clamp(0.0, 100.0);
            push_f32(&mut self.temp_history, scaled, MINI_HIST_LEN);
        }

        self.cpu_freq_str = read_cpu_freq_str();
        self.load_avg = read_loadavg();
        self.uptime = read_uptime();
        self.clock = read_clock();
        self.battery = read_battery();

        self.read_meminfo();
        self.read_disks();
        self.read_net();
        self.read_procs(delta_total, sort, reverse, per_core, filter);
    }

    pub fn update_clock_only(&mut self) {
        self.clock = read_clock();
        self.uptime = read_uptime();
    }

    pub fn resort(&mut self, sort: SortMode, reverse: bool) {
        sort_procs(&mut self.procs, sort, reverse);
    }

    pub fn cycle_iface(&mut self, dir: i32) {
        if self.net_ifaces.is_empty() {
            return;
        }
        let pos = self
            .net_ifaces
            .iter()
            .position(|x| x == &self.net_iface)
            .unwrap_or(0) as i32;
        let n = self.net_ifaces.len() as i32;
        let next = ((pos + dir) % n + n) % n;
        self.net_iface = self.net_ifaces[next as usize].clone();
        self.net_ipv4 = read_ipv4(&self.net_iface);
        if let Some(st) = self.net_states.get(&self.net_iface) {
            self.net_rx_hist = st.rx_hist.clone();
            self.net_tx_hist = st.tx_hist.clone();
            self.net_rx_top = st.top_rx;
            self.net_tx_top = st.top_tx;
            self.net_rx_total = st.prev_rx.saturating_sub(st.offset_rx);
            self.net_tx_total = st.prev_tx.saturating_sub(st.offset_tx);
            self.net_zero_active = st.offset_rx > 0 || st.offset_tx > 0;
        }
    }

    pub fn toggle_net_zero(&mut self) {
        if let Some(st) = self.net_states.get_mut(&self.net_iface) {
            if st.offset_rx > 0 || st.offset_tx > 0 {
                st.offset_rx = 0;
                st.offset_tx = 0;
                self.net_zero_active = false;
            } else {
                st.offset_rx = st.prev_rx;
                st.offset_tx = st.prev_tx;
                self.net_zero_active = true;
            }
            self.net_rx_total = st.prev_rx.saturating_sub(st.offset_rx);
            self.net_tx_total = st.prev_tx.saturating_sub(st.offset_tx);
        }
    }

    fn read_meminfo(&mut self) {
        let Ok(content) = fs::read_to_string("/proc/meminfo") else {
            return;
        };
        let mut total = 0u64;
        let mut free = 0u64;
        let mut avail = 0u64;
        let mut buffers = 0u64;
        let mut cached = 0u64;
        let mut sreclaim = 0u64;
        let mut swap_total = 0u64;
        let mut swap_free = 0u64;

        for line in content.lines() {
            let mut parts = line.split_whitespace();
            let Some(key) = parts.next() else { continue };
            let val: u64 = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
            match key {
                "MemTotal:" => total = val,
                "MemFree:" => free = val,
                "MemAvailable:" => avail = val,
                "Buffers:" => buffers = val,
                "Cached:" => cached = val,
                "SReclaimable:" => sreclaim = val,
                "SwapTotal:" => swap_total = val,
                "SwapFree:" => swap_free = val,
                _ => {}
            }
        }

        self.mem_total_kb = total.max(1);
        self.mem_free_kb = free;
        self.mem_avail_kb = avail;
        self.mem_used_kb = total.saturating_sub(avail);
        self.mem_cached_kb = buffers + cached + sreclaim;
        self.swap_total_kb = swap_total;
        self.swap_free_kb = swap_free;
        self.swap_used_kb = swap_total.saturating_sub(swap_free);

        let tot = self.mem_total_kb as f32;
        push_f32(&mut self.mem_used_hist, self.mem_used_kb as f32 / tot * 100.0, HISTORY_LEN);
        push_f32(&mut self.mem_avail_hist, self.mem_avail_kb as f32 / tot * 100.0, HISTORY_LEN);
        push_f32(&mut self.mem_cached_hist, self.mem_cached_kb as f32 / tot * 100.0, HISTORY_LEN);
        push_f32(&mut self.mem_free_hist, self.mem_free_kb as f32 / tot * 100.0, HISTORY_LEN);
    }

    fn read_disks(&mut self) {
        let mut out = Vec::new();
        let mounts = fs::read_to_string("/proc/mounts").unwrap_or_default();
        let mut mounted = Vec::new();
        for line in mounts.lines() {
            let mut parts = line.split_whitespace();
            let _dev = parts.next();
            let Some(mp) = parts.next() else { continue };
            let Some(fstype) = parts.next() else { continue };
            if matches!(
                fstype,
                "ext4" | "ext3" | "btrfs" | "xfs" | "vfat" | "f2fs" | "ntfs" | "ntfs3" | "zfs"
            ) {
                mounted.push(mp.to_string());
            }
        }

        let order: [(&str, &str); 4] = [
            ("/", "root"),
            ("/home", "home"),
            ("/boot", "boot"),
            ("/boot/efi", "efi"),
        ];

        for (path, label) in order {
            if !mounted.iter().any(|m| m == path) {
                continue;
            }
            if let Some((used_b, free_b, total_b)) = statvfs_bytes(path) {
                let used_pct = ((used_b as f64 / total_b.max(1) as f64) * 100.0).round() as i32;
                let free_pct = ((free_b as f64 / total_b.max(1) as f64) * 100.0).round() as i32;
                out.push(DiskInfo {
                    name: label.into(),
                    used_b,
                    free_b,
                    total_b,
                    used_pct: used_pct.clamp(0, 100),
                    free_pct: free_pct.clamp(0, 100),
                    is_swap: false,
                });
                if path == "/" && self.swap_total_kb > 0 {
                    let st = self.swap_total_kb * 1024;
                    let su = self.swap_used_kb * 1024;
                    let sf = self.swap_free_kb * 1024;
                    let sp = ((su as f64 / st.max(1) as f64) * 100.0).round() as i32;
                    out.push(DiskInfo {
                        name: "swap".into(),
                        used_b: su,
                        free_b: sf,
                        total_b: st,
                        used_pct: sp.clamp(0, 100),
                        free_pct: (100 - sp).clamp(0, 100),
                        is_swap: true,
                    });
                }
            }
        }
        self.disks = out;
    }

    fn read_net(&mut self) {
        let Ok(content) = fs::read_to_string("/proc/net/dev") else {
            return;
        };
        let now = Instant::now();
        let dt = now.duration_since(self.prev_net_time).as_secs_f64().max(0.05);
        self.prev_net_time = now;

        let mut ifaces = Vec::new();
        let mut best_non_lo: Option<(String, u64)> = None;

        for line in content.lines().skip(2) {
            let Some((name_part, rest)) = line.split_once(':') else {
                continue;
            };
            let iface = name_part.trim().to_string();
            let cols: Vec<u64> = rest
                .split_whitespace()
                .filter_map(|v| v.parse().ok())
                .collect();
            if cols.len() < 9 {
                continue;
            }
            let rx = cols[0];
            let tx = cols[8];
            ifaces.push(iface.clone());

            if iface != "lo" {
                let score = rx.saturating_add(tx);
                if best_non_lo.as_ref().map_or(true, |(_, b)| score > *b) {
                    best_non_lo = Some((iface.clone(), score));
                }
            }

            let st = self.net_states.entry(iface).or_insert_with(NetDevState::new);
            if st.initialized {
                let rx_bps = rx.saturating_sub(st.prev_rx) as f64 / dt;
                let tx_bps = tx.saturating_sub(st.prev_tx) as f64 / dt;
                if rx_bps > st.top_rx {
                    st.top_rx = rx_bps;
                }
                if tx_bps > st.top_tx {
                    st.top_tx = tx_bps;
                }
                push_f64(&mut st.rx_hist, rx_bps, HISTORY_LEN);
                push_f64(&mut st.tx_hist, tx_bps, HISTORY_LEN);
            } else {
                st.initialized = true;
            }
            st.prev_rx = rx;
            st.prev_tx = tx;
        }

        self.net_ifaces = ifaces;
        if self.net_iface.is_empty() || !self.net_ifaces.contains(&self.net_iface) {
            self.net_iface = best_non_lo
                .map(|(n, _)| n)
                .or_else(|| self.net_ifaces.first().cloned())
                .unwrap_or_else(|| "lo".into());
        }
        self.net_ipv4 = read_ipv4(&self.net_iface);

        if let Some(st) = self.net_states.get(&self.net_iface) {
            self.net_rx_bps = st.rx_hist.back().copied().unwrap_or(0.0);
            self.net_tx_bps = st.tx_hist.back().copied().unwrap_or(0.0);
            self.net_rx_top = st.top_rx;
            self.net_tx_top = st.top_tx;
            self.net_rx_total = st.prev_rx.saturating_sub(st.offset_rx);
            self.net_tx_total = st.prev_tx.saturating_sub(st.offset_tx);
            self.net_rx_hist = st.rx_hist.clone();
            self.net_tx_hist = st.tx_hist.clone();
            self.net_zero_active = st.offset_rx > 0 || st.offset_tx > 0;
        }
    }

    fn read_procs(
        &mut self,
        delta_total_cpu: u64,
        sort: SortMode,
        reverse: bool,
        per_core: bool,
        filter: &str,
    ) {
        let Ok(entries) = fs::read_dir("/proc") else {
            return;
        };
        let core_mult = if per_core {
            self.cpu_cores.len().max(1) as f32
        } else {
            1.0
        };
        let filter_lc = filter.to_lowercase();

        let mut list = Vec::with_capacity(180);
        let mut new_ticks = HashMap::with_capacity(180);
        let mut alive_pids = HashMap::with_capacity(180);

        for entry in entries.flatten() {
            let fname = entry.file_name();
            let Some(pid) = fname.to_str().and_then(|s| s.parse::<u32>().ok()) else {
                continue;
            };
            let path = entry.path();
            let Ok(s) = fs::read_to_string(path.join("stat")) else {
                continue;
            };
            let (Some(open), Some(close)) = (s.find('('), s.rfind(')')) else {
                continue;
            };
            let name = s[open + 1..close].to_string();
            let Some(rest) = s.get(close + 1..) else {
                continue;
            };
            let fields: Vec<&str> = rest.trim_start().split_whitespace().collect();
            if fields.len() <= 21 {
                continue;
            }

            let utime: u64 = fields[11].parse().unwrap_or(0);
            let stime: u64 = fields[12].parse().unwrap_or(0);
            let threads: u32 = fields[17].parse().unwrap_or(1);
            let rss_pages: u64 = fields[21].parse().unwrap_or(0);
            let mem_kb = rss_pages * self.page_kb;
            let ticks = utime + stime;
            new_ticks.insert(pid, ticks);
            alive_pids.insert(pid, ());

            let cpu_pct = if delta_total_cpu > 0 {
                if let Some(&prev) = self.prev_proc_ticks.get(&pid) {
                    let dp = ticks.saturating_sub(prev);
                    ((dp as f32 / delta_total_cpu as f32) * 100.0 * core_mult).max(0.0)
                } else {
                    0.0
                }
            } else {
                0.0
            };

            let hist = self
                .proc_hist_map
                .entry(pid)
                .or_insert_with(|| VecDeque::from(vec![0.0; 12]));
            let graph_v = if cpu_pct >= 0.1 && cpu_pct < 5.0 {
                5.0
            } else {
                cpu_pct.clamp(0.0, 100.0)
            };
            push_f32(hist, graph_v, 12);

            let uid = entry.metadata().ok().map(|m| m.uid()).unwrap_or(0);
            let user = self
                .uid_map
                .get(&uid)
                .cloned()
                .unwrap_or_else(|| uid.to_string());

            let cmd = fs::read(path.join("cmdline"))
                .ok()
                .map(|raw| {
                    raw.split(|&b| b == 0)
                        .filter(|p| !p.is_empty())
                        .map(|p| String::from_utf8_lossy(p).into_owned())
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .filter(|c| !c.is_empty())
                .unwrap_or_else(|| name.clone());

            if !filter_lc.is_empty() {
                let m = pid.to_string().contains(&filter_lc)
                    || name.to_lowercase().contains(&filter_lc)
                    || cmd.to_lowercase().contains(&filter_lc)
                    || user.to_lowercase().contains(&filter_lc);
                if !m {
                    continue;
                }
            }

            list.push(ProcInfo {
                pid,
                name,
                cmd,
                threads,
                user,
                mem_kb,
                cpu_pct,
                cpu_hist: hist.clone(),
            });
        }

        self.proc_hist_map.retain(|k, _| alive_pids.contains_key(k));
        self.prev_proc_ticks = new_ticks;
        self.total_procs = list.len();
        sort_procs(&mut list, sort, reverse);
        self.procs = list;
    }
}

pub fn send_signal(pid: u32, sig: i32) {
    if pid <= 1 {
        return;
    }
    unsafe {
        libc::kill(pid as libc::pid_t, sig);
    }
}

fn sort_procs(procs: &mut [ProcInfo], sort: SortMode, reverse: bool) {
    match sort {
        SortMode::Pid => procs.sort_by(|a, b| b.pid.cmp(&a.pid)),
        SortMode::Program => procs.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
        SortMode::Command => procs.sort_by(|a, b| a.cmd.to_lowercase().cmp(&b.cmd.to_lowercase())),
        SortMode::Threads => procs.sort_by(|a, b| b.threads.cmp(&a.threads).then_with(|| b.mem_kb.cmp(&a.mem_kb))),
        SortMode::User => procs.sort_by(|a, b| a.user.cmp(&b.user).then_with(|| b.mem_kb.cmp(&a.mem_kb))),
        SortMode::Mem => procs.sort_by(|a, b| {
            b.mem_kb
                .cmp(&a.mem_kb)
                .then_with(|| b.cpu_pct.total_cmp(&a.cpu_pct))
                .then_with(|| a.pid.cmp(&b.pid))
        }),
        SortMode::Cpu => procs.sort_by(|a, b| {
            b.cpu_pct
                .total_cmp(&a.cpu_pct)
                .then_with(|| b.mem_kb.cmp(&a.mem_kb))
                .then_with(|| a.pid.cmp(&b.pid))
        }),
    }
    if reverse {
        procs.reverse();
    }
}

fn push_f32(buf: &mut VecDeque<f32>, val: f32, max_len: usize) {
    while buf.len() >= max_len {
        buf.pop_front();
    }
    buf.push_back(val.clamp(0.0, 100.0));
}

fn push_f64(buf: &mut VecDeque<f64>, val: f64, max_len: usize) {
    while buf.len() >= max_len {
        buf.pop_front();
    }
    buf.push_back(val.max(0.0));
}

fn statvfs_bytes(path: &str) -> Option<(u64, u64, u64)> {
    let cpath = CString::new(path).ok()?;
    let mut st = MaybeUninit::<libc::statvfs>::zeroed();
    if unsafe { libc::statvfs(cpath.as_ptr(), st.as_mut_ptr()) } != 0 {
        return None;
    }
    let st = unsafe { st.assume_init() };
    let fr = st.f_frsize as u64;
    let total = (st.f_blocks as u64).saturating_mul(fr);
    let free = (st.f_bavail as u64).saturating_mul(fr);
    let bfree = (st.f_bfree as u64).saturating_mul(fr);
    if total == 0 {
        return None;
    }
    Some((total.saturating_sub(bfree), free, total))
}

fn read_ipv4(target: &str) -> String {
    unsafe {
        let mut ifap: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut ifap) != 0 || ifap.is_null() {
            return String::new();
        }
        let mut out = String::new();
        let mut cur = ifap;
        while !cur.is_null() {
            let ifa = &*cur;
            if !ifa.ifa_name.is_null() && !ifa.ifa_addr.is_null() {
                let name = CStr::from_ptr(ifa.ifa_name).to_string_lossy();
                if name == target && (*ifa.ifa_addr).sa_family as i32 == libc::AF_INET {
                    let sin = &*(ifa.ifa_addr as *const libc::sockaddr_in);
                    let ip = Ipv4Addr::from(sin.sin_addr.s_addr.to_ne_bytes());
                    out = ip.to_string();
                    break;
                }
            }
            cur = ifa.ifa_next;
        }
        libc::freeifaddrs(ifap);
        out
    }
}

fn read_passwd() -> HashMap<u32, String> {
    let mut map = HashMap::new();
    let Ok(content) = fs::read_to_string("/etc/passwd") else {
        return map;
    };
    for line in content.lines() {
        let mut parts = line.split(':');
        let Some(name) = parts.next() else { continue };
        let _ = parts.next();
        if let Some(uid) = parts.next().and_then(|u| u.parse::<u32>().ok()) {
            map.insert(uid, name.to_string());
        }
    }
    map
}

fn parse_cpu_line(line: &str) -> CpuTimes {
    let vals: Vec<u64> = line
        .split_whitespace()
        .skip(1)
        .filter_map(|v| v.parse().ok())
        .collect();
    let idle = vals.get(3).copied().unwrap_or(0) + vals.get(4).copied().unwrap_or(0);
    let total: u64 = vals.iter().take(8).sum();
    CpuTimes { total, idle }
}

fn read_cpu_times() -> (CpuTimes, Vec<CpuTimes>) {
    let Ok(content) = fs::read_to_string("/proc/stat") else {
        return (CpuTimes::default(), Vec::new());
    };
    let mut total = CpuTimes::default();
    let mut cores = Vec::new();
    for line in content.lines() {
        if line.starts_with("cpu ") {
            total = parse_cpu_line(line);
        } else if line.starts_with("cpu") {
            cores.push(parse_cpu_line(line));
        } else {
            break;
        }
    }
    (total, cores)
}

fn delta_pct(prev: CpuTimes, curr: CpuTimes) -> f32 {
    let dt = curr.total.saturating_sub(prev.total);
    let di = curr.idle.saturating_sub(prev.idle);
    if dt == 0 {
        return 0.0;
    }
    ((dt.saturating_sub(di) as f32) / (dt as f32) * 100.0).clamp(0.0, 100.0)
}

// btop_shared.cpp -> Cpu::trim_name mantigi
fn read_cpu_model() -> String {
    let Ok(content) = fs::read_to_string("/proc/cpuinfo") else {
        return "CPU".into();
    };
    for line in content.lines() {
        if line.starts_with("model name") {
            if let Some((_, val)) = line.split_once(':') {
                let mut s = val.split('@').next().unwrap_or("").to_string();
                for rm in ["Processor", "CPU", "(R)", "(TM)", "Intel", "AMD", "Core"] {
                    s = s.replace(rm, "");
                }
                let clean = s.split_whitespace().collect::<Vec<_>>().join(" ");
                if !clean.is_empty() {
                    return clean;
                }
            }
        }
    }
    "CPU".into()
}

fn read_cpu_temps(core_count: usize) -> (Option<f32>, Vec<Option<f32>>) {
    let mut pkg: Option<f32> = None;
    let mut cores = vec![None; core_count];

    if let Ok(hwmons) = fs::read_dir("/sys/class/hwmon") {
        for entry in hwmons.flatten() {
            let p = entry.path();
            let name = fs::read_to_string(p.join("name"))
                .unwrap_or_default()
                .trim()
                .to_lowercase();
            if !(name.contains("coretemp") || name.contains("k10temp") || name.contains("zenpower")) {
                continue;
            }
            for i in 1..=32 {
                let Ok(val_s) = fs::read_to_string(p.join(format!("temp{}_input", i))) else {
                    continue;
                };
                let Ok(mc) = val_s.trim().parse::<f32>() else {
                    continue;
                };
                let t = mc / 1000.0;
                if t <= 0.0 || t > 130.0 {
                    continue;
                }
                let lbl = fs::read_to_string(p.join(format!("temp{}_label", i)))
                    .unwrap_or_default()
                    .trim()
                    .to_lowercase();
                if lbl.contains("package") || lbl.contains("tctl") || lbl.contains("tdie") || pkg.is_none() {
                    if lbl.contains("package") || lbl.contains("tctl") || lbl.contains("tdie") {
                        pkg = Some(t);
                    }
                }
                if let Some(rest) = lbl.strip_prefix("core ") {
                    if let Ok(idx) = rest.trim().parse::<usize>() {
                        if idx < cores.len() {
                            cores[idx] = Some(t);
                        }
                    }
                }
            }
            if pkg.is_some() {
                break;
            }
        }
    }

    if pkg.is_none() {
        if let Ok(zones) = fs::read_dir("/sys/class/thermal") {
            let mut fallback = None;
            for entry in zones.flatten() {
                if !entry.file_name().to_string_lossy().starts_with("thermal_zone") {
                    continue;
                }
                let p = entry.path();
                let temp = fs::read_to_string(p.join("temp"))
                    .ok()
                    .and_then(|s| s.trim().parse::<f32>().ok())
                    .map(|mc| mc / 1000.0);
                let Some(t) = temp else { continue };
                if t <= 0.0 || t > 130.0 {
                    continue;
                }
                let kind = fs::read_to_string(p.join("type"))
                    .unwrap_or_default()
                    .to_lowercase();
                if kind.contains("pkg") || kind.contains("x86") || kind.contains("cpu") {
                    pkg = Some(t);
                    break;
                }
                if fallback.is_none() {
                    fallback = Some(t);
                }
            }
            if pkg.is_none() {
                pkg = fallback;
            }
        }
    }

    (pkg, cores)
}

fn read_cpu_freq_str() -> String {
    let khz = fs::read_to_string("/sys/devices/system/cpu/cpufreq/policy0/scaling_cur_freq")
        .or_else(|_| fs::read_to_string("/sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq"))
        .ok()
        .and_then(|s| s.trim().parse::<f64>().ok());

    if let Some(k) = khz {
        if k >= 1_000_000.0 {
            return format!("{:.1} GHz", k / 1_000_000.0);
        } else {
            return format!("{:.0} MHz", k / 1_000.0);
        }
    }
    if let Ok(content) = fs::read_to_string("/proc/cpuinfo") {
        for line in content.lines() {
            if line.starts_with("cpu MHz") {
                if let Some((_, v)) = line.split_once(':') {
                    if let Ok(mhz) = v.trim().parse::<f64>() {
                        if mhz >= 1000.0 {
                            return format!("{:.1} GHz", mhz / 1000.0);
                        }
                        return format!("{:.0} MHz", mhz);
                    }
                }
            }
        }
    }
    String::new()
}

fn read_battery() -> Option<BatteryInfo> {
    let entries = fs::read_dir("/sys/class/power_supply").ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("BAT") {
            continue;
        }
        let p = entry.path();
        let pct = fs::read_to_string(p.join("capacity"))
            .ok()
            .and_then(|s| s.trim().parse::<i32>().ok())?
            .clamp(0, 100);
        let st_str = fs::read_to_string(p.join("status"))
            .unwrap_or_default()
            .trim()
            .to_lowercase();
        let status = match st_str.as_str() {
            "charging" => '^',
            "discharging" => 'v',
            "full" => '#',
            _ => 'o',
        };

        let power_uw = fs::read_to_string(p.join("power_now"))
            .ok()
            .and_then(|s| s.trim().parse::<f64>().ok());
        let energy_now = fs::read_to_string(p.join("energy_now"))
            .ok()
            .and_then(|s| s.trim().parse::<f64>().ok());
        let energy_full = fs::read_to_string(p.join("energy_full"))
            .ok()
            .and_then(|s| s.trim().parse::<f64>().ok());

        let current_ua = fs::read_to_string(p.join("current_now"))
            .ok()
            .and_then(|s| s.trim().parse::<f64>().ok());
        let voltage_uv = fs::read_to_string(p.join("voltage_now"))
            .ok()
            .and_then(|s| s.trim().parse::<f64>().ok());
        let charge_now = fs::read_to_string(p.join("charge_now"))
            .ok()
            .and_then(|s| s.trim().parse::<f64>().ok());
        let charge_full = fs::read_to_string(p.join("charge_full"))
            .ok()
            .and_then(|s| s.trim().parse::<f64>().ok());

        let watts = power_uw
            .map(|uw| (uw / 1_000_000.0) as f32)
            .or_else(|| Some(((current_ua? * voltage_uv?) / 1e12) as f32));

        let secs: Option<u64> = if let (Some(en), Some(pw)) = (energy_now, power_uw) {
            if pw > 1000.0 {
                let hrs = if status == '^' {
                    energy_full.map(|ef| (ef - en).max(0.0) / pw)
                } else {
                    Some(en / pw)
                };
                hrs.map(|h| (h * 3600.0) as u64)
            } else {
                None
            }
        } else if let (Some(cn), Some(cu)) = (charge_now, current_ua) {
            if cu > 1000.0 {
                let hrs = if status == '^' {
                    charge_full.map(|cf| (cf - cn).max(0.0) / cu)
                } else {
                    Some(cn / cu)
                };
                hrs.map(|h| (h * 3600.0) as u64)
            } else {
                None
            }
        } else {
            None
        };

        let time_str = secs
            .filter(|&s| s > 0 && s < 86400 * 5)
            .map(|s| format!("{:02}:{:02}", s / 3600, (s % 3600) / 60))
            .unwrap_or_default();

        return Some(BatteryInfo {
            pct,
            status,
            watts,
            time_str,
        });
    }
    None
}

fn read_loadavg() -> String {
    fs::read_to_string("/proc/loadavg")
        .ok()
        .map(|s| s.split_whitespace().take(3).collect::<Vec<_>>().join(" "))
        .unwrap_or_default()
}

fn read_uptime() -> String {
    let secs = fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok())
        .unwrap_or(0.0) as u64;
    let d = secs / 86400;
    let h = (secs % 86400) / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if d > 0 {
        format!("{}d {:02}:{:02}", d, h, m)
    } else {
        format!("{:02}:{:02}:{:02}", h, m, s)
    }
}

fn read_clock() -> String {
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm = MaybeUninit::<libc::tm>::zeroed();
        if libc::localtime_r(&now, tm.as_mut_ptr()).is_null() {
            return "--:--:--".into();
        }
        let tm = tm.assume_init();
        format!("{:02}:{:02}:{:02}", tm.tm_hour, tm.tm_min, tm.tm_sec)
    }
}

// btop_tools.cpp -> floating_humanizer mantigi
pub fn humanize(bytes: u64, shorten: bool, bits: bool, per_sec: bool) -> String {
    const BYTE_UNITS: [&str; 6] = ["Byte", "KiB", "MiB", "GiB", "TiB", "PiB"];
    const BIT_UNITS: [&str; 6] = ["bit", "Kib", "Mib", "Gib", "Tib", "Pib"];
    let units = if bits { &BIT_UNITS } else { &BYTE_UNITS };

    let mut val = (bytes as f64) * if bits { 8.0 } else { 1.0 };
    let mut idx = 0usize;
    while val >= 1023.5 && idx + 1 < units.len() {
        val /= 1024.0;
        idx += 1;
    }

    let mut out = if shorten {
        let num = if (val * 100.0).round() / 100.0 >= 9.95 || idx == 0 {
            format!("{:.0}", val)
        } else {
            format!("{:.1}", val)
        };
        format!("{}{}", num, &units[idx][..1])
    } else {
        let num = if (val * 10.0).round() / 10.0 >= 99.95 || idx == 0 {
            format!("{:.0}", val)
        } else if (val * 100.0).round() / 100.0 >= 9.995 {
            format!("{:.1}", val)
        } else {
            format!("{:.2}", val)
        };
        format!("{} {}", num, units[idx])
    };

    if per_sec {
        out.push_str(if bits { "ps" } else { "/s" });
    }
    out
}
