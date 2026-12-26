use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};

pub fn fmt_bytes(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];
    let mut v = bytes as f64;
    let mut unit = 0;
    while v >= 1024.0 && unit < UNITS.len() - 1 {
        v /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{v:.1} {}", UNITS[unit])
    }
}

pub fn fmt_bps(bps: f64) -> String {
    format!("{}/s", fmt_bytes(bps as u64))
}

pub fn fmt_pct(pct: Option<f64>) -> String {
    match pct {
        Some(v) => format!("{v:>5.1}%"),
        None => "  n/a".into(),
    }
}

pub fn fmt_temp(temp: Option<f64>) -> String {
    match temp {
        Some(v) => format!("{v:>5.1}°C"),
        None => "  n/a".into(),
    }
}

/// Compact horizontal bar, e.g. `██████░░░░░░ 42.0%`.
pub fn bar(pct: Option<f64>, width: usize) -> Vec<Span<'static>> {
    let width = width.max(4);
    let pct = pct.unwrap_or(0.0).clamp(0.0, 100.0);
    let filled = ((pct / 100.0) * width as f64).round() as usize;
    let filled = filled.min(width);
    let color = super::theme::pct_color(pct);
    vec![
        Span::styled("█".repeat(filled), Style::default().fg(color)),
        Span::styled(
            "░".repeat(width - filled),
            Style::default().fg(Color::DarkGray),
        ),
        Span::raw(format!(" {}", fmt_pct(Some(pct)))),
    ]
}

pub fn title(text: &str) -> Line<'static> {
    Line::from(vec![
        Span::styled(
            text.to_string(),
            Style::default().fg(super::theme::accent()),
        ),
        Span::styled(" ", Style::default()),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_bytes_and_bps() {
        assert_eq!(fmt_bytes(512), "512 B");
        assert_eq!(fmt_bytes(1024), "1.0 KiB");
        assert_eq!(fmt_bytes(1_500_000_000), "1.4 GiB");
        assert!(fmt_bps(2048.0).ends_with("/s"));
    }

    #[test]
    fn bar_width_and_missing() {
        let spans = bar(Some(50.0), 10);
        let text: String = spans.iter().map(|s| s.content.as_ref()).collect();
        assert!(text.contains("█████░░░░░"));
        let text: String = bar(None, 10).iter().map(|s| s.content.as_ref()).collect();
        assert!(text.contains("░░░░░░░░░░"));
    }
}
