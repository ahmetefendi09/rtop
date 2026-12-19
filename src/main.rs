mod fb;
mod draw;
mod sys;
mod theme;

use softbuffer::{Context, Surface};
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::{Duration, Instant};
use sys::{send_signal, SortMode, SysStats};
use theme::Gradients;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Window, WindowId};

struct App {
    surface: Option<Surface<Arc<Window>, Arc<Window>>>,
    context: Option<Context<Arc<Window>>>,
    window: Option<Arc<Window>>,
    last_size: (u32, u32),
    stats: SysStats,
    grads: Gradients,

    show_cpu: bool,
    show_mem: bool,
    show_net: bool,
    show_proc: bool,
    show_disks: bool,
    net_auto: bool,
    net_sync: bool,

    sort: SortMode,
    reverse: bool,
    per_core: bool,
    paused: bool,
    filtering: bool,
    filter: String,
    old_filter: String,

    selected: usize,
    scroll: usize,
    interval_ms: u64,
    next_tick: Instant,
    next_clock: Instant,
    status_msg: Option<(String, Instant)>,
}

impl App {
    fn new() -> Self {
        let now = Instant::now();
        Self {
            surface: None,
            context: None,
            window: None,
            last_size: (0, 0),
            stats: SysStats::new(),
            grads: Gradients::default_btop(),

            show_cpu: true,
            show_mem: true,
            show_net: true,
            show_proc: true,
            show_disks: true,
            net_auto: true,
            net_sync: true,

            sort: SortMode::Mem,
            reverse: false,
            per_core: false,
            paused: false,
            filtering: false,
            filter: String::new(),
            old_filter: String::new(),

            selected: 0,
            scroll: 0,
            interval_ms: 1500,
            next_tick: now + Duration::from_millis(250),
            next_clock: now + Duration::from_secs(1),
            status_msg: None,
        }
    }

    fn redraw(&self) {
        if let Some(win) = &self.window {
            win.request_redraw();
        }
    }

    fn set_status(&mut self, msg: String) {
        self.status_msg = Some((msg, Instant::now() + Duration::from_secs(2)));
    }

