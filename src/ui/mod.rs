pub mod layout;
pub mod theme;
pub mod widgets;

use crate::config::Sections;
use crate::metrics::process::{group_processes, stabilize_groups, GroupedProcess, SortKey};
use crate::metrics::snapshot::MetricsSnapshot;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Cell, Clear, Paragraph, Row, Table};
use ratatui::Frame;

use widgets::*;

fn pct_of(used: Option<u64>, total: Option<u64>) -> Option<f64> {
    match (used, total) {
        (Some(u), Some(t)) if t > 0 => Some(u as f64 / t as f64 * 100.0),
        _ => None,
    }
}

#[derive(Debug, Clone)]
pub struct ViewState {
    pub paused: bool,
    pub sort: SortKey,
    pub help: bool,
    pub details: bool,
    pub compact: bool,
    pub per_core: bool,
    pub sections: Sections,
    pub warn_c: f64,
    pub crit_c: f64,
    pub theme: theme::Theme,
    pub process_grouped: bool,
    /// Stable, grouped Programs rows (refreshed by the app, not by draw).
    pub process_rows: Vec<GroupedProcess>,
}

impl Default for ViewState {
    fn default() -> Self {
        Self {
            paused: false,
            sort: SortKey::Cpu,
            help: false,
            details: false,
            compact: false,
            per_core: false,
            sections: Sections::default(),
            warn_c: 80.0,
            crit_c: 90.0,
            theme: theme::Theme::default(),
            process_grouped: false,
            process_rows: Vec::new(),
        }
    }
}

impl ViewState {
    /// Recompute the Programs rows from the collector's full process list,
    /// keeping the previous order unless a difference is clear.
    pub fn refresh_process_rows(
        &mut self,
        procs: &[crate::metrics::snapshot::ProcessInfo],
        max: usize,
    ) {
        let desired = group_processes(procs, self.sort, max);
        self.process_rows = stabilize_groups(&self.process_rows, desired, self.sort);
    }
}

/// Health summary: utilization is not a problem. Only temperatures,
/// capacity pressure and missing readings count, and VRAM alone is
/// informational unless memory is also under pressure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HealthLevel {
    Healthy,
    Warning,
    Critical,
    Unknown,
}

#[derive(Debug, Clone)]
pub struct Health {
    pub level: HealthLevel,
    /// Short explanations, one per warning, for the line under the header.
    pub warnings: Vec<String>,
}

pub fn assess_health(snap: &MetricsSnapshot, warn_c: f64, crit_c: f64) -> Health {
    let mut warnings: Vec<String> = Vec::new();
    let mut critical = false;
    let mut unknown = false;

    // Hottest reading per source group: CPU, GPU, storage.
    let mut hottest: std::collections::HashMap<&'static str, (String, f64)> =
        std::collections::HashMap::new();
    let mut consider = |group: &'static str, label: String, temp: f64| {
        if hottest.get(group).map_or(true, |(_, best)| temp > *best) {
            hottest.insert(group, (label, temp));
        }
    };
    for s in &snap.thermals {
        let group = match s.kind.as_str() {
            "cpu" => "cpu",
            "gpu" => "gpu",
            "nvme" => "storage",
            _ => continue,
        };
        consider(group, s.label.clone(), s.temp_c);
    }
    for gpu in &snap.gpus {
        let label = gpu.model.clone().unwrap_or_else(|| "GPU".into());
        if let Some(t) = gpu.temp_c {
            consider("gpu", label.clone(), t);
        }
        if let Some(t) = gpu.hotspot_c {
            consider("gpu", format!("{label} hotspot"), t);
        }
        if let Some(t) = gpu.memory_temp_c {
            consider("gpu", format!("{label} memory"), t);
        }
    }
    let subject = |group: &str, label: &str| -> String {
        match group {
            "cpu" => "CPU".into(),
            "gpu" => "GPU".into(),
            "storage" => label.to_string(),
            _ => label.to_string(),
        }
    };
    for (group, (label, temp)) in &hottest {
        if *temp >= crit_c {
            critical = true;
            warnings.push(format!("{} too hot ({temp:.0}°C)", subject(group, label)));
        } else if *temp >= warn_c {
            warnings.push(format!(
                "{} getting warm ({temp:.0}°C)",
                subject(group, label)
            ));
        }
    }

    if let Some(pct) = pct_of(snap.memory.used_bytes, snap.memory.total_bytes) {
        if theme::is_critical_pct(pct) {
            critical = true;
            warnings.push(format!("Memory nearly full ({pct:.0}%)"));
        } else if theme::is_trouble_pct(pct) {
            warnings.push(format!("Memory nearly full ({pct:.0}%)"));
        }
    }
    if let Some(disk) = snap.storage.iter().max_by(|a, b| {
        a.usage_pct
            .partial_cmp(&b.usage_pct)
            .unwrap_or(std::cmp::Ordering::Equal)
    }) {
        if let Some(pct) = disk.usage_pct {
            if theme::is_critical_pct(pct) {
                critical = true;
                warnings.push(format!("{} nearly full ({pct:.0}%)", disk.mount_point));
            } else if theme::is_trouble_pct(pct) {
                warnings.push(format!("{} nearly full ({pct:.0}%)", disk.mount_point));
            }
        }
    }
    // VRAM is informational on its own: only a warning when memory is
    // also under pressure, or when VRAM is essentially exhausted.
    let mem_pct = pct_of(snap.memory.used_bytes, snap.memory.total_bytes);
    for gpu in &snap.gpus {
        if let Some(vram_pct) = pct_of(gpu.vram_used_bytes, gpu.vram_total_bytes) {
            let label = gpu.model.as_deref().unwrap_or("GPU");
            if vram_pct >= 95.0 || (vram_pct >= 90.0 && mem_pct.is_some_and(|m| m >= 80.0)) {
                warnings.push(format!("{label} VRAM nearly full ({vram_pct:.0}%)"));
            }
        }
    }

    // Missing CPU temperature must not read as healthy.
    let cpu_temp_known =
        snap.cpu.package_temp_c.is_some() || snap.thermals.iter().any(|s| s.kind == "cpu");
    if !cpu_temp_known {
        unknown = true;
        warnings.push("CPU temperature unavailable".into());
    }

    let level = if critical {
        HealthLevel::Critical
    } else if unknown && warnings.len() == 1 {
        // The only "warning" is the missing CPU temperature itself.
        HealthLevel::Unknown
    } else if warnings.is_empty() && !unknown {
        HealthLevel::Healthy
    } else {
        HealthLevel::Warning
    };
    Health { level, warnings }
}

pub fn draw(frame: &mut Frame, snap: &MetricsSnapshot, state: &ViewState) {
    let area = frame.area();
    if state.help {
        draw_help(frame, area);
    } else if state.details {
        draw_details(frame, snap, state);
    } else {
        draw_calm(frame, snap, state);
    }
}

