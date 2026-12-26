# NodeTop — Implementation Plan

## Status
- [x] Milestone 1: Project, architecture, CI
- [x] Milestone 2: System, CPU, memory collectors
- [x] Milestone 3: Initial dashboard
- [x] Milestone 4: Thermal and storage metrics
- [x] Milestone 5: Network monitoring
- [x] Milestone 6: Stable top-five process overview
- [x] Milestone 7: NVIDIA GPU support (nvml-wrapper, runtime dlopen)
- [x] Milestone 8: AMD GPU support (sysfs/amdgpu, no ROCm required)
- [x] Milestone 9: Configuration, JSON output, keyboard controls
- [x] Milestone 10: Performance measurement, testing, UI polish, docs

## Decisions (made autonomously, per brief)
- **Collectors read procfs/sysfs directly** (no `sysinfo`): `sysinfo` gives no
  CPU temp/power, GPU, per-sensor thermals or statvfs detail, and its API
  churns. Direct reads are testable with fixtures and cheaper.
- **No async runtime, no clap, no chrono**: hand-rolled CLI parsing, epoch
  timestamps. Deps: `ratatui`, `crossterm`, `serde`, `serde_json`, `toml`,
  `libc` (statvfs only), `nvml-wrapper` (default feature `nvidia`).
  NVIDIA driver library is loaded at runtime by nvml-wrapper — the app builds
  and starts without any GPU driver installed.
- **Snapshot-first architecture**: collectors produce one `MetricsSnapshot`
  (serde, `Option` = unavailable, never a fake `0`). TUI and JSON consume it.
- **Rates** use monotonic `Instant` deltas; counter resets yield `None`, not
  a spike. Process ranking refreshes less often than hardware; CPU% is
  smoothed over a rolling window; ties break by PID.
- **Memory "used" = total − available** so page cache is not shown as used.
- **GPU providers behind a small trait**, collected independently; failures
  never propagate into the dashboard.
- **Config** defaults to the brief's values; missing/invalid file falls back
  to defaults with a stderr warning (TUI) or JSON still emitted.
- Tested hardware (this machine): AMD Ryzen 9 7950X, NVIDIA RTX 4090
  (driver 580.x), Linux Mint 22.3 / kernel 6.8. AMD sysfs paths are
  implemented from documented amdgpu sysfs, untested on physical hardware —
  flagged in README. No GPU = sections hidden, never an error.

## Layout
```
src/main.rs  cli.rs  config.rs  app.rs
src/metrics/{mod,snapshot,system,cpu,memory,temperature,storage,network,process}.rs
src/metrics/gpu/{mod,nvidia,amd}.rs
src/ui/{mod,layout,theme,widgets}.rs
src/output/json.rs
tests/  (fixture-driven integration tests)
.github/workflows/ci.yml
```

## Verification per milestone
`cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`,
plus a JSON smoke run on the host (`--json`, `--watch --json`) and a
`TestBackend` render test at 80x24 and 160x48.
