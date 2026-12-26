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
| `d` | details view (temperatures, clocks, fans, network, disk speeds) |
| `p` | details only: grouped programs / individual processes |
| `s` | cycle process sorting (cpu / memory / gpu / vram) |
| `r` | refresh immediately |
| `h` | help |
| `Space` | pause / resume |

The default view is deliberately calm: a two-line header (hostname,
CPU/GPU models, uptime and a health summary — Healthy, a warning count,
or Critical), one-line aligned bars for CPU (with package temperature),
RAM, GPU, VRAM and the root filesystem, a load/GPU-power and
network/disk activity pair, and the five heaviest programs grouped by
name (with combined VRAM where available; unavailable shows a dash).
High GPU utilisation is expected work, not a warning; health reacts to
temperature and capacity pressure only, and a missing CPU temperature
reports "Health unknown" rather than pretending all is well. Colours
are muted and per-resource (green CPU, blue RAM, teal GPU, purple VRAM,
neutral disk); amber marks warnings and red only critical problems.
The overview caps at 72 columns and fits 80×24. Set `theme = "mono"`
in the config for a colour-free build (warnings are then carried by
text and bold alone).

The details view (`d`) keeps the same data as aligned tables — Storage,
Network (down interfaces hidden) and Top Processes — with meaningful
thermal labels (CPU package, CPU CCD 1/2, GPU core/hotspot, drive
model + controller). `p` switches the process table between grouped
programs and individual processes; CPU% is always % of one logical core.
At 80×24 the details view drops processes, storage and network first so
the hardware sections never clip.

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

One-liner — downloads the latest release, verifies its checksum, and
installs to `~/.local/bin`:

```sh
curl -fsSL https://raw.githubusercontent.com/maestroi/NodeTop/main/install.sh | bash
```

Or grab a tarball by hand from
[Releases](https://github.com/maestroi/NodeTop/releases/latest)
(x86_64 or aarch64), extract it, and copy `nodetop` to a directory on
your `PATH` (e.g. `~/.local/bin` or `/usr/local/bin`).

Not yet published to crates.io; to build from source instead:

```sh
cargo install --path .                                  # from a checkout
cargo install --git https://github.com/maestroi/NodeTop.git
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
  **0.24 s** wall clock, **22 MiB** peak RSS.
- TUI overview, release build: **~1%** of one logical core, **~24 MiB**
  RSS (sampled over the first seconds; process scans dominate).
- `--json --watch` at a 1 s interval: **~2.6%** of one logical core over
  a 6 s run, **~23 MiB** RSS. The default 2 s hardware / 5 s process
  intervals are cheaper.

## Development

```sh
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
```

Tests cover procfs/sysfs parsers, rate calculations and counter resets,
config validation, JSON serialisation, and `TestBackend` rendering of
both views at 80×24, 100×30, 120×40, 160×48 and 200×60. No test
requires a GPU or root.

## License

MIT — see [LICENSE](LICENSE).
