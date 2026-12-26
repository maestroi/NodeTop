use std::path::PathBuf;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Default)]
pub struct Args {
    pub json: bool,
    pub watch: bool,
    pub interval_ms: Option<u64>,
    pub no_gpu: bool,
    pub compact: bool,
    pub config: Option<PathBuf>,
    pub version: bool,
    pub help: bool,
}

pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Args, String> {
    let mut a = Args::default();
    let mut it = args.into_iter().skip(1); // program name
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--json" => a.json = true,
            "--watch" => a.watch = true,
            "--no-gpu" => a.no_gpu = true,
            "--compact" => a.compact = true,
            "--version" | "-V" => a.version = true,
            "--help" | "-h" => a.help = true,
            "--interval" => {
                let v = it.next().ok_or("--interval requires a value in ms")?;
                a.interval_ms = Some(
                    v.parse()
                        .map_err(|_| "--interval must be a number of milliseconds")?,
                );
                if a.interval_ms.unwrap_or(0) == 0 {
                    return Err("--interval must be > 0".to_string());
                }
            }
            "--config" => {
                let v = it.next().ok_or("--config requires a path")?;
                a.config = Some(PathBuf::from(v));
            }
            other if other.starts_with("--interval=") => {
                a.interval_ms = Some(
                    other["--interval=".len()..]
                        .parse()
                        .map_err(|_| "--interval must be a number of milliseconds")?,
                );
            }
            other if other.starts_with("--config=") => {
                a.config = Some(PathBuf::from(&other["--config=".len()..]));
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    Ok(a)
}

pub fn help_text() -> &'static str {
    "nodetop — lightweight Linux system monitor\n\
     \n\
     Usage: nodetop [--json] [--watch] [--interval MS] [--no-gpu] [--compact] [--config PATH]\n\
     \n\
     Options:\n\
       --json           Print one JSON snapshot and exit (with --watch: JSON lines)\n\
       --watch          In --json mode, repeat snapshots every --interval ms\n\
       --interval MS    Hardware refresh interval in milliseconds\n\
       --no-gpu         Disable GPU monitoring\n\
       --compact        Compact TUI layout (hide thermals/storage detail)\n\
       --config PATH    Config file (default ~/.config/nodetop/config.toml)\n\
       --version        Print version\n\
       --help           Print this help\n\
     \n\
     Keys: q quit, s sort, r refresh, p processes, g gpu, t thermals, h help, Space pause\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(v: &[&str]) -> Vec<String> {
        std::iter::once("nodetop".to_string())
            .chain(v.iter().map(|s| s.to_string()))
            .collect()
    }

    #[test]
    fn parses_flags() {
        let a = parse(argv(&[
            "--json",
            "--watch",
            "--interval",
            "500",
            "--no-gpu",
            "--compact",
        ]))
        .unwrap();
        assert!(a.json && a.watch && a.no_gpu && a.compact);
        assert_eq!(a.interval_ms, Some(500));
    }

    #[test]
    fn rejects_unknown_and_bad_interval() {
        assert!(parse(argv(&["--nope"])).is_err());
        assert!(parse(argv(&["--interval", "0"])).is_err());
        assert!(parse(argv(&["--interval", "x"])).is_err());
        assert!(parse(argv(&["--interval"])).is_err());
    }
}