// --- Overview -----------------------------------------------------------

/// Overview content never grows past this width, whatever the terminal.
const MAX_WIDTH: usize = 72;
const BAR_W: usize = 20;

fn draw_calm(frame: &mut Frame, snap: &MetricsSnapshot, state: &ViewState) {
    let area = Rect {
        width: frame.area().width.min(MAX_WIDTH as u16),
        ..frame.area()
    };
    let health = assess_health(snap, state.warn_c, state.crit_c);
    let theme = state.theme;

    // One 1-line block per resource; extra GPUs get their own pair of
    // lines only when the terminal is tall enough.
    let extra_gpus = snap.gpus.len().saturating_sub(1);
    let show_extra = extra_gpus == 0 || area.height as usize >= 20 + 2 * extra_gpus;
    let gpu_pairs = if snap.gpus.is_empty() {
        0
    } else if show_extra {
        snap.gpus.len()
    } else {
        1
    };
    let resources = 2 + gpu_pairs * 2 + 1; // CPU, RAM, GPU/VRAM pairs, Disk
    let mut constraints = vec![
        Constraint::Length(2), // header
        Constraint::Length(1), // warnings explanation (blank when healthy)
    ];
    for _ in 0..resources {
        constraints.push(Constraint::Length(1));
    }
    constraints.push(Constraint::Length(1)); // blank separator
    constraints.push(Constraint::Length(2)); // activity
    constraints.push(Constraint::Length(1)); // Programs title
    constraints.push(Constraint::Length(1)); // column names
    constraints.push(Constraint::Length(5)); // top 5 programs
    constraints.push(Constraint::Min(0)); // breathing room
    constraints.push(Constraint::Length(1)); // footer
    let chunks = Layout::vertical(constraints).split(area);
    let mut idx = 0;

    draw_overview_header(frame, chunks[idx], snap, &health, theme);
    idx += 1;
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            health.warnings.join(" · ").trim().to_string(),
            Style::default().fg(theme.dim()),
        ))),
        chunks[idx],
    );
    idx += 1;

    // CPU and RAM.
    draw_resource(
        frame,
        chunks[idx],
        "CPU",
        snap.cpu.utilization_pct,
        snap.cpu
            .package_temp_c
            .is_some_and(|t| theme::is_trouble_temp(t, state.warn_c)),
        snap.cpu.package_temp_c.is_some_and(|t| t >= state.crit_c),
        theme::Resource::Cpu,
        temp_detail(snap.cpu.package_temp_c),
        theme,
    );
    idx += 1;
    let mem_pct = pct_of(snap.memory.used_bytes, snap.memory.total_bytes);
    draw_resource(
        frame,
        chunks[idx],
        "RAM",
        mem_pct,
        theme::is_trouble_pct(mem_pct.unwrap_or(0.0)),
        theme::is_critical_pct(mem_pct.unwrap_or(0.0)),
        theme::Resource::Ram,
        pair_detail(snap.memory.used_bytes, snap.memory.total_bytes),
        theme,
    );
    idx += 1;

    // One GPU + VRAM pair per device (busiest first).
    let mut gpus: Vec<&crate::metrics::snapshot::GpuInfo> = snap.gpus.iter().collect();
    gpus.sort_by(|a, b| {
        b.utilization_pct
            .partial_cmp(&a.utilization_pct)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    for (n, g) in gpus.iter().take(gpu_pairs).enumerate() {
        let note = if n == 0 && !show_extra && gpus.len() > 1 {
            format!(" (+{} more)", gpus.len() - 1)
        } else {
            String::new()
        };
        draw_resource(
            frame,
            chunks[idx],
            "GPU",
            g.utilization_pct,
            g.temp_c
                .is_some_and(|t| theme::is_trouble_temp(t, state.warn_c)),
            g.temp_c.is_some_and(|t| t >= state.crit_c),
            theme::Resource::Gpu,
            format!("{}{}", temp_detail(g.temp_c), note),
            theme,
        );
        idx += 1;
        let vram_pct = pct_of(g.vram_used_bytes, g.vram_total_bytes);
        draw_resource(
            frame,
            chunks[idx],
            "VRAM",
            vram_pct,
            theme::is_trouble_pct(vram_pct.unwrap_or(0.0)),
            theme::is_critical_pct(vram_pct.unwrap_or(0.0)),
            theme::Resource::Vram,
            pair_detail(g.vram_used_bytes, g.vram_total_bytes),
            theme,
        );
        idx += 1;
    }

    // Root filesystem.
    let root = snap
        .storage
        .iter()
        .find(|s| s.mount_point == "/")
        .or_else(|| {
            snap.storage.iter().max_by(|a, b| {
                a.usage_pct
                    .partial_cmp(&b.usage_pct)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
        });
    match root {
        Some(d) => draw_resource(
            frame,
            chunks[idx],
            "Disk",
            d.usage_pct,
            theme::is_trouble_pct(d.usage_pct.unwrap_or(0.0)),
            theme::is_critical_pct(d.usage_pct.unwrap_or(0.0)),
            theme::Resource::Disk,
            pair_detail(d.used_bytes, d.total_bytes),
            theme,
        ),
        None => draw_resource(
            frame,
            chunks[idx],
            "Disk",
            None,
            false,
            false,
            theme::Resource::Disk,
            "—".into(),
            theme,
        ),
    }
    idx += 1;

    idx += 1; // blank separator
    frame.render_widget(draw_activity(snap, area.width, theme), chunks[idx]);
    idx += 1;

    let rows: Vec<GroupedProcess> = if state.process_rows.is_empty() {
        group_processes(&snap.processes, state.sort, 5)
    } else {
        state.process_rows.clone()
    };
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            "Top programs",
            theme.heading_style(),
        ))),
        chunks[idx],
    );
    idx += 1;
    let name_w = (area.width as usize).saturating_sub(41).clamp(12, 28);
    let header = format!(
        " {:<name_w$} {count:>5} {cpu:>6} {ram:>10} {vram:>10}",
        "Program",
        count = "Count",
        cpu = "CPU",
        ram = "RAM",
        vram = "VRAM",
        name_w = name_w,
    );
    frame.render_widget(
        Paragraph::new(Line::from(Span::styled(
            header,
            Style::default().fg(theme.dim()),
        ))),
        chunks[idx],
    );
    idx += 1;
    let mut lines = Vec::new();
    if rows.is_empty() {
        lines.push(Line::from(Span::styled(
            " No processes found",
            Style::default().fg(theme.dim()),
        )));
    }
    for row in &rows {
        lines.push(Line::from(Span::styled(
            format!(
                " {:<name_w$} {count:>5} {cpu:>6} {ram:>10} {vram:>10}",
                truncate(&row.name, name_w),
                count = row.count,
                cpu = format!("{:.1}%", row.cpu_pct),
                ram = fmt_bytes(row.memory_bytes),
                vram = row.vram_bytes.map(fmt_bytes).unwrap_or_else(|| "—".into()),
                name_w = name_w,
            ),
            Style::default().fg(theme.muted()),
        )));
    }
    frame.render_widget(Paragraph::new(lines), chunks[idx]);
    draw_footer(frame, chunks[chunks.len() - 1], state);
}

