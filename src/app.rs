use crate::cli::Args;
use crate::config::Config;
use crate::metrics::collector::Collector;
use crate::ui::{draw, ViewState};
use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use crossterm::terminal::{disable_raw_mode, enable_raw_mode};
use crossterm::ExecutableCommand;
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use std::io::stdout;
use std::time::{Duration, Instant};

/// Restores the terminal on drop, including after panics that unwind.
struct TerminalGuard;
impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = stdout().execute(crossterm::terminal::LeaveAlternateScreen);
    }
}

pub fn run(args: &Args, cfg: &Config) -> std::io::Result<()> {
    enable_raw_mode()?;
    stdout().execute(crossterm::terminal::EnterAlternateScreen)?;
    let _guard = TerminalGuard;
    let backend = CrosstermBackend::new(stdout());
    let mut terminal = Terminal::new(backend)?;
    let mut collector = Collector::new(cfg, args.no_gpu);

    let mut state = ViewState {
        compact: args.compact,
        per_core: cfg.per_core_cpu,
        sections: cfg.sections.clone(),
        warn_c: cfg.thresholds.warning_c,
        crit_c: cfg.thresholds.critical_c,
        theme: crate::ui::theme::Theme {
            mono: matches!(cfg.theme.as_str(), "mono" | "monochrome"),
        },
        ..Default::default()
    };

    // Warm-up pass so the first frame has a real CPU% delta.
    let _ = collector.collect(state.sort, cfg.max_processes, true);
    std::thread::sleep(Duration::from_millis(100));
    let mut snap = collector.collect(state.sort, cfg.max_processes, true);
    state.refresh_process_rows(&collector.last_processes(), cfg.max_processes);
    let mut last_process = Instant::now();

    let hw_interval = Duration::from_millis(
        args.interval_ms
            .unwrap_or(cfg.hardware_interval_ms)
            .max(100),
    );
    let proc_interval = Duration::from_millis(cfg.process_interval_ms.max(100));

    loop {
        terminal.draw(|frame| draw(frame, &snap, &state))?;
        if event::poll(hw_interval)? {
            if let Event::Key(key) = event::read()? {
                if key.kind == KeyEventKind::Press {
                    if on_key(&mut state, key.code) {
                        break;
                    }
                    match key.code {
                        KeyCode::Char('s') if !state.help => {
                            state.sort = state.sort.next();
                            snap = collector.collect(state.sort, cfg.max_processes, true);
                            state.refresh_process_rows(
                                &collector.last_processes(),
                                cfg.max_processes,
                            );
                            last_process = Instant::now();
                        }
                        KeyCode::Char('r') if !state.help => {
                            snap = collector.collect(state.sort, cfg.max_processes, true);
                            state.refresh_process_rows(
                                &collector.last_processes(),
                                cfg.max_processes,
                            );
                            last_process = Instant::now();
                        }
                        _ => {}
                    }
                }
            }
        } else if !state.paused {
            // Hardware refreshes every tick; the process ranking only
            // re-runs on its own (slower) interval, reusing last ranking.
            let refresh_processes = last_process.elapsed() >= proc_interval;
            snap = collector.collect(state.sort, cfg.max_processes, refresh_processes);
            if refresh_processes {
                state.refresh_process_rows(&collector.last_processes(), cfg.max_processes);
                last_process = Instant::now();
            }
        }
    }
    Ok(())
}

/// Handles view-only keys. Returns `true` when the app should quit.
/// (`s` and `r` need the collector, so the loop handles those itself.)
fn on_key(state: &mut ViewState, code: KeyCode) -> bool {
    match code {
        KeyCode::Char('q') | KeyCode::Esc if !state.help => return true,
        KeyCode::Char('h') => state.help = !state.help,
        KeyCode::Esc => state.help = false,
        KeyCode::Char('d') if !state.help => state.details = !state.details,
        KeyCode::Char('p') if !state.help && state.details => {
            state.process_grouped = !state.process_grouped
        }
        KeyCode::Char(' ') if !state.help => state.paused = !state.paused,
        _ => {}
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::process::SortKey;

    #[test]
    fn sort_cycles() {
        assert_eq!(SortKey::Cpu.next(), SortKey::Memory);
        assert_eq!(SortKey::Vram.next(), SortKey::Cpu);
        assert_eq!(ViewState::default().sort, SortKey::Cpu);
    }

    #[test]
    fn key_toggles() {
        let mut state = ViewState::default();
        assert!(!on_key(&mut state, KeyCode::Char('d')));
        assert!(state.details);
        assert!(!on_key(&mut state, KeyCode::Char('p')));
        assert!(state.process_grouped);
        assert!(!on_key(&mut state, KeyCode::Char(' ')));
        assert!(state.paused);
        assert!(on_key(&mut state, KeyCode::Char('q')));
        // `p` does nothing outside the details view.
        let mut overview = ViewState::default();
        assert!(!on_key(&mut overview, KeyCode::Char('p')));
        assert!(!overview.process_grouped);
    }
}
