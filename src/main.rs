mod app;
mod cli;
mod config;
mod metrics;
mod output;
mod ui;

fn main() {
    let args = match cli::parse(std::env::args()) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("nodetop: {e}\n{}", cli::help_text());
            std::process::exit(2);
        }
    };
    if args.version {
        println!("nodetop {}", cli::VERSION);
        return;
    }
    if args.help {
        print!("{}", cli::help_text());
        return;
    }
    let (cfg, warning) = config::Config::load(args.config.as_deref());
    if let Some(w) = warning {
        eprintln!("nodetop: {w}");
    }
    if args.json {
        output::json::run(&args, &cfg);
        return;
    }
    if let Err(e) = app::run(&args, &cfg) {
        eprintln!("nodetop: {e}");
        std::process::exit(1);
    }
}