/// `74.6°C`, or a dash when the sensor is unavailable.
fn temp_detail(temp: Option<f64>) -> String {
    temp.map(|t| format!("{t:.1}°C"))
        .unwrap_or_else(|| "—".into())
}

/// `20.5 / 24.0 GiB`, or a dash when either side is unavailable.
fn pair_detail(used: Option<u64>, total: Option<u64>) -> String {
    match (used, total) {
        (Some(u), Some(t)) => format!("{} / {}", fmt_bytes(u), fmt_bytes(t)),
        _ => "—".into(),
    }
}

/// One overview resource line: label, bar, percentage, detail.
#[allow(clippy::too_many_arguments)]
fn draw_resource(
    frame: &mut Frame,
    area: Rect,
    label: &str,
    pct: Option<f64>,
    trouble: bool,
    critical: bool,
    resource: theme::Resource,
    detail: String,
    theme: theme::Theme,
) {
    let color = theme.resource_color(resource, trouble, critical);
    let line = Line::from(
        std::iter::once(Span::styled(
            format!(" {label:<4} "),
            Style::default().fg(theme.dim()),
        ))
        .chain(bar(pct, BAR_W, color, theme.track()))
        .chain(std::iter::once(Span::styled(
            format!("  {detail:>16}"),
            Style::default().fg(if trouble || critical {
                color
            } else {
                theme.dim()
            }),
        )))
        .collect::<Vec<_>>(),
    );
    frame.render_widget(Paragraph::new(line), area);
}

fn draw_overview_header(
    frame: &mut Frame,
    area: Rect,
    snap: &MetricsSnapshot,
    health: &Health,
    theme: theme::Theme,
) {
    let uptime = snap.system.uptime_secs.map(|s| {
        let (d, h, m) = (s / 86_400, (s % 86_400) / 3600, (s % 3600) / 60);
        if d > 0 {
            format!("{d}d {h}h {m}m")
        } else {
            format!("{h}h {m}m")
        }
    });
    let cpu_model = snap.cpu.model.as_deref().unwrap_or("unknown CPU");
    let gpu_model = snap
        .gpus
        .first()
        .and_then(|g| g.model.as_deref())
        .unwrap_or("no GPU");
    let health_text = match health.level {
        HealthLevel::Healthy => "Healthy",
        HealthLevel::Warning if health.warnings.len() == 1 => "1 warning",
        HealthLevel::Warning => "Warnings",
        HealthLevel::Critical => "Critical",
        HealthLevel::Unknown => "Health unknown",
    };
    let health_color = match health.level {
        HealthLevel::Healthy => theme.muted(),
        HealthLevel::Warning | HealthLevel::Unknown => theme.warm(),
        HealthLevel::Critical => theme.critical(),
    };
    let width = area.width as usize;
    let left = format!(
        "NodeTop  ·  {}",
        snap.system.hostname.as_deref().unwrap_or("unknown host")
    );
    let health_span = Span::styled(health_text.to_string(), Style::default().fg(health_color));
    let pad = width.saturating_sub(left.chars().count() + health_text.chars().count());
    let lines = vec![
        Line::from(vec![
            Span::styled("NodeTop", theme.heading_style()),
            Span::styled(
                format!(
                    "  ·  {}",
                    snap.system.hostname.as_deref().unwrap_or("unknown host")
                ),
                Style::default().fg(theme.dim()),
            ),
            Span::raw(" ".repeat(pad)),
            health_span,
        ]),
        Line::from(vec![
            Span::styled("CPU ", Style::default().fg(theme.dim())),
            Span::raw(truncate(cpu_model, 22)),
            Span::styled("  ·  GPU ", Style::default().fg(theme.dim())),
            Span::raw(truncate(gpu_model, 20)),
            Span::styled("  ·  Up ", Style::default().fg(theme.dim())),
            Span::raw(uptime.unwrap_or_else(|| "n/a".into())),
        ]),
    ];
    frame.render_widget(Paragraph::new(lines), area);
}

fn draw_activity(snap: &MetricsSnapshot, width: u16, theme: theme::Theme) -> Paragraph<'_> {
    let load = snap
        .system
        .load_average
        .map(|l| format!("{:.2} / {:.2} / {:.2}", l[0], l[1], l[2]))
        .unwrap_or_else(|| "n/a".into());
    let gpu_power = snap
        .gpus
        .first()
        .and_then(|g| g.power_w)
        .map(|w| format!("{w:.0} W"))
        .unwrap_or_else(|| "—".into());
    let rx: Option<f64> = snap
        .network
        .iter()
        .filter_map(|n| n.rx_bps)
        .reduce(|a, b| a + b);
    let tx: Option<f64> = snap
        .network
        .iter()
        .filter_map(|n| n.tx_bps)
        .reduce(|a, b| a + b);
    let first = Line::from(vec![
        Span::styled("Load  ", Style::default().fg(theme.dim())),
        Span::raw(load),
        Span::styled("     GPU Power  ", Style::default().fg(theme.dim())),
        Span::raw(gpu_power),
    ]);
    let mut spans = vec![
        Span::styled("Net   ↓ ", Style::default().fg(theme.dim())),
        Span::raw(rx.map(fmt_bps).unwrap_or_else(|| "—".into())),
        Span::styled("  ↑ ", Style::default().fg(theme.dim())),
        Span::raw(tx.map(fmt_bps).unwrap_or_else(|| "—".into())),
    ];
    if width >= 55 {
        let dr: Option<f64> = snap
            .storage
            .iter()
            .filter_map(|s| s.read_bps)
            .reduce(|a, b| a + b);
        let dw: Option<f64> = snap
            .storage
            .iter()
            .filter_map(|s| s.write_bps)
            .reduce(|a, b| a + b);
        spans.push(Span::styled(
            "     Disk R ",
            Style::default().fg(theme.dim()),
        ));
        spans.push(Span::raw(dr.map(fmt_bps).unwrap_or_else(|| "—".into())));
        spans.push(Span::styled("  W ", Style::default().fg(theme.dim())));
        spans.push(Span::raw(dw.map(fmt_bps).unwrap_or_else(|| "—".into())));
    }
    Paragraph::new(vec![first, Line::from(spans)])
}

// --- Details view (key d) ----------------------------------------------

