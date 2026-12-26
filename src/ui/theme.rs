use ratatui::style::Color;

/// Health colour for a percentage (green/yellow/red).
pub fn pct_color(pct: f64) -> Color {
    if pct >= 90.0 {
        Color::Red
    } else if pct >= 70.0 {
        Color::Yellow
    } else {
        Color::Green
    }
}

/// Health colour for a temperature against configured thresholds.
pub fn temp_color(temp_c: f64, warn: f64, crit: f64) -> Color {
    if temp_c >= crit {
        Color::Red
    } else if temp_c >= warn {
        Color::Yellow
    } else {
        Color::Green
    }
}
pub fn accent() -> Color {
    Color::Cyan
}
