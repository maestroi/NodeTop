use crate::cli::Args;
use crate::config::Config;
use crate::metrics::collector::Collector;
use crate::metrics::process::SortKey;
use std::io::Write;
use std::time::Duration;

pub fn run(args: &Args, cfg: &Config) {
    let mut collector = Collector::new(cfg, args.no_gpu);
    let interval = Duration::from_millis(
        args.interval_ms
            .unwrap_or(cfg.hardware_interval_ms)
            .max(100),
    );
    // Warm-up pass so the first emitted CPU% has a real delta.
    let _ = collector.collect(SortKey::Cpu, cfg.max_processes, true);
    std::thread::sleep(Duration::from_millis(100));
    let snap = collector.collect(SortKey::Cpu, cfg.max_processes, true);
    println!(
        "{}",
        serde_json::to_string_pretty(&snap).unwrap_or_else(|_| "{}".into())
    );
    let mut out = std::io::stdout();
    let _ = out.flush();
    if args.watch {
        loop {
            std::thread::sleep(interval);
            let snap = collector.collect(SortKey::Cpu, cfg.max_processes, true);
            println!(
                "{}",
                serde_json::to_string(&snap).unwrap_or_else(|_| "{}".into())
            );
            let _ = out.flush();
        }
    }
}