fn section_heights(snap: &MetricsSnapshot, state: &ViewState) -> Vec<(&'static str, usize)> {
    let mut v: Vec<(&'static str, usize)> = Vec::new();
    if state.sections.cpu {
        let cores = if state.per_core {
            snap.cpu.per_core_pct.len().min(16)
        } else {
            0
        };
        v.push(("cpu", 4 + cores));
    }
    if state.sections.memory {
        v.push(("memory", 5));
    }
    if state.sections.gpu {
        v.push((
            "gpu",
            if snap.gpus.is_empty() {
                2
            } else {
                snap.gpus.len() * 5
            },
        ));
    }
    if state.sections.thermals && !state.compact {
        v.push((
            "thermals",
            2 + snap.thermals.len().min(8) + snap.fans.len().min(3),
        ));
    }
    // Title + column-header row + one row per entry.
    if state.sections.storage && !state.compact {
        v.push(("storage", 2 + snap.storage.len().min(6)));
    }
    if state.sections.network {
        v.push(("network", 2 + visible_network(snap).len()));
    }
    if state.sections.processes {
        let rows = if state.process_grouped {
            state.process_rows.len()
        } else {
            snap.processes.len()
        };
        v.push(("processes", rows + 3));
    }
    v
}

fn draw_details(frame: &mut Frame, snap: &MetricsSnapshot, state: &ViewState) {
    let area = frame.area();
    let desired = section_heights(snap, state);
    let ids = layout::visible_sections(&desired, area.height);
    let height_of = |id: &str| {
        desired
            .iter()
            .find(|(n, _)| *n == id)
            .map(|(_, h)| *h)
            .unwrap_or(3)
    };
    let mut constraints = vec![Constraint::Length(3)];
    for id in &ids {
        constraints.push(Constraint::Length(height_of(id) as u16));
    }
    constraints.push(Constraint::Length(1));
    let chunks = Layout::vertical(constraints).split(area);
    draw_header(frame, chunks[0], snap, state.theme);
    let mut idx = 1;
    for id in &ids {
        match *id {
            "cpu" => draw_cpu(frame, chunks[idx], snap, state),
            "memory" => draw_memory(frame, chunks[idx], snap, state.theme),
            "gpu" => draw_gpu(frame, chunks[idx], snap, state.theme),
            "thermals" => draw_thermals(frame, chunks[idx], snap, state),
            "storage" => draw_storage(frame, chunks[idx], snap, state.theme),
            "network" => draw_network(frame, chunks[idx], snap, state.theme),
            "processes" => draw_processes(frame, chunks[idx], snap, state),
            _ => {}
        }
        idx += 1;
    }
    draw_footer(frame, chunks[idx], state);
}

fn draw_header(frame: &mut Frame, area: Rect, snap: &MetricsSnapshot, theme: theme::Theme) {
    let sys = &snap.system;
    let host = sys.hostname.as_deref().unwrap_or("unknown host");
    let uptime = sys
        .uptime_secs
        .map(|s| {
            format!(
                "{}d {}h {}m",
                s / 86_400,
                (s % 86_400) / 3600,
                (s % 3600) / 60
            )
        })
        .unwrap_or_else(|| "n/a".into());
    let load = sys
        .load_average
        .map(|l| format!("{:.2} {:.2} {:.2}", l[0], l[1], l[2]))
        .unwrap_or_else(|| "n/a".into());
    let lines = vec![
        Line::from(vec![
            Span::styled(format!(" {host}"), Style::default().fg(theme.muted())),
            Span::raw(format!(
                "   {}   kernel {}",
                sys.os.as_deref().unwrap_or("n/a"),
                sys.kernel.as_deref().unwrap_or("n/a")
            )),
        ]),
        Line::from(vec![
            Span::styled(" uptime  ", Style::default().fg(theme.dim())),
            Span::raw(uptime),
            Span::styled("   load  ", Style::default().fg(theme.dim())),
            Span::raw(load),
        ]),
        Line::from(vec![
            Span::styled(" cpu     ", Style::default().fg(theme.dim())),
            Span::raw(format!(
                "{}  ({} physical / {} logical)",
                snap.cpu.model.as_deref().unwrap_or("n/a"),
                snap.cpu
                    .physical_cores
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "?".into()),
                snap.cpu
                    .logical_cores
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "?".into()),
            )),
        ]),
    ];
    frame.render_widget(Paragraph::new(lines), area);
}

fn draw_cpu(frame: &mut Frame, area: Rect, snap: &MetricsSnapshot, state: &ViewState) {
    let bar_width = (area.width as usize).saturating_sub(12).clamp(10, 40);
    let trouble = snap
        .cpu
        .package_temp_c
        .is_some_and(|t| theme::is_trouble_temp(t, state.warn_c));
    let critical = snap.cpu.package_temp_c.is_some_and(|t| t >= state.crit_c);
    let mut lines: Vec<Line> = vec![
        widgets::title("CPU", state.theme),
        Line::from(
            std::iter::once(Span::raw(" Overall  "))
                .chain(bar(
                    snap.cpu.utilization_pct,
                    bar_width,
                    state
                        .theme
                        .resource_color(theme::Resource::Cpu, trouble, critical),
                    state.theme.track(),
                ))
                .collect::<Vec<_>>(),
        ),
    ];
    lines.push(Line::from(format!(
        " Freq {}   Package {}   Power {}",
        snap.cpu
            .frequency_mhz
            .map(|f| format!("{f:.0} MHz"))
            .unwrap_or_else(|| "n/a".into()),
        fmt_temp(snap.cpu.package_temp_c),
        snap.cpu
            .power_w
            .map(|w| format!("{w:.1} W"))
            .unwrap_or_else(|| "n/a".into()),
    )));
    if state.per_core {
        for (i, pct) in snap.cpu.per_core_pct.iter().take(16).enumerate() {
            lines.push(Line::from(
                std::iter::once(Span::raw(format!(" Core {i:<3}")))
                    .chain(bar(
                        *pct,
                        20,
                        state
                            .theme
                            .resource_color(theme::Resource::Neutral, false, false),
                        state.theme.track(),
                    ))
                    .collect::<Vec<_>>(),
            ));
        }
    }
    frame.render_widget(Paragraph::new(lines), area);
}

