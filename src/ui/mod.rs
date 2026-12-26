pub mod layout;
pub mod theme;
pub mod widgets;

use crate::config::Sections;
use crate::metrics::process::SortKey;
use crate::metrics::snapshot::MetricsSnapshot;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph};
use ratatui::Frame;

use widgets::*;

#[derive(Debug, Clone)]
pub struct ViewState {
    pub paused: bool,
    pub show_processes: bool,
    pub show_gpu: bool,
    pub show_thermals: bool,
    pub sort: SortKey,
    pub help: bool,
    pub compact: bool,
    pub per_core: bool,
    pub sections: Sections,
    pub warn_c: f64,
    pub crit_c: f64,
}

impl Default for ViewState {
    fn default() -> Self {
        Self {
            paused: false,
            show_processes: true,
            show_gpu: true,
            show_thermals: true,
            sort: SortKey::Cpu,
            help: false,
            compact: false,
            per_core: false,
            sections: Sections::default(),
            warn_c: 80.0,
            crit_c: 90.0,
        }
    }
}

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
    if state.show_gpu && state.sections.gpu && !state.compact {
        v.push((
            "gpu",
            if snap.gpus.is_empty() {
                2
            } else {
                snap.gpus.len() * 5
            },
        ));
    }
    if state.show_thermals && state.sections.thermals && !state.compact {
        v.push((
            "thermals",
            2 + snap.thermals.len().min(8) + snap.fans.len().min(3),
        ));
    }
    if state.sections.storage && !state.compact {
        v.push(("storage", 1 + snap.storage.len().min(6)));
    }
    if state.sections.network {
        v.push(("network", 1 + snap.network.len().min(6)));
    }
    if state.show_processes && state.sections.processes {
        v.push(("processes", snap.processes.len() + 2));
    }
    v
}

pub fn draw(frame: &mut Frame, snap: &MetricsSnapshot, state: &ViewState) {
    let area = frame.area();
    if state.help {
        draw_help(frame, area);
        return;
    }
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
    draw_header(frame, chunks[0], snap);
    let mut idx = 1;
    for id in &ids {
        let rect = chunks[idx];
        match *id {
            "cpu" => draw_cpu(frame, rect, snap, state),
            "memory" => draw_memory(frame, rect, snap),
            "gpu" => draw_gpu(frame, rect, snap),
            "thermals" => draw_thermals(frame, rect, snap, state),
            "storage" => draw_storage(frame, rect, snap),
            "network" => draw_network(frame, rect, snap),
            "processes" => draw_processes(frame, rect, snap, state),
            _ => {}
        }
        idx += 1;
    }
    draw_footer(frame, chunks[idx], state);
}

