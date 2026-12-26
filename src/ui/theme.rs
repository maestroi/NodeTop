use ratatui::style::{Color, Modifier, Style};

/// Muted, professional palette. In mono mode every colour collapses to
/// the terminal default and warnings are carried by text and bold alone.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Theme {
    pub mono: bool,
}

/// Which resource a bar belongs to; picks its normal colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resource {
    Cpu,
    Ram,
    Gpu,
    Vram,
    Disk,
    Neutral,
}

impl Theme {
    fn rgb(self, color: Color) -> Color {
        if self.mono {
            Color::Reset
        } else {
            color
        }
    }

    /// Primary text: readable light foreground.
    pub fn muted(self) -> Color {
        self.rgb(Color::Rgb(220, 220, 220))
    }

    /// Secondary text: grey with enough contrast for labels and headers.
    pub fn dim(self) -> Color {
        self.rgb(Color::Rgb(150, 150, 150))
    }

    pub fn warm(self) -> Color {
        self.rgb(Color::Rgb(210, 160, 80))
    }

    pub fn critical(self) -> Color {
        self.rgb(Color::Rgb(205, 90, 90))
    }

    /// Section heading: muted teal, bold for a little weight only.
    pub fn heading_style(self) -> Style {
        Style::default()
            .fg(self.rgb(Color::Rgb(94, 158, 158)))
            .add_modifier(Modifier::BOLD)
    }

    /// Normal colour for a resource bar. High utilisation is work, not a
    /// warning — amber/red only when `trouble`/`critical` is set.
    pub fn resource_color(self, resource: Resource, trouble: bool, critical: bool) -> Color {
        if critical {
            return self.critical();
        }
        if trouble {
            return self.warm();
        }
        let color = match resource {
            Resource::Cpu => Color::Rgb(111, 162, 135), // muted green
            Resource::Ram => Color::Rgb(110, 140, 190), // muted blue
            Resource::Gpu => Color::Rgb(94, 158, 158),  // muted teal
            Resource::Vram => Color::Rgb(155, 130, 185), // muted purple
            Resource::Disk | Resource::Neutral => Color::Rgb(160, 160, 160),
        };
        self.rgb(color)
    }

    /// Track (unfilled) part of a bar.
    pub fn track(self) -> Color {
        self.dim()
    }
}

/// A temperature counts as trouble at or above the warning threshold.
pub fn is_trouble_temp(temp_c: f64, warn_c: f64) -> bool {
    temp_c >= warn_c
}

/// Memory/disk utilisation counts as trouble at or above 90%.
pub fn is_trouble_pct(pct: f64) -> bool {
    pct >= 90.0
}

/// At or above 95% a capacity problem is critical, not just a warning.
pub fn is_critical_pct(pct: f64) -> bool {
    pct >= 95.0
}