fn draw_memory(frame: &mut Frame, area: Rect, snap: &MetricsSnapshot, theme: theme::Theme) {
    let pct = pct_of(snap.memory.used_bytes, snap.memory.total_bytes);
    let bar_width = (area.width as usize).saturating_sub(12).clamp(10, 40);
    let mut lines = vec![
        widgets::title("Memory", theme),
        Line::from(
            std::iter::once(Span::raw(" RAM     "))
                .chain(bar(
                    pct,
                    bar_width,
                    theme.resource_color(
                        theme::Resource::Ram,
                        theme::is_trouble_pct(pct.unwrap_or(0.0)),
                        theme::is_critical_pct(pct.unwrap_or(0.0)),
                    ),
                    theme.track(),
                ))
                .collect::<Vec<_>>(),
        ),
        Line::from(format!(
            " Used {} of {}   Available {}   Cached {}",
            snap.memory
                .used_bytes
                .map(fmt_bytes)
                .unwrap_or_else(|| "n/a".into()),
            snap.memory
                .total_bytes
                .map(fmt_bytes)
                .unwrap_or_else(|| "n/a".into()),
            snap.memory
                .available_bytes
                .map(fmt_bytes)
                .unwrap_or_else(|| "n/a".into()),
            snap.memory
                .cached_bytes
                .map(fmt_bytes)
                .unwrap_or_else(|| "n/a".into()),
        )),
    ];
    if snap.memory.swap_total_bytes.unwrap_or(0) > 0 {
        let swap_pct = pct_of(snap.memory.swap_used_bytes, snap.memory.swap_total_bytes);
        lines.push(Line::from(
            std::iter::once(Span::raw(" Swap    "))
                .chain(bar(
                    swap_pct,
                    bar_width,
                    theme.resource_color(theme::Resource::Neutral, false, false),
                    theme.track(),
                ))
                .collect::<Vec<_>>(),
        ));
    }
    frame.render_widget(Paragraph::new(lines), area);
}

fn draw_gpu(frame: &mut Frame, area: Rect, snap: &MetricsSnapshot, theme: theme::Theme) {
    if snap.gpus.is_empty() {
        frame.render_widget(
            Paragraph::new(vec![
                widgets::title("GPU", theme),
                Line::from(" No GPU detected"),
            ]),
            area,
        );
        return;
    }
    let mut lines = Vec::new();
    for gpu in &snap.gpus {
        let vram_pct = pct_of(gpu.vram_used_bytes, gpu.vram_total_bytes);
        // Model already carries the vendor name (stripped at the source),
        // so print it once.
        lines.push(widgets::title(
            &format!("GPU — {}", gpu.model.as_deref().unwrap_or("unknown")),
            theme,
        ));
        lines.push(Line::from(
            std::iter::once(Span::raw(" Util    "))
                .chain(bar(
                    gpu.utilization_pct,
                    24,
                    theme.resource_color(theme::Resource::Gpu, false, false),
                    theme.track(),
                ))
                .collect::<Vec<_>>(),
        ));
        lines.push(Line::from(
            std::iter::once(Span::raw(" VRAM    "))
                .chain(bar(
                    vram_pct,
                    24,
                    theme.resource_color(theme::Resource::Vram, false, false),
                    theme.track(),
                ))
                .collect::<Vec<_>>(),
        ));
        lines.push(Line::from(format!(
            " Temp {}   Hotspot {}   Mem {}   Power {}   Fan {}",
            fmt_temp(gpu.temp_c),
            fmt_temp(gpu.hotspot_c),
            fmt_temp(gpu.memory_temp_c),
            gpu.power_w
                .map(|w| format!("{w:.1} W"))
                .unwrap_or_else(|| "n/a".into()),
            gpu.fan_pct
                .map(|f| format!("{f:.0}%"))
                .unwrap_or_else(|| "n/a".into()),
        )));
        lines.push(Line::from(format!(
            " Clocks core {}   memory {}",
            gpu.clock_core_mhz
                .map(|v| format!("{v} MHz"))
                .unwrap_or_else(|| "n/a".into()),
            gpu.clock_memory_mhz
                .map(|v| format!("{v} MHz"))
                .unwrap_or_else(|| "n/a".into()),
        )));
    }
    frame.render_widget(Paragraph::new(lines), area);
}

fn draw_thermals(frame: &mut Frame, area: Rect, snap: &MetricsSnapshot, state: &ViewState) {
    let mut lines = vec![widgets::title("Thermals", state.theme)];
    for s in snap.thermals.iter().take(10) {
        let color = if s.temp_c >= state.crit_c {
            state.theme.critical()
        } else if theme::is_trouble_temp(s.temp_c, state.warn_c) {
            state.theme.warm()
        } else {
            state.theme.muted()
        };
        lines.push(Line::from(vec![
            Span::styled(
                format!(" {:<40}", truncate(&display_label(s), 40)),
                Style::default().fg(state.theme.dim()),
            ),
            Span::styled(format!("{:.1}°C", s.temp_c), Style::default().fg(color)),
        ]));
    }
    for fan in snap.fans.iter().take(3) {
        lines.push(Line::from(format!(
            " {:<40} {} rpm",
            truncate(&fan.label, 40),
            fan.rpm
        )));
    }
    if lines.len() == 1 {
        lines.push(Line::from(" No temperature sensors found"));
    }
    frame.render_widget(Paragraph::new(lines), area);
}

/// Turn raw hwmon labels ("Tccd1", "edge", "Package id 0") into names a
/// human recognises. NVMe labels already carry the drive model and
/// controller from the collector.
fn display_label(s: &crate::metrics::snapshot::ThermalSensor) -> String {
    let l = s.label.to_ascii_lowercase();
    match s.kind.as_str() {
        "cpu" => {
            if l.contains("tctl") || l.contains("package") || l == "temp1" {
                "CPU package".into()
            } else if let Some(n) = l.strip_prefix("tccd") {
                format!("CPU CCD {n}")
            } else if l.starts_with("core") {
                format!("CPU {}", s.label)
            } else if l.contains("ccd") {
                s.label.clone()
            } else {
                format!("CPU {}", s.label)
            }
        }
        "gpu" => {
            if l.contains("hotspot") || l.contains("junction") {
                "GPU hotspot".into()
            } else if l.contains("memory") || l == "mem" {
                "GPU memory".into()
            } else {
                "GPU core".into()
            }
        }
        _ => s.label.clone(),
    }
}

fn cell(text: String, right: bool) -> Cell<'static> {
    Cell::from(Line::from(text).alignment(if right {
        Alignment::Right
    } else {
        Alignment::Left
    }))
}

fn header_row(cols: &[(&str, bool)], theme: theme::Theme) -> Row<'static> {
    Row::new(
        cols.iter()
            .map(|(text, right)| cell((*text).to_string(), *right))
            .collect::<Vec<_>>(),
    )
    .style(
        Style::default()
            .fg(theme.dim())
            .add_modifier(Modifier::BOLD),
    )
}

/// Renders a title line above a borderless table occupying the rest.
fn render_table(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    widths: &[Constraint],
    header: Row<'static>,
    rows: Vec<Row<'static>>,
    theme: theme::Theme,
) {
    frame.render_widget(Paragraph::new(widgets::title(title, theme)), area);
    if area.height <= 1 || rows.is_empty() {
        return;
    }
    let table_area = Rect {
        y: area.y + 1,
        height: area.height - 1,
        ..area
    };
    frame.render_widget(
        Table::new(rows, widths).header(header).column_spacing(2),
        table_area,
    );
}