fn draw_header(frame: &mut Frame, area: Rect, snap: &MetricsSnapshot) {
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
    let mut lines = vec![
        Line::from(vec![
            Span::styled(format!(" {host}"), Style::default().fg(theme::accent())),
            Span::raw(format!(
                "   {}   kernel {}",
                sys.os.as_deref().unwrap_or("n/a"),
                sys.kernel.as_deref().unwrap_or("n/a")
            )),
        ]),
        Line::from(vec![
            Span::styled(" uptime  ", Style::default().fg(Color::DarkGray)),
            Span::raw(uptime),
            Span::styled("   load  ", Style::default().fg(Color::DarkGray)),
            Span::raw(load),
        ]),
        Line::from(vec![
            Span::styled(" cpu     ", Style::default().fg(Color::DarkGray)),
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
    // Keep exactly 3 lines.
    lines.truncate(3);
    frame.render_widget(Paragraph::new(lines), area);
}

fn draw_cpu(frame: &mut Frame, area: Rect, snap: &MetricsSnapshot, state: &ViewState) {
    let bar_width = (area.width as usize).saturating_sub(12).clamp(10, 40);
    let mut lines: Vec<Line> = vec![
        widgets::title("CPU"),
        Line::from(
            std::iter::once(Span::raw(" Overall  "))
                .chain(bar(snap.cpu.utilization_pct, bar_width))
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
                    .chain(bar(*pct, 20))
                    .collect::<Vec<_>>(),
            ));
        }
    }
    frame.render_widget(Paragraph::new(lines), area);
}

fn draw_memory(frame: &mut Frame, area: Rect, snap: &MetricsSnapshot) {
    let pct = match (snap.memory.used_bytes, snap.memory.total_bytes) {
        (Some(u), Some(t)) if t > 0 => Some(u as f64 / t as f64 * 100.0),
        _ => None,
    };
    let bar_width = (area.width as usize).saturating_sub(12).clamp(10, 40);
    let mut lines = vec![
        widgets::title("Memory"),
        Line::from(
            std::iter::once(Span::raw(" RAM     "))
                .chain(bar(pct, bar_width))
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
        let swap_pct = match (snap.memory.swap_used_bytes, snap.memory.swap_total_bytes) {
            (Some(u), Some(t)) if t > 0 => Some(u as f64 / t as f64 * 100.0),
            _ => None,
        };
        lines.push(Line::from(
            std::iter::once(Span::raw(" Swap    "))
                .chain(bar(swap_pct, bar_width))
                .collect::<Vec<_>>(),
        ));
    }
    frame.render_widget(Paragraph::new(lines), area);
}

fn draw_gpu(frame: &mut Frame, area: Rect, snap: &MetricsSnapshot) {
    if snap.gpus.is_empty() {
        frame.render_widget(
            Paragraph::new(vec![widgets::title("GPU"), Line::from(" No GPU detected")]),
            area,
        );
        return;
    }
    let mut lines = Vec::new();
    for gpu in &snap.gpus {
        let vram_pct = match (gpu.vram_used_bytes, gpu.vram_total_bytes) {
            (Some(u), Some(t)) if t > 0 => Some(u as f64 / t as f64 * 100.0),
            _ => None,
        };
        lines.push(widgets::title(&format!(
            "GPU — {} {}",
            gpu.vendor,
            gpu.model.as_deref().unwrap_or("unknown")
        )));
        lines.push(Line::from(
            std::iter::once(Span::raw(" Util    "))
                .chain(bar(gpu.utilization_pct, 24))
                .collect::<Vec<_>>(),
        ));
        lines.push(Line::from(
            std::iter::once(Span::raw(" VRAM    "))
                .chain(bar(vram_pct, 24))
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
    let mut lines = vec![widgets::title("Thermals")];
    for s in snap.thermals.iter().take(8) {
        lines.push(Line::from(vec![
            Span::styled(
                format!(" {:<16}", truncate(&s.label, 16)),
                Style::default().fg(Color::DarkGray),
            ),
            Span::styled(
                format!("{:.1}°C", s.temp_c),
                Style::default().fg(theme::temp_color(s.temp_c, state.warn_c, state.crit_c)),
            ),
        ]));
    }
    for fan in snap.fans.iter().take(3) {
        lines.push(Line::from(format!(
            " {:<16} {} rpm",
            truncate(&fan.label, 16),
            fan.rpm
        )));
    }
    if lines.len() == 1 {
        lines.push(Line::from(" No temperature sensors found"));
    }
    frame.render_widget(Paragraph::new(lines), area);
}

fn draw_storage(frame: &mut Frame, area: Rect, snap: &MetricsSnapshot) {
    let mut lines = vec![widgets::title("Storage")];
    for e in snap.storage.iter().take(6) {
        lines.push(Line::from(format!(
            " {:<10} {:<14} {:>6}   used {} of {}   ↓ {} ↑ {} {}",
            truncate(&e.mount_point, 10),
            truncate(&e.device, 14),
            fmt_pct(e.usage_pct),
            e.used_bytes.map(fmt_bytes).unwrap_or_else(|| "n/a".into()),
            e.total_bytes.map(fmt_bytes).unwrap_or_else(|| "n/a".into()),
            e.read_bps.map(fmt_bps).unwrap_or_else(|| "n/a".into()),
            e.write_bps.map(fmt_bps).unwrap_or_else(|| "n/a".into()),
            e.temp_c.map(|t| format!("({t:.1}°C)")).unwrap_or_default(),
        )));
    }
    if lines.len() == 1 {
        lines.push(Line::from(" No filesystems found"));
    }
    frame.render_widget(Paragraph::new(lines), area);
}

fn draw_network(frame: &mut Frame, area: Rect, snap: &MetricsSnapshot) {
    let mut lines = vec![widgets::title("Network")];
    for n in snap.network.iter().take(6) {
        lines.push(Line::from(format!(
            " {:<10} {:<5} {:>10}   ↓ {}  ↑ {}",
            truncate(&n.name, 10),
            n.state.as_deref().unwrap_or("?"),
            n.speed_mbps
                .map(|v| format!("{v} Mb/s"))
                .unwrap_or_else(|| "n/a".into()),
            n.rx_bps.map(fmt_bps).unwrap_or_else(|| "n/a".into()),
            n.tx_bps.map(fmt_bps).unwrap_or_else(|| "n/a".into()),
        )));
    }
    if lines.len() == 1 {
        lines.push(Line::from(" No active interfaces"));
    }
    frame.render_widget(Paragraph::new(lines), area);
}

fn draw_processes(frame: &mut Frame, area: Rect, snap: &MetricsSnapshot, state: &ViewState) {
    let mut lines = vec![widgets::title(&format!(
        "Top Processes — sorted by {}",
        state.sort.as_str()
    ))];
    if snap.processes.is_empty() {
        lines.push(Line::from(" No processes found"));
    }
    let name_w = (area.width as usize).saturating_sub(42).clamp(8, 28);
    for p in &snap.processes {
        lines.push(Line::from(format!(
            " {:<name_w$} {:>6}  {:>6}  {:>10}  {:>6}  {:>10}",
            truncate(&p.name, name_w),
            p.pid,
            fmt_pct(Some(p.cpu_pct)),
            fmt_bytes(p.memory_bytes),
            fmt_pct(p.gpu_pct),
            p.vram_bytes.map(fmt_bytes).unwrap_or_else(|| "n/a".into()),
            name_w = name_w,
        )));
    }
    frame.render_widget(Paragraph::new(lines), area);
}

fn draw_footer(frame: &mut Frame, area: Rect, state: &ViewState) {
    let status = if state.paused { "PAUSED" } else { "" };
    frame.render_widget(
        Paragraph::new(Line::from(format!(
            " q quit · s sort ({}) · r refresh · p processes · g gpu · t thermals · h help · Space pause   {status}",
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
            Line::from(" s          cycle process sorting (cpu / memory / gpu / vram)"),
            Line::from(" r          refresh immediately"),
            Line::from(" p          toggle process overview"),
            Line::from(" g          toggle GPU overview"),
            Line::from(" t          toggle thermal overview"),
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
            model: Some("RTX Test".into()),
            utilization_pct: Some(10.0),
            vram_used_bytes: Some(1 << 30),
            vram_total_bytes: Some(8 << 30),
            temp_c: Some(60.0),
            ..Default::default()
        });
        snap.thermals.push(ThermalSensor {
            label: "Tctl".into(),
            kind: "cpu".into(),
            temp_c: 55.0,
        });
        snap.storage.push(StorageEntry {
            device: "/dev/sda1".into(),
            mount_point: "/".into(),
            fstype: Some("ext4".into()),
            total_bytes: Some(100 << 30),
            used_bytes: Some(40 << 30),
            available_bytes: Some(60 << 30),
            usage_pct: Some(40.0),
            ..Default::default()
        });
        snap.network.push(NetworkInterface {
            name: "eth0".into(),
            state: Some("up".into()),
            speed_mbps: Some(1000),
            ..Default::default()
        });
        snap.processes.push(ProcessInfo {
            pid: 42,
            name: "a-very-long-process-name-that-should-truncate".into(),
            cpu_pct: 12.5,
            memory_bytes: 1 << 20,
            ..Default::default()
        });
        snap
    }

    fn render(width: u16, height: u16) -> String {
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| draw(frame, &sample_snapshot(), &ViewState::default()))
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
    fn renders_wide_terminal() {
        let text = render(160, 48);
        assert!(text.contains("testbox"), "{text}");
        assert!(text.contains("RTX Test"), "{text}");
        assert!(text.contains("eth0"), "{text}");
        assert!(text.contains("42"), "{text}");
    }

    #[test]
    fn renders_narrow_80x24_without_panic() {
        let text = render(80, 24);
        assert!(text.contains("testbox"), "{text}");
        assert!(text.contains("CPU"), "{text}");
    }

    #[test]
    fn help_overlay_renders() {
        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let state = ViewState {
            help: true,
            ..Default::default()
        };
        terminal
            .draw(|frame| draw(frame, &sample_snapshot(), &state))
            .unwrap();
        let buffer = terminal.backend().buffer().clone();
        let mut text = String::new();
        for y in 0..24 {
            for x in 0..80 {
                text.push_str(buffer[(x, y)].symbol());
            }
        }
        assert!(text.contains("quit"), "{text}");
    }

    #[test]
    fn json_serializes_unavailable_as_null() {
        let snap = sample_snapshot();
        let json = serde_json::to_string(&snap).unwrap();
        assert!(json.contains("\"hotspot_c\":null"), "{json}");
        assert!(json.contains("\"schema_version\":1"));
    }
}