    fn toggle_box(&mut self, which: u8) {
        let count = (self.show_cpu as u8)
            + (self.show_mem as u8)
            + (self.show_net as u8)
            + (self.show_proc as u8);
        match which {
            1 if !self.show_cpu || count > 1 => self.show_cpu = !self.show_cpu,
            2 if !self.show_mem || count > 1 => self.show_mem = !self.show_mem,
            3 if !self.show_net || count > 1 => self.show_net = !self.show_net,
            4 if !self.show_proc || count > 1 => self.show_proc = !self.show_proc,
            _ => {}
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("rtop")
            .with_inner_size(LogicalSize::new(1120.0, 680.0));
        let win = Arc::new(event_loop.create_window(attrs).expect("Pencere acilamadi"));
        let ctx = Context::new(win.clone()).expect("Softbuffer context hatasi");
        let surf = Surface::new(&ctx, win.clone()).expect("Softbuffer surface hatasi");

        self.window = Some(win);
        self.context = Some(ctx);
        self.surface = Some(surf);
        self.redraw();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(_) => self.redraw(),
            WindowEvent::MouseWheel { delta, .. } => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => (p.y / 20.0) as f32,
                };
                let max_p = self.stats.procs.len();
                if dy > 0.0 {
                    self.scroll = self.scroll.saturating_sub(3);
                } else if dy < 0.0 && max_p > 0 {
                    self.scroll = (self.scroll + 3).min(max_p.saturating_sub(1));
                }
                self.redraw();
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state != ElementState::Pressed {
                    return;
                }

                // Canli filtreleme modu
                if self.filtering {
                    match event.logical_key.as_ref() {
                        Key::Named(NamedKey::Escape) => {
                            self.filter = self.old_filter.clone();
                            self.filtering = false;
                            self.stats.refresh(self.sort, self.reverse, self.per_core, &self.filter);
                        }
                        Key::Named(NamedKey::Enter) => {
                            self.filtering = false;
                        }
                        Key::Named(NamedKey::Backspace) => {
                            self.filter.pop();
                            self.selected = 0;
                            self.scroll = 0;
                            self.stats.refresh(self.sort, self.reverse, self.per_core, &self.filter);
                        }
                        Key::Named(NamedKey::Space) => {
                            self.filter.push(' ');
                            self.selected = 0;
                            self.scroll = 0;
                            self.stats.refresh(self.sort, self.reverse, self.per_core, &self.filter);
                        }
                        Key::Character(s) => {
                            for ch in s.chars() {
                                if !ch.is_control() {
                                    self.filter.push(ch);
                                }
                            }
                            self.selected = 0;
                            self.scroll = 0;
                            self.stats.refresh(self.sort, self.reverse, self.per_core, &self.filter);
                        }
                        _ => {}
                    }
                    self.redraw();
                    return;
                }

                let max_p = self.stats.procs.len();
                match event.logical_key.as_ref() {
                    Key::Character("q") | Key::Character("Q") => event_loop.exit(),
                    Key::Named(NamedKey::Escape) => {
                        if self.selected > 0 {
                            self.selected = 0;
                        } else {
                            event_loop.exit();
                        }
                    }
                    Key::Character("1") => self.toggle_box(1),
                    Key::Character("2") => self.toggle_box(2),
                    Key::Character("3") => self.toggle_box(3),
                    Key::Character("4") => self.toggle_box(4),
                    Key::Character("d") => self.show_disks = !self.show_disks,
                    Key::Character("b") => self.stats.cycle_iface(-1),
                    Key::Character("n") => self.stats.cycle_iface(1),
                    Key::Character("a") => self.net_auto = !self.net_auto,
                    Key::Character("y") => self.net_sync = !self.net_sync,
                    Key::Character("z") => self.stats.toggle_net_zero(),
                    Key::Character("f") | Key::Character("/") => {
                        self.old_filter = self.filter.clone();
                        self.filtering = true;
                    }
                    Key::Named(NamedKey::Delete) => {
                        if !self.filter.is_empty() {
                            self.filter.clear();
                            self.selected = 0;
                            self.scroll = 0;
                            self.stats.refresh(self.sort, self.reverse, self.per_core, &self.filter);
                        }
                    }
                    Key::Named(NamedKey::ArrowDown) | Key::Character("j") => {
                        if max_p > 0 {
                            self.selected = (self.selected + 1).min(max_p);
                        }
                    }
                    Key::Named(NamedKey::ArrowUp) => {
                        self.selected = self.selected.saturating_sub(1);
                    }
                    Key::Named(NamedKey::PageDown) => {
                        if max_p > 0 {
                            self.selected = (self.selected + 12).min(max_p);
                        }
                    }
                    Key::Named(NamedKey::PageUp) => {
                        self.selected = self.selected.saturating_sub(12);
                    }
                    Key::Named(NamedKey::Home) => {
                        self.scroll = 0;
                        if self.selected > 0 {
                            self.selected = 1;
                        }
                    }
                    Key::Named(NamedKey::End) => {
                        if max_p > 0 {
                            self.selected = max_p;
                        }
                    }
                    Key::Named(NamedKey::ArrowRight) => {
                        self.sort = self.sort.next();
                        self.stats.resort(self.sort, self.reverse);
                    }
                    Key::Named(NamedKey::ArrowLeft) => {
                        self.sort = self.sort.prev();
                        self.stats.resort(self.sort, self.reverse);
                    }
                    Key::Character("r") => {
                        self.reverse = !self.reverse;
                        self.stats.resort(self.sort, self.reverse);
                    }
                    Key::Character("c") => {
                        self.per_core = !self.per_core;
                        self.stats.refresh(self.sort, self.reverse, self.per_core, &self.filter);
                    }
                    Key::Character("u") | Key::Named(NamedKey::Space) => {
                        self.paused = !self.paused;
                    }
                    Key::Character("t") => {
                        if self.selected > 0 {
                            if let Some(p) = self.stats.procs.get(self.selected - 1) {
                                let pid = p.pid;
                                let name = p.name.clone();
                                send_signal(pid, libc::SIGTERM);
                                self.set_status(format!("SIGTERM -> {} ({})", pid, name));
                            }
                        }
                    }
                    Key::Character("k") | Key::Character("K") => {
                        if self.selected > 0 {
                            if let Some(p) = self.stats.procs.get(self.selected - 1) {
                                let pid = p.pid;
                                let name = p.name.clone();
                                send_signal(pid, libc::SIGKILL);
                                self.set_status(format!("SIGKILL -> {} ({})", pid, name));
                            }
                        }
                    }
                    Key::Character("+") | Key::Character("=") => {
                        self.interval_ms = (self.interval_ms + 100).min(10_000);
                    }
                    Key::Character("-") => {
                        self.interval_ms = self.interval_ms.saturating_sub(100).max(200);
                    }
                    _ => return,
                }
                self.redraw();
            }
            WindowEvent::RedrawRequested => {
                let now = Instant::now();
                if matches!(&self.status_msg, Some((_, exp)) if *exp <= now) {
                    self.status_msg = None;
                }
                let selected = self.selected.min(self.stats.procs.len());
                let active_msg = self.status_msg.as_ref().map(|(m, _)| m.as_str());

                if let (Some(win), Some(surf)) = (&self.window, &mut self.surface) {
                    let size = win.inner_size();
                    if let (Some(w), Some(h)) =
                        (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
                    {
                        if self.last_size != (size.width, size.height) {
                            let _ = surf.resize(w, h);
                            self.last_size = (size.width, size.height);
                        }
                        if let Ok(mut buf) = surf.buffer_mut() {
                            let ui = draw::UiState {
                                show_cpu: self.show_cpu,
                                show_mem: self.show_mem,
                                show_net: self.show_net,
                                show_proc: self.show_proc,
                                show_disks: self.show_disks,
                                net_auto: self.net_auto,
                                net_sync: self.net_sync,
                                sort: self.sort,
                                reverse: self.reverse,
                                per_core: self.per_core,
                                paused: self.paused,
                                filtering: self.filtering,
                                filter: &self.filter,
                                selected,
                                interval_ms: self.interval_ms,
                                status_msg: active_msg,
                            };
                            draw::render(
                                &mut buf,
                                size.width as usize,
                                size.height as usize,
                                &self.stats,
                                &self.grads,
                                &ui,
                                &mut self.scroll,
                            );
                            let _ = buf.present();
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let mut need_redraw = false;

        if now >= self.next_tick {
            if !self.paused {
                self.stats
                    .refresh(self.sort, self.reverse, self.per_core, &self.filter);
                if self.selected > self.stats.procs.len() {
                    self.selected = self.stats.procs.len();
                }
            }
            self.next_tick = now + Duration::from_millis(self.interval_ms);
            need_redraw = true;
        }

        if now >= self.next_clock {
            self.stats.update_clock_only();
            self.next_clock = now + Duration::from_secs(1);
            need_redraw = true;
        }

        if need_redraw {
            self.redraw();
        }
        event_loop.set_control_flow(ControlFlow::WaitUntil(self.next_tick.min(self.next_clock)));
    }
}

fn main() {
    let force_fb = std::env::args().any(|a| a == "--fb");
    let has_display = std::env::var_os("WAYLAND_DISPLAY").is_some()
        || std::env::var_os("DISPLAY").is_some();

    if force_fb || !has_display {
        if let Err(e) = fb::run(force_fb) {
            eprintln!("rtop: {}", e);
            std::process::exit(1);
        }
        return;
    }

    let event_loop = EventLoop::new().expect("Event loop baslatilamadi");
    let mut app = App::new();
    event_loop.run_app(&mut app).expect("Uygulama hatasi");
}