fn draw_storage(frame: &mut Frame, area: Rect, snap: &MetricsSnapshot, theme: theme::Theme) {
    let entries: Vec<&crate::metrics::snapshot::StorageEntry> =
        snap.storage.iter().take(6).collect();
    if entries.is_empty() {
        frame.render_widget(
            Paragraph::new(vec![
                widgets::title("Storage", theme),
                Line::from(" No filesystems found"),
            ]),
            area,
        );
        return;
    }
    let wide = area.width >= 100;
    let medium = area.width >= 80;
    let (widths, header): (Vec<Constraint>, Vec<(&str, bool)>) = if wide {
        (
            vec![
                Constraint::Length(12),
                Constraint::Length(18),
                Constraint::Length(10),
                Constraint::Length(10),
                Constraint::Length(7),
                Constraint::Length(13),
                Constraint::Length(13),
                Constraint::Length(7),
            ],
            vec![
                ("Mount", false),
                ("Device", false),
                ("Used", true),
                ("Total", true),
                ("Use", true),
                ("Read/s", true),
                ("Write/s", true),
                ("Temp", true),
            ],
        )
    } else if medium {
        (
            vec![
                Constraint::Length(12),
                Constraint::Length(14),
                Constraint::Length(9),
                Constraint::Length(9),
                Constraint::Length(6),
                Constraint::Length(11),
                Constraint::Length(11),
            ],
            vec![
                ("Mount", false),
                ("Device", false),
                ("Used", true),
                ("Total", true),
                ("Use", true),
                ("Read/s", true),
                ("Write/s", true),
            ],
        )
    } else {
        (
            vec![
                Constraint::Length(12),
                Constraint::Length(9),
                Constraint::Length(9),
                Constraint::Length(6),
                Constraint::Length(11),
                Constraint::Length(11),
            ],
            vec![
                ("Mount", false),
                ("Used", true),
                ("Total", true),
                ("Use", true),
                ("Read/s", true),
                ("Write/s", true),
            ],
        )
    };
    let rows: Vec<Row<'static>> = entries
        .iter()
        .map(|e| {
            let mut cells = vec![
                cell(e.mount_point.clone(), false),
                cell(
                    e.used_bytes.map(fmt_bytes).unwrap_or_else(|| "n/a".into()),
                    true,
                ),
                cell(
                    e.total_bytes.map(fmt_bytes).unwrap_or_else(|| "n/a".into()),
                    true,
                ),
                cell(fmt_pct(e.usage_pct).trim().to_string(), true),
                cell(
                    e.read_bps.map(fmt_bps).unwrap_or_else(|| "n/a".into()),
                    true,
                ),
                cell(
                    e.write_bps.map(fmt_bps).unwrap_or_else(|| "n/a".into()),
                    true,
                ),
            ];
            if wide || medium {
                cells.insert(1, cell(e.device.clone(), false));
            }
            if wide {
                cells.push(cell(
                    e.temp_c
                        .map(|t| format!("{t:.1}°C"))
                        .unwrap_or_else(|| "n/a".into()),
                    true,
                ));
            }
            Row::new(cells)
        })
        .collect();
    render_table(
        frame,
        area,
        "Storage",
        &widths,
        header_row(&header, theme),
        rows,
        theme,
    );
}

/// Interfaces worth showing: active ones only, falling back to all
/// when every interface is down (so the section still says something).
fn visible_network(snap: &MetricsSnapshot) -> Vec<&crate::metrics::snapshot::NetworkInterface> {
    let active: Vec<_> = snap
        .network
        .iter()
        .filter(|n| n.state.as_deref() != Some("down"))
        .take(6)
        .collect();
    if active.is_empty() {
        snap.network.iter().take(6).collect()
    } else {
        active
    }
}

fn draw_network(frame: &mut Frame, area: Rect, snap: &MetricsSnapshot, theme: theme::Theme) {
    let entries = visible_network(snap);
    if entries.is_empty() {
        frame.render_widget(
            Paragraph::new(vec![
                widgets::title("Network", theme),
                Line::from(" No active interfaces"),
            ]),
            area,
        );
        return;
    }
    let wide = area.width >= 110;
    let (widths, header): (Vec<Constraint>, Vec<(&str, bool)>) = if wide {
        (
            vec![
                Constraint::Length(14),
                Constraint::Length(6),
                Constraint::Length(10),
                Constraint::Length(13),
                Constraint::Length(13),
                Constraint::Length(12),
                Constraint::Length(12),
            ],
            vec![
                ("Interface", false),
                ("State", false),
                ("Speed", true),
                ("Download", true),
                ("Upload", true),
                ("Received", true),
                ("Sent", true),
            ],
        )
    } else {
        (
            vec![
                Constraint::Length(14),
                Constraint::Length(6),
                Constraint::Length(10),
                Constraint::Length(13),
                Constraint::Length(13),
            ],
            vec![
                ("Interface", false),
                ("State", false),
                ("Speed", true),
                ("Download", true),
                ("Upload", true),
            ],
        )
    };
    let rows: Vec<Row<'static>> = entries
        .iter()
        .map(|n| {
            let mut cells = vec![
                cell(n.name.clone(), false),
                cell(n.state.clone().unwrap_or_else(|| "?".into()), false),
                cell(
                    n.speed_mbps
                        .map(|v| format!("{v} Mb/s"))
                        .unwrap_or_else(|| "n/a".into()),
                    true,
                ),
                cell(n.rx_bps.map(fmt_bps).unwrap_or_else(|| "n/a".into()), true),
                cell(n.tx_bps.map(fmt_bps).unwrap_or_else(|| "n/a".into()), true),
            ];
            if wide {
                cells.push(cell(
                    n.rx_bytes.map(fmt_bytes).unwrap_or_else(|| "n/a".into()),
                    true,
                ));
                cells.push(cell(
                    n.tx_bytes.map(fmt_bytes).unwrap_or_else(|| "n/a".into()),
                    true,
                ));
            }
            Row::new(cells)
        })
        .collect();
    render_table(
        frame,
        area,
        "Network",
        &widths,
        header_row(&header, theme),
        rows,
        theme,
    );
}

