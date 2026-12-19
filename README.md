# rtop

A lightweight, terminal-free Linux system monitor written in Rust, inspired by [btop++](https://github.com/aristocratos/btop).

Unlike terminal-based monitors that inherit the memory overhead of a GPU-accelerated terminal emulator, `rtop` renders directly onto a software pixel buffer — **no OpenGL, Vulkan, GTK, or Qt runtime required**.

- **Desktop (Wayland / X11):** Standalone native window (`winit` + `softbuffer`), typically **~10–15 MiB** RAM.
- **Pure TTY (DRM/KMS & `/dev/fb0`):** Direct full-screen pixel rendering onto Linux DRM/KMS dumb buffers (`/dev/dri/card*`) with legacy `/dev/fb0` fallback, typically **~8–10 MiB** RAM — no display server or terminal emulator needed.

## Features

- **Dual Graphical Backends:** Automatically uses a native Wayland/X11 window in desktop sessions and switches to direct DRM/KMS (or `/dev/fb0`) pixel output on a Linux TTY (forceable with `--fb`).
- **Ultra-Light & Self-Contained:** Direct `/proc` and `/sys` readers, custom cell-grid software renderer, and embedded bitmap monospace font.
- **CPU Panel:** Mirrored upper/lower 2x4 Braille usage graph, per-core mini sparklines, CPU temperature & frequency, load average, uptime, live clock, and battery status/wattage.
- **Memory & Disks Panel:** Live Braille history graphs for `Used`, `Available`, `Cached`, and `Free` memory alongside mounted filesystem (`root`, `home`, `boot`, `efi`) and `swap` meters.
- **Network Panel:** Mirrored auto-scaling download/upload Braille graphs, IPv4 display, live/top/total throughput counters, and interface switching.
- **Process Panel:** Live filtering, multi-column sorting, per-core CPU mode, distance-faded process rows, mini per-process CPU graphs, list pause, and direct `SIGTERM`/`SIGKILL` controls.

## Requirements

- Linux (`/proc` and `/sys` filesystems)
- Wayland/X11 display server **or** a Linux virtual console with DRM/KMS (`/dev/dri/card*`) or `/dev/fb0`
- Rust toolchain (`rustc`, `cargo`) and a C linker (`gcc`)

On Fedora:
```bash
sudo dnf install -y rust cargo gcc
```

## Build & Install

```bash
git clone https://github.com/ahmetefendi09/rtop.git
cd rtop
cargo build --release
```

Install user-wide:
```bash
install -Dm755 target/release/rtop ~/.local/bin/rtop
```

Example Hyprland keybind (`~/.config/hypr/hyprland.conf`):
```ini
bind = $mainMod, M, exec, ~/.local/bin/rtop
```

## Running on a Pure TTY (No Display Server)

1. Add your user to the `video` and `render` groups (then log out/in on the TTY):
```bash
sudo usermod -aG video,render "$USER"
```

2. Switch to a classic kernel virtual console (`getty`) and run `rtop`.
   - If your distribution uses `kmscon` on default TTYs (e.g., Fedora 45), `kmscon` holds DRM master access; enable a standard `getty` on a spare TTY (such as `tty5`):
```bash
sudo systemctl mask kmsconvt@tty5
sudo systemctl enable --now getty@tty5
```
   - Press `Ctrl+Alt+F5`, log in, and run `rtop` (or `rtop --fb` to force direct framebuffer/DRM mode).

## Keybindings

| Key | Action |
| :--- | :--- |
| `1` / `2` / `3` / `4` | Toggle `cpu`, `mem`, `net`, and `proc` panels |
| `d` | Toggle `disks` split view inside the `mem` panel |
| `f` or `/` | Filter processes (`Enter` confirm, `Esc` cancel, `Delete` clear) |
| `Up` / `Down` / `j` | Select process (also supports `PgUp`, `PgDn`, `Home`, `End`, mouse wheel) |
| `Left` / `Right` | Cycle process sort column (`pid`, `program`, `arguments`, `threads`, `user`, `memory`, `cpu lazy`) |
| `r` | Reverse process sort order |
| `c` | Toggle per-core CPU% in process list |
| `u` or `Space` | Pause / resume process list |
| `t` | Send `SIGTERM` to selected process |
| `k` / `K` | Send `SIGKILL` to selected process |
| `b` / `n` | Switch previous / next network interface |
| `a` / `y` / `z` | Toggle network auto-scale / sync scale / reset totals |
| `+` / `-` | Increase / decrease refresh interval (`100ms` steps) |
| `Esc` / `q` | Clear process selection / quit |

## License & Acknowledgments

Licensed under the [Apache License 2.0](LICENSE).

Visual layout proportions, default color palette, gradient interpolation, and 2x4 Braille graph design are inspired by and adapted from [aristocratos/btop](https://github.com/aristocratos/btop) (Apache-2.0, Copyright 2021 Aristocratos). See [NOTICE](NOTICE) for details.
