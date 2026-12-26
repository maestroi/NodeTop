# NodeTop

A lightweight, single-screen Linux system monitor. Fewer things than btop,
but those things done well: stable layout, accurate hardware metrics, and
no simulated data — every value comes from procfs, sysfs, or NVML.

## Features

- System overview: hostname, OS/kernel, uptime, load, CPU model and core counts.
- CPU utilisation (smoothed over a rolling window), frequency, package
  temperature, RAPL power where supported; optional per-core bars.
- Memory with *available*-based "used" so page cache is not shown as used.
- NVIDIA GPUs via NVML (runtime-loaded — no driver needed to build or run)
  and AMD GPUs via amdgpu sysfs (no ROCm needed). Per-process VRAM from
  NVML compute processes.
- Thermals and fans from hwmon (CPU, CCDs, NVMe, motherboard), with
  configurable warning/critical thresholds.
- Storage: filesystem capacity via `statvfs`, block-device throughput via
  `/sys/block/*/stat`, NVMe temperature. Pseudo/overlay filesystems hidden
  by default.
- Network: throughput from `/proc/net/dev`, link speed/state from sysfs.
  Loopback, container and bond-slave interfaces hidden by default.
- Top-N processes (default 5), ranked on a slower interval than hardware,
  smoothed CPU%, deterministic PID tie-breaking.

## Keys

| Key | Action |
| --- | --- |
| `q` | quit |
| `s` | cycle process sorting (cpu / memory / gpu / vram) |
| `r` | refresh immediately |
| `p` / `g` / `t` | toggle processes / GPU / thermals |
| `h` | help |
| `Space` | pause / resume |

## Usage

```text
nodetop
nodetop --json              # one structured snapshot, then exit
nodetop --watch --json      # JSON lines every --interval ms
nodetop --interval 2000
nodetop --no-gpu
nodetop --compact
nodetop --config /path/to/config.toml
nodetop --version
nodetop --help
```

JSON mode shares the TUI's collectors. `schema_version` is `1`; unavailable
metrics are `null`, never a fake `0`.

## Configuration

`~/.config/nodetop/config.toml` — see [`config.example.toml`](config.example.toml).
NodeTop works without a config file; a missing or invalid file falls back to
defaults (invalid files print a warning to stderr first).

## Installation

```sh
cargo install --path .
# or
cargo build --release   # target/release/nodetop
```

The NVIDIA provider is a Cargo feature (`nvidia`, on by default). Build
without it: `cargo build --release --no-default-features`.

## Hardware compatibility

| Hardware | Status |
| --- | --- |
| AMD Ryzen 9 7950X (k10temp CCDs, RAPL n/a) | Tested |
| NVIDIA GeForce RTX 4090 (driver 580.x, NVML) | Tested |
| AMD Radeon RX 7900 XTX / other amdgpu sysfs | Implemented, **not** tested on physical hardware |
| No GPU / integrated-only | Supported — GPU section reports "No GPU detected" |

Missing drivers, sensors or permissions never crash NodeTop; the affected
metric is shown as `n/a` / `null`.

## Performance (measured)

On a Ryzen 9 7950X / Ubuntu 24.04-class host, release build:

- Startup (`--json`, includes a 100 ms warm-up so CPU% has a real delta):
  **0.23 s** wall clock, **3 MiB** peak RSS.
- `--json --watch` at a 1 s interval: **~1.0%** of one logical core,
  **~27 MiB** RSS (process scans dominate; the default 2 s hardware /
  5 s process intervals are cheaper). Targets in the brief were <1% CPU
  and <30 MiB — met for memory, approximately met for CPU at the faster
  1 s interval.

## Development

```sh
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
```

Tests cover procfs/sysfs parsers, rate calculations and counter resets,
config validation, JSON serialisation, and `TestBackend` rendering at
80×24 and 160×48. No test requires a GPU or root.

## License

MIT — see [LICENSE](LICENSE).