fn draw_processes(frame: &mut Frame, area: Rect, snap: &MetricsSnapshot, state: &ViewState) {
    if state.process_grouped {
        draw_grouped_processes(frame, area, state);
        return;
    }
    let title = format!(
        "Top Processes — sorted by {} (CPU = % of one core)",
        state.sort.as_str()
    );
    if snap.processes.is_empty() {
        frame.render_widget(
            Paragraph::new(vec![
                widgets::title(&title, state.theme),
                Line::from(" No processes found"),
            ]),
            area,
        );
        return;
    }
    let show_gpu = area.width >= 90;
    let show_vram = area.width >= 110 && snap.processes.iter().any(|p| p.vram_bytes.is_some());
    let mut widths = vec![
        Constraint::Length(24),
        Constraint::Length(7),
        Constraint::Length(7),
        Constraint::Length(11),
    ];
    let mut header: Vec<(&str, bool)> = vec![
        ("Program", false),
        ("PID", true),
        ("CPU", true),
        ("Memory", true),
    ];
    if show_gpu {
        widths.push(Constraint::Length(7));
        header.push(("GPU", true));
    }
    if show_vram {
        widths.push(Constraint::Length(11));
        header.push(("VRAM", true));
    }
    let rows: Vec<Row<'static>> = snap
        .processes
        .iter()
        .map(|p| {
            let mut cells = vec![
                cell(p.name.clone(), false),
                cell(p.pid.to_string(), true),
                cell(fmt_pct(Some(p.cpu_pct)).trim().to_string(), true),
                cell(fmt_bytes(p.memory_bytes), true),
            ];
            if show_gpu {
                cells.push(cell(fmt_pct(p.gpu_pct).trim().to_string(), true));
            }
            if show_vram {
                cells.push(cell(
                    p.vram_bytes.map(fmt_bytes).unwrap_or_else(|| "n/a".into()),
                    true,
                ));
            }
            Row::new(cells)
        })
        .collect();
    render_table(
        frame,
        area,
        &title,
        &widths,
        header_row(&header, state.theme),
        rows,
        state.theme,
    );
}

fn draw_grouped_processes(frame: &mut Frame, area: Rect, state: &ViewState) {
    let title = format!(
        "Programs — grouped, sorted by {} (CPU = % of one core)",
        state.sort.as_str()
    );
    let rows = state.process_rows.clone();
    if rows.is_empty() {
        frame.render_widget(
            Paragraph::new(vec![
                widgets::title(&title, state.theme),
                Line::from(" No processes found"),
            ]),
            area,
        );
        return;
    }
    let widths = vec![
        Constraint::Length(24),
        Constraint::Length(7),
        Constraint::Length(7),
        Constraint::Length(11),
    ];
    let header: Vec<(&str, bool)> = vec![
        ("Program", false),
        ("Count", true),
        ("CPU", true),
        ("Memory", true),
    ];
    let rows: Vec<Row<'static>> = rows
        .iter()
        .map(|r| {
            Row::new(vec![
                cell(r.name.clone(), false),
                cell(r.count.to_string(), true),
                cell(format!("{:.1}%", r.cpu_pct), true),
                cell(fmt_bytes(r.memory_bytes), true),
            ])
        })
        .collect();
    render_table(
        frame,
        area,
        &title,
        &widths,
        header_row(&header, state.theme),
        rows,
        state.theme,
    );
}

fn draw_footer(frame: &mut Frame, area: Rect, state: &ViewState) {
    let status = if state.paused { "PAUSED" } else { "" };
    let keys = if state.details {
        " d Back · p Programs · q Quit · s Sort · r Refresh · h Help · Space Pause"
    } else {
        " d Details · q Quit · s Sort · r Refresh · h Help · Space Pause"
    };
    frame.render_widget(
        Paragraph::new(Line::from(format!(
            "{keys}   {status}  (sort: {})",
            state.sort.as_str()
        ))),
        area,
    );
}

fn draw_help(frame: &mut Frame, area: Rect) {
    let help_area = Rect {
        x: area.x + area.width.saturating_sub(60).min(10) / 2 + 5,
        y: area.y + 2,
        width: area.width.saturating_sub(20).min(60),
        height: area.height.saturating_sub(4).min(16),
    };
    frame.render_widget(Clear, help_area);
    frame.render_widget(
        Paragraph::new(vec![
            Line::from("NodeTop — keys"),
            Line::from(" q          quit"),
            Line::from(" d          details view (temperatures, clocks, fans, network…)"),
            Line::from(" p          details: grouped programs / individual processes"),
            Line::from(" s          cycle process sorting (cpu / memory / gpu / vram)"),
            Line::from(" r          refresh immediately"),
            Line::from(" h / Esc    close help"),
            Line::from(" Space      pause / resume updates"),
        ])
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .title(" Help "),
        ),
        help_area,
    );
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::snapshot::*;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    fn sample_snapshot() -> MetricsSnapshot {
        let mut snap = MetricsSnapshot {
            schema_version: crate::metrics::snapshot::SCHEMA_VERSION,
            ..Default::default()
        };
        snap.system.hostname = Some("testbox".into());
        snap.system.os = Some("Linux Mint 22.3".into());
        snap.system.kernel = Some("6.8.0".into());
        snap.system.uptime_secs = Some(3600);
        snap.system.load_average = Some([1.0, 2.0, 3.0]);
        snap.cpu.model = Some("Test CPU".into());
        snap.cpu.physical_cores = Some(8);
        snap.cpu.logical_cores = Some(16);
        snap.cpu.utilization_pct = Some(42.0);
        snap.cpu.frequency_mhz = Some(3000.0);
        snap.cpu.package_temp_c = Some(55.0);
        snap.memory.total_bytes = Some(16 << 30);
        snap.memory.available_bytes = Some(8 << 30);
        snap.memory.used_bytes = Some(8 << 30);
        snap.memory.swap_total_bytes = Some(1 << 30);
        snap.memory.swap_used_bytes = Some(0);
        snap.gpus.push(GpuInfo {
            vendor: "NVIDIA".into(),
            model: Some("GeForce RTX Test".into()),
            utilization_pct: Some(10.0),
            vram_used_bytes: Some(1 << 30),
            vram_total_bytes: Some(8 << 30),
            temp_c: Some(60.0),
            clock_core_mhz: Some(2000),
            ..Default::default()
        });
        snap.thermals.push(ThermalSensor {
            label: "Tctl".into(),
            kind: "cpu".into(),
            temp_c: 55.0,
        });
        snap.thermals.push(ThermalSensor {
            label: "WD_BLACK SN850X".into(),
            kind: "nvme".into(),
            temp_c: 42.0,
        });
        snap.storage.push(StorageEntry {
            device: "/dev/sda1".into(),
            mount_point: "/".into(),
            fstype: Some("ext4".into()),
            total_bytes: Some(100 << 30),
            used_bytes: Some(40 << 30),
            available_bytes: Some(60 << 30),
            usage_pct: Some(40.0),
            read_bps: Some(1024.0),
            ..Default::default()
        });
        snap.network.push(NetworkInterface {
            name: "eth0".into(),
            state: Some("up".into()),
            speed_mbps: Some(1000),
            rx_bps: Some(2048.0),
            ..Default::default()
        });
        snap.processes.push(ProcessInfo {
            pid: 42,
            name: "firefox".into(),
            cpu_pct: 12.5,
            memory_bytes: 1 << 20,
            ..Default::default()
        });
        snap.processes.push(ProcessInfo {
            pid: 43,
            name: "firefox".into(),
            cpu_pct: 7.5,
            memory_bytes: 1 << 20,
            ..Default::default()
        });
        snap.processes.push(ProcessInfo {
            pid: 44,
            name: "sshd".into(),
            cpu_pct: 1.0,
            memory_bytes: 1 << 19,
            vram_bytes: Some(1 << 30),
            ..Default::default()
        });
        snap
    }

    fn render(width: u16, height: u16, state: &ViewState) -> String {
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| draw(frame, &sample_snapshot(), state))
            .unwrap();
        let buffer = terminal.backend().buffer().clone();
        let mut text = String::new();
        for y in 0..height {
            for x in 0..width {
                text.push_str(buffer[(x, y)].symbol());
            }
            text.push('\n');
        }
        text
    }

    #[test]
    fn calm_view_is_quiet_and_grouped() {
        let text = render(80, 24, &ViewState::default());
        assert!(text.contains("Healthy"), "{text}");
        assert!(text.contains("testbox"), "{text}");
        assert!(text.contains("CPU"), "{text}");
        assert!(text.contains("VRAM"), "{text}");
        assert!(text.contains("Disk"), "{text}");
        assert!(text.contains("Top programs"), "{text}");
        assert!(text.contains("Count"), "{text}");
        // Grouped: firefox appears once in the list (2 processes aggregated).
        assert_eq!(text.matches("firefox").count(), 1, "{text}");
        // Details only: no interface table.
        assert!(!text.contains("eth0"), "{text}");
    }

    #[test]
    fn renders_wide_terminal() {
        let text = render(195, 58, &ViewState::default());
        assert!(text.contains("Healthy"), "{text}");
        assert!(text.contains("GeForce RTX Test"), "{text}");
        assert!(!text.contains("NVIDIA NVIDIA"), "{text}");
    }

    #[test]
    fn details_view_shows_the_rest() {
        let state = ViewState {
            details: true,
            ..Default::default()
        };
        let text = render(160, 48, &state);
        assert!(text.contains("testbox"), "{text}");
        assert!(text.contains("eth0"), "{text}");
        assert!(text.contains("GeForce RTX Test"), "{text}");
        assert!(!text.contains("NVIDIA NVIDIA"), "{text}");
        assert!(text.contains("WD_BLACK SN850X"), "{text}");
        assert!(text.contains("Clocks"), "{text}");
    }

    #[test]
    fn details_tables_have_column_headers() {
        let state = ViewState {
            details: true,
            ..Default::default()
        };
        let text = render(160, 48, &state);
        for header in [
            "Mount",
            "Device",
            "Used",
            "Total",
            "Use",
            "Read/s",
            "Write/s",
            "Temp",
            "Interface",
            "State",
            "Speed",
            "Download",
            "Upload",
            "Received",
            "Sent",
            "Program",
            "PID",
            "CPU",
            "Memory",
            "GPU",
            "VRAM",
        ] {
            assert!(text.contains(header), "missing header {header}\n{text}");
        }
    }

    #[test]
    fn both_views_render_at_all_supported_sizes() {
        for (w, h) in [(80, 24), (100, 30), (120, 40), (160, 48), (200, 60)] {
            let text = render(w, h, &ViewState::default());
            assert!(
                text.contains("NodeTop"),
                "overview {w}x{h} missing header\n{text}"
            );
            assert!(
                text.contains("Top programs"),
                "overview {w}x{h} missing Programs\n{text}"
            );
            let text = render(
                w,
                h,
                &ViewState {
                    details: true,
                    ..Default::default()
                },
            );
            if h >= 30 {
                assert!(
                    text.contains("Storage"),
                    "details {w}x{h} missing Storage\n{text}"
                );
                assert!(
                    text.contains("Network"),
                    "details {w}x{h} missing Network\n{text}"
                );
                if h >= 40 {
                    assert!(
                        text.contains("Top Processes"),
                        "details {w}x{h} missing processes\n{text}"
                    );
                }
            } else {
                // 80x24: drop priority keeps CPU/GPU/Thermals and drops
                // processes, storage and network rather than clipping.
                assert!(
                    text.contains("Thermals"),
                    "details 80x24 missing Thermals\n{text}"
                );
                assert!(
                    !text.contains("Storage"),
                    "details 80x24 should drop Storage\n{text}"
                );
            }
        }
    }

    #[test]
    fn health_names_trouble_in_plain_words() {
        let mut snap = sample_snapshot();
        snap.thermals[0].temp_c = 95.0;
        let health = assess_health(&snap, 80.0, 90.0);
        assert_eq!(health.level, HealthLevel::Critical);
        assert!(
            health.warnings.iter().any(|w| w.contains("95")),
            "{:?}",
            health.warnings
        );

        let mut snap = sample_snapshot();
        snap.memory.used_bytes = Some((14 << 30) + (1 << 29)); // ~92% of 16 GiB
        let health = assess_health(&snap, 80.0, 90.0);
        assert_eq!(health.level, HealthLevel::Warning);
        assert!(
            health.warnings.iter().any(|w| w.contains("nearly full")),
            "{:?}",
            health.warnings
        );

        // Sample snapshot: warm but not trouble, VRAM informational only.
        let health = assess_health(&sample_snapshot(), 80.0, 90.0);
        assert_eq!(health.level, HealthLevel::Healthy);
        assert!(health.warnings.is_empty());

        // High GPU utilization alone is not a health problem.
        let mut snap = sample_snapshot();
        snap.gpus[0].utilization_pct = Some(99.0);
        assert_eq!(assess_health(&snap, 80.0, 90.0).level, HealthLevel::Healthy);

        // Missing CPU temperature is not read as healthy.
        let mut snap = sample_snapshot();
        snap.thermals.retain(|s| s.kind != "cpu");
        snap.cpu.package_temp_c = None;
        let health = assess_health(&snap, 80.0, 90.0);
        assert_eq!(health.level, HealthLevel::Unknown);
        assert!(
            health.warnings.iter().any(|w| w.contains("unavailable")),
            "{:?}",
            health.warnings
        );
    }

    #[test]
    fn help_overlay_renders() {
        let state = ViewState {
            help: true,
            ..Default::default()
        };
        let text = render(80, 24, &state);
        assert!(text.contains("quit"), "{text}");
        assert!(text.contains("details"), "{text}");
    }

    #[test]
    fn json_serializes_unavailable_as_null() {
        let json = serde_json::to_string(&sample_snapshot()).unwrap();
        assert!(json.contains("\"hotspot_c\":null"), "{json}");
        assert!(json.contains("\"schema_version\":1"));
    }
}
