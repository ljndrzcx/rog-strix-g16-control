use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::symbols::Marker;
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Axis, Block, BorderType, Borders, Chart, Clear, Dataset, GraphType, Paragraph, Sparkline, Tabs, Wrap,
};
use ratatui::Frame;

use super::state::{
    parse_hex_rgb, ActiveTab, AppState, AuraTarget, AURA_MODES, AURA_SPEEDS, AURA_ZONES,
    LED_NAMES, LED_SHORT, LED_VISUAL_ROWS, QUICK_COLORS,
};
use super::monitor::fmt_minutes;
use super::theme::Theme;

/// Height = 2 margin + 3+4+3+14+4 from `draw`; width = Aura shortcuts (longest) + 2 border + 2 margin.
const MIN_COLS: u16 = 110;
const MIN_ROWS: u16 = 30;

/// Centered notice when the terminal is smaller than the minimum; never panics (truncates by chars).
fn draw_too_small(frame: &mut Frame, area: Rect, theme: &Theme) {
    frame.render_widget(Clear, area);
    frame.render_widget(
        Block::default().style(Style::default().bg(theme.window_bg).fg(theme.fg)),
        area,
    );
    if area.width == 0 || area.height == 0 {
        return;
    }
    let fit = |s: String| -> String { s.chars().take(area.width as usize).collect() };
    let texts = [
        ("Enlarge the terminal".to_string(), Style::default().fg(theme.warn).add_modifier(Modifier::BOLD)),
        (
            format!("minimum {MIN_COLS}×{MIN_ROWS} · now {}×{}", area.width, area.height),
            Style::default().fg(theme.fg),
        ),
        ("q quit".to_string(), Style::default().fg(theme.muted)),
    ];
    let lines: Vec<Line> = texts
        .into_iter()
        .take(area.height as usize)
        .map(|(t, st)| Line::from(Span::styled(fit(t), st)))
        .collect();
    let h = lines.len() as u16;
    let y = area.y + (area.height - h) / 2;
    frame.render_widget(
        Paragraph::new(lines).alignment(Alignment::Center),
        Rect::new(area.x, y, area.width, h),
    );
}

pub fn draw(frame: &mut Frame, app: &AppState) {
    let theme = app.theme();
    let area = frame.area();
    if area.width < MIN_COLS || area.height < MIN_ROWS {
        draw_too_small(frame, area, &theme);
        return;
    }
    frame.render_widget(
        Block::default().style(Style::default().bg(theme.window_bg).fg(theme.fg)),
        area,
    );

    let root = Layout::default()
        .direction(Direction::Vertical)
        .margin(1)
        .constraints([
            Constraint::Length(3), // Win98 title bar + system bar
            Constraint::Length(4), // Telemetry (Temp + 3 Fans)
            Constraint::Length(3), // Profiles + Tabs
            Constraint::Min(14),   // Active tab content
            Constraint::Length(4), // Warnings/status + tab shortcuts
        ])
        .split(area);

    draw_header(frame, root[0], app, &theme);
    draw_telemetry(frame, root[1], app, &theme);
    draw_profiles_and_tabs(frame, root[2], app, &theme);

    match app.tab {
        ActiveTab::Aura => draw_aura_tab(frame, root[3], app, &theme),
        ActiveTab::Power => draw_power_tab(frame, root[3], app, &theme),
        ActiveTab::Fans => draw_fans_tab(frame, root[3], app, &theme),
        ActiveTab::Monitor => draw_monitor_tab(frame, root[3], app, &theme),
    }

    draw_footer(frame, root[4], app, &theme);
}

/// Content block (lists, charts, metrics) with square corners and `view_bg` background.
fn view_block<'a>(title: &'a str, theme: &Theme) -> Block<'a> {
    Block::default()
        .title(Span::styled(
            format!(" {title} "),
            Style::default().fg(theme.fg).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Plain)
        .border_style(Style::default().fg(theme.border))
        .style(Style::default().bg(theme.view_bg).fg(theme.fg))
}

/// Chrome block (toolbars, profiles, tabs, footer) with square corners.
fn chrome_block<'a>(title: &'a str, theme: &Theme) -> Block<'a> {
    Block::default()
        .title(Span::styled(
            format!(" {title} "),
            Style::default().fg(theme.fg).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Plain)
        .border_style(Style::default().fg(theme.border))
        .style(Style::default().bg(theme.window_alt).fg(theme.fg))
}

/// Builds the classic Win98 title bar with a `#000080 → #1084d0` gradient.
fn titlebar_line(width: usize, title: &str, theme: &Theme) -> Line<'static> {
    let mut chars: Vec<char> = title.chars().take(width).collect();
    while chars.len() < width {
        chars.push(' ');
    }

    let (Color::Rgb(r0, g0, b0), Color::Rgb(r1, g1, b1)) = (theme.title_bg, theme.title_bg_end)
    else {
        return Line::from(Span::styled(
            chars.into_iter().collect::<String>(),
            Style::default().bg(theme.title_bg).fg(theme.on_accent).add_modifier(Modifier::BOLD),
        ));
    };

    let denom = width.saturating_sub(1).max(1) as f32;
    let mut spans = Vec::with_capacity(chars.len());
    for (i, ch) in chars.into_iter().enumerate() {
        let t = i as f32 / denom;
        let r = (r0 as f32 + (r1 as f32 - r0 as f32) * t).round() as u8;
        let g = (g0 as f32 + (g1 as f32 - g0 as f32) * t).round() as u8;
        let b = (b0 as f32 + (b1 as f32 - b0 as f32) * t).round() as u8;
        spans.push(Span::styled(
            ch.to_string(),
            Style::default()
                .bg(Color::Rgb(r, g, b))
                .fg(theme.on_accent)
                .add_modifier(Modifier::BOLD),
        ));
    }

    Line::from(spans)
}

fn draw_header(frame: &mut Frame, area: Rect, app: &AppState, theme: &Theme) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Length(2)])
        .split(area);

    let model = match app.board.board_name.as_str() {
        "" | "unknown" => String::new(),
        m => format!(" · {m}"),
    };
    let title = titlebar_line(rows[0].width as usize, &format!(" ROG Strix G16{model}"), theme);
    frame.render_widget(Paragraph::new(title), rows[0]);

    let ac_str = match app.bat_ac {
        Some(true) => "AC",
        Some(false) => "BAT",
        None => "?",
    };
    let cap_str = app
        .bat_capacity
        .map(|v| format!("{v}%"))
        .unwrap_or_else(|| "?%".into());

    let sep = Span::styled("  │  ", Style::default().fg(theme.border));
    let info_line = Line::from(vec![
        Span::styled(
            format!(" {cap_str} · {ac_str}"),
            Style::default().fg(theme.accent_alt).add_modifier(Modifier::BOLD),
        ),
        sep,
        Span::styled(
            app.theme_mode().label(),
            Style::default().fg(theme.muted),
        ),
    ]);

    let info_borders = if rows[1].height >= 2 {
        Borders::LEFT | Borders::RIGHT | Borders::BOTTOM
    } else {
        Borders::LEFT | Borders::RIGHT
    };
    let info = Paragraph::new(info_line)
        .block(
            Block::default()
                .borders(info_borders)
                .border_type(BorderType::Plain)
                .border_style(Style::default().fg(theme.border))
                .style(Style::default().bg(theme.window_alt).fg(theme.fg)),
        )
        .alignment(Alignment::Left);
    frame.render_widget(info, rows[1]);
}

fn draw_telemetry(frame: &mut Frame, area: Rect, app: &AppState, theme: &Theme) {
    // One box for CPU and one per fan with a curve; without fans only temperature remains.
    let fan_labels = ["CPU Fan", "GPU Fan", "Mid Fan"];
    let fans: Vec<usize> = app.fan_channels().iter().map(|c| *c as usize - 1).collect();
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints(vec![Constraint::Ratio(1, fans.len() as u32 + 1); fans.len() + 1])
        .split(area);

    let temp_val = app
        .cpu_temp
        .map(|t| format!("{t:.1}°C"))
        .unwrap_or_else(|| "—".into());
    let temp_col = match app.cpu_temp {
        Some(t) if t >= 85.0 => theme.err,
        Some(t) if t >= 70.0 => theme.warn,
        _ => theme.ok,
    };
    let temp_bar = make_bar(app.cpu_temp.unwrap_or(0.0) / 100.0, 12);
    frame.render_widget(
        Paragraph::new(vec![
            Line::from(Span::styled(
                temp_val,
                Style::default().fg(temp_col).add_modifier(Modifier::BOLD),
            )),
            Line::from(Span::styled(temp_bar, Style::default().fg(temp_col))),
        ])
        .alignment(Alignment::Center)
        .block(view_block("CPU Temp", theme)),
        cols[0],
    );

    for (col, &i) in fans.iter().enumerate() {
        let rpm = app.fan_rpms[i];
        let txt = rpm.map(|v| format!("{v} RPM")).unwrap_or_else(|| "—".into());
        let ratio = rpm.map(|v| (v as f32 / 6000.0).min(1.0)).unwrap_or(0.0);
        let bar = make_bar(ratio, 12);
        frame.render_widget(
            Paragraph::new(vec![
                Line::from(Span::styled(
                    txt,
                    Style::default().fg(theme.fg).add_modifier(Modifier::BOLD),
                )),
                Line::from(Span::styled(bar, Style::default().fg(theme.accent_alt))),
            ])
            .alignment(Alignment::Center)
            .block(view_block(fan_labels[i], theme)),
            cols[col + 1],
        );
    }
}

fn draw_profiles_and_tabs(frame: &mut Frame, area: Rect, app: &AppState, theme: &Theme) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(44), Constraint::Percentage(56)])
        .split(area);

    let profs = [
        ("1", "quiet", "Quiet"),
        ("2", "balanced", "Balanced"),
        ("3", "performance", "Turbo"),
    ];
    let mut spans = Vec::new();
    if app.caps.profiles.is_empty() {
        spans.push(Span::styled(" not supported on this machine", Style::default().fg(theme.muted)));
    }
    for (k, id, label) in profs.into_iter().filter(|(_, id, _)| app.profile_available(id)) {
        let active = app.active_profile == id;
        let style = if active {
            Style::default()
                .bg(theme.title_bg)
                .fg(theme.on_accent)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(theme.muted)
        };
        spans.push(Span::styled(format!(" [{k}] {label} "), style));
        spans.push(Span::raw(" "));
    }
    frame.render_widget(
        Paragraph::new(Line::from(spans)).block(chrome_block("Profile", theme)),
        cols[0],
    );

    let visible = app.visible_tabs();
    let tabs = Tabs::new(visible.iter().map(|t| t.title()))
        .select(visible.iter().position(|t| *t == app.tab).unwrap_or(0))
        .block(chrome_block("View", theme))
        .style(Style::default().fg(theme.muted))
        .highlight_style(
            Style::default()
                .fg(theme.on_accent)
                .bg(theme.title_bg)
                .add_modifier(Modifier::BOLD),
        )
        .padding("", "")
        .divider("│");
    frame.render_widget(tabs, cols[1]);
}

fn draw_aura_tab(frame: &mut Frame, area: Rect, app: &AppState, theme: &Theme) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(60), Constraint::Percentage(40)])
        .split(area);

    // Left panel: controls navigable with ↑/↓ and ←/→
    let [r, g, b] = app.current_rgb();
    let target_label = match app.aura_target {
        AuraTarget::Global => "Whole keyboard".to_string(),
        AuraTarget::Led(i) => LED_NAMES[i.min(7)].to_string(),
    };

    let [qr, qg, qb] = QUICK_COLORS[app.quick_color_idx].1;
    let quick_row = sel_row_with_swatch(
        app.aura_row == 8,
        "Quick color",
        Color::Rgb(qr, qg, qb),
        format!("◀ {} ▶", QUICK_COLORS[app.quick_color_idx].0),
        theme,
    );

    let rows: Vec<Line> = vec![
        sel_row(
            app.aura_row == 0,
            "Brightness",
            format!("{} / 3  {}", app.kbd_brightness, make_bar(app.kbd_brightness as f32 / 3.0, 12)),
            theme.accent_alt,
            theme,
        ),
        sel_row(app.aura_row == 1, "Target", format!("◀ {target_label} ▶"), theme.fg, theme),
        sel_row(
            app.aura_row == 2,
            "Red",
            format!("{r:3}  {}", make_bar(r as f32 / 255.0, 18)),
            theme.rgb_r,
            theme,
        ),
        sel_row(
            app.aura_row == 3,
            "Green",
            format!("{g:3}  {}", make_bar(g as f32 / 255.0, 18)),
            theme.rgb_g,
            theme,
        ),
        sel_row(
            app.aura_row == 4,
            "Blue",
            format!("{b:3}  {}", make_bar(b as f32 / 255.0, 18)),
            theme.rgb_b,
            theme,
        ),
        sel_row(
            app.aura_row == 5,
            "Mode",
            format!("◀ {} ▶", AURA_MODES[app.mode_idx].as_str()),
            theme.fg,
            theme,
        ),
        sel_row(
            app.aura_row == 6,
            "Speed",
            format!("◀ {} ▶", AURA_SPEEDS[app.speed_idx].as_str()),
            theme.fg,
            theme,
        ),
        sel_row(
            app.aura_row == 7,
            "Zone",
            format!("◀ {} ▶", AURA_ZONES[app.zone_idx].as_str()),
            theme.fg,
            theme,
        ),
        quick_row,
        sel_row(
            app.aura_row == 9,
            "Preset",
            format!("◀ Slot {} ▶", app.preset_slot_idx + 1),
            theme.warn,
            theme,
        ),
    ];

    frame.render_widget(
        Paragraph::new(rows).block(view_block("Color", theme)),
        cols[0],
    );

    // Right panel: TrueColor preview + 8 LEDs + 3 saved presets
    let right = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3), // Current color
            Constraint::Length(4), // LEDs (keyboard + lightbar)
            Constraint::Min(5),    // Saved presets
        ])
        .split(cols[1]);

    // Active color preview
    let hex = format!("#{r:02X}{g:02X}{b:02X}");
    let preview_lines = vec![
        Line::from(vec![
            Span::raw("  "),
            Span::styled("            ", Style::default().bg(Color::Rgb(r, g, b))),
            Span::raw("  "),
            Span::styled(hex, Style::default().fg(theme.fg).add_modifier(Modifier::BOLD)),
        ]),
    ];
    frame.render_widget(
        Paragraph::new(preview_lines).block(view_block("Preview", theme)),
        right[0],
    );

    // 8 independent LEDs in physical order Left -> Right (Row 0: Keyboard, Row 1: Lightbar)
    let row_tags = ["Keys: ", "Bar:  "];
    let mut led_lines = Vec::new();
    for (row_i, row_ids) in LED_VISUAL_ROWS.iter().enumerate() {
        let mut spans = vec![Span::styled(row_tags[row_i], Style::default().fg(theme.muted))];
        for &idx in row_ids {
            let [lr, lg, lb] = app.led_rgb[idx];
            let selected = app.aura_target == AuraTarget::Led(idx);
            let fg_c = if (lr as u16 + lg as u16 + lb as u16) > 400 {
                Color::Rgb(0, 0, 0)
            } else {
                Color::Rgb(255, 255, 255)
            };
            let short = LED_SHORT[idx].trim();
            let label = if selected { format!("[{short}]") } else { format!(" {short} ") };
            spans.push(Span::styled(
                label,
                Style::default()
                    .bg(Color::Rgb(lr, lg, lb))
                    .fg(fg_c)
                    .add_modifier(Modifier::BOLD),
            ));
            spans.push(Span::raw(" "));
        }
        led_lines.push(Line::from(spans));
    }
    frame.render_widget(
        Paragraph::new(led_lines).block(view_block("LEDs", theme)),
        right[1],
    );

    // 3 saved presets
    let mut p_lines = Vec::new();
    for i in 0..3 {
        let active = app.preset_slot_idx == i;
        let marker = if active { "▶" } else { " " };
        let mut spans = vec![Span::styled(
            format!("{marker} Slot {}: ", i + 1),
            Style::default()
                .fg(if active { theme.fg } else { theme.muted })
                .add_modifier(if active { Modifier::BOLD } else { Modifier::empty() }),
        )];
        if let Some(ref pr) = app.presets[i] {
            if pr.kind == "leds8" && pr.leds.len() >= 4 {
                for hx in pr.leds.iter().take(4) {
                    if let Some([cr, cg, cb]) = parse_hex_rgb(hx) {
                        spans.push(Span::styled("  ", Style::default().bg(Color::Rgb(cr, cg, cb))));
                    }
                }
                spans.push(Span::styled(" 8 LEDs", Style::default().fg(theme.fg)));
            } else {
                if let Some([cr, cg, cb]) = parse_hex_rgb(&pr.color) {
                    spans.push(Span::styled("    ", Style::default().bg(Color::Rgb(cr, cg, cb))));
                }
                spans.push(Span::styled(
                    format!(" {} ({})", pr.color, pr.mode),
                    Style::default().fg(theme.fg),
                ));
            }
        } else {
            spans.push(Span::styled("(empty)", Style::default().fg(theme.muted)));
        }
        p_lines.push(Line::from(spans));
    }
    frame.render_widget(
        Paragraph::new(p_lines).block(view_block("Presets", theme)),
        right[2],
    );
}

fn draw_power_tab(frame: &mut Frame, area: Rect, app: &AppState, theme: &Theme) {
    // Leave vertical spacing between sliders so bars do not merge into a solid block.
    let min_spaced_height = if app.pending_reboot { 19 } else { 18 };
    let spaced = area.height >= min_spaced_height;
    let mut lines = Vec::new();
    if app.power_row_visible(0) {
        lines.push(sel_row(
            app.power_row == 0,
            "Battery limit",
            format!(
                "{:3}%  {}  [40..100]",
                app.charge_limit,
                make_bar((app.charge_limit as f32 - 40.0) / 60.0, 20)
            ),
            theme.ok,
            theme,
        ));
    }

    for (idx, s) in app.sliders.iter().enumerate().filter(|(i, _)| app.power_row_visible(i + 1)) {
        if spaced {
            lines.push(Line::raw(""));
        }
        let ratio = (s.value - s.min) as f32 / (s.max - s.min).max(1) as f32;
        lines.push(sel_row(
            app.power_row == idx + 1,
            s.label,
            format!("{:3} {:<2} {}  [{}..{}]", s.value, s.unit, make_bar(ratio, 20), s.min, s.max),
            theme.accent_alt,
            theme,
        ));
    }

    if spaced {
        lines.push(Line::raw(""));
    }
    if app.power_row_visible(6) {
        lines.push(sel_row(
            app.power_row == 6,
            "Panel overdrive",
            if app.panel_overdrive { "[x] Enabled" } else { "[ ] Disabled" }.into(),
            if app.panel_overdrive { theme.ok } else { theme.muted },
            theme,
        ));
    }
    if app.power_row_visible(7) {
        lines.push(sel_row(
            app.power_row == 7,
            "Boot sound",
            if app.boot_sound { "[x] Enabled" } else { "[ ] Disabled" }.into(),
            if app.boot_sound { theme.ok } else { theme.muted },
            theme,
        ));
    }
    if app.power_row_visible(8) {
        let mux_txt = if app.gpu_mux_hybrid { "Hybrid" } else { "Dedicated" };
        lines.push(sel_row(
            app.power_row == 8,
            "GPU MUX",
            format!("◀ {mux_txt} ▶"),
            theme.warn,
            theme,
        ));
    }

    lines.push(Line::raw(""));
    if app.pending_reboot {
        lines.push(Line::from(Span::styled(
            "  Reboot to apply the change",
            Style::default().fg(theme.warn).add_modifier(Modifier::BOLD),
        )));
    }

    frame.render_widget(
        Paragraph::new(lines).block(view_block("Power", theme)),
        area,
    );
}

fn draw_fans_tab(frame: &mut Frame, area: Rect, app: &AppState, theme: &Theme) {
    let split = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(10), Constraint::Length(4)])
        .split(area);

    let data: Vec<(f64, f64)> = app
        .fan_points
        .iter()
        .map(|&(t, p)| (t as f64, p as f64))
        .collect();
    let sel_pt = vec![data[app.fan_point_idx]];

    let datasets = vec![
        Dataset::default()
            .name(format!("Curve {}", app.fan_channel().label().to_uppercase()))
            .marker(Marker::Braille)
            .graph_type(GraphType::Line)
            .style(Style::default().fg(theme.title_bg_end))
            .data(&data),
        Dataset::default()
            .name("Active point")
            .marker(Marker::Dot)
            .graph_type(GraphType::Scatter)
            .style(Style::default().fg(theme.err).add_modifier(Modifier::BOLD))
            .data(&sel_pt),
    ];

    let chart_title = format!("Curve · {}", app.fan_channel().label().to_uppercase());
    let chart = Chart::new(datasets)
        .block(view_block(&chart_title, theme))
        .style(Style::default().bg(theme.view_bg).fg(theme.fg))
        .x_axis(
            Axis::default()
                .title("Temp °C")
                .style(Style::default().fg(theme.muted))
                .bounds([20.0, 100.0])
                .labels(["20°", "40°", "60°", "80°", "100°"]),
        )
        .y_axis(
            Axis::default()
                .title("PWM %")
                .style(Style::default().fg(theme.muted))
                .bounds([0.0, 100.0])
                .labels(["0%", "50%", "100%"]),
        );
    frame.render_widget(chart, split[0]);

    let mut pts_spans = vec![Span::raw(" ")];
    for (i, &(t, p)) in app.fan_points.iter().enumerate() {
        let style = if i == app.fan_point_idx {
            Style::default()
                .bg(theme.title_bg)
                .fg(theme.on_accent)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(theme.fg)
        };
        pts_spans.push(Span::styled(format!(" P{}:{t}°/{p}% ", i + 1), style));
    }
    frame.render_widget(
        Paragraph::new(Line::from(pts_spans))
            .wrap(Wrap { trim: false })
            .block(chrome_block("Points", theme)),
        split[1],
    );
}

/// One monitor row: title with the current value and a sparkline of the history.
fn draw_series(frame: &mut Frame, area: Rect, title: String, ring: &super::monitor::Ring, max: u64, theme: &Theme) {
    let block = view_block(&title, theme);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    frame.render_widget(
        Sparkline::default()
            .data(ring.tail(inner.width as usize).iter().copied())
            .max(max.max(1))
            .style(Style::default().fg(theme.accent_alt).bg(theme.view_bg)),
        inner,
    );
}

fn draw_monitor_tab(frame: &mut Frame, area: Rect, app: &AppState, theme: &Theme) {
    let m = &app.monitor;
    if !m.has_data() {
        frame.render_widget(
            Paragraph::new(" Not supported: this machine exposes no temperature, fan, or battery sensors.")
                .style(Style::default().fg(theme.muted))
                .block(view_block("Monitor · 5 min", theme)),
            area,
        );
        return;
    }
    let fan_labels = ["CPU Fan", "GPU Fan", "Mid Fan"];
    let temp = |label: &str, t: Option<f32>| format!("{label}: {}", t.map_or("—".into(), |t| format!("{t:.1}°C")));
    let mut rows: Vec<(String, &super::monitor::Ring, u64)> = Vec::new();
    if !m.cpu.is_empty() {
        rows.push((temp("CPU", app.cpu_temp), &m.cpu, 100));
    }
    if !m.gpu.is_empty() {
        rows.push((temp("AMD GPU", app.gpu_temp), &m.gpu, 100));
    }
    for i in app.fan_channels().iter().map(|c| *c as usize - 1).filter(|&i| !m.fans[i].is_empty()) {
        let rpm = app.fan_rpms[i].map_or("—".into(), |v| format!("{v} RPM"));
        rows.push((format!("{}: {rpm}", fan_labels[i]), &m.fans[i], 6000));
    }
    if let (Some(p), false) = (&app.bat_power, m.power.is_empty()) {
        let eta = match (p.charging, p.minutes_left) {
            (true, _) => "charging".to_string(),
            (false, Some(min)) => format!("~{} left", fmt_minutes(min)),
            (false, None) => "no estimate".to_string(),
        };
        // Minimum 30 W scale so low draw does not fill the bar.
        rows.push((format!("BATTERY: {:.1} W · {eta}", p.power_uw as f64 / 1e6), &m.power, m.power.max().max(300)));
    }
    let areas = Layout::default()
        .direction(Direction::Vertical)
        .constraints(vec![Constraint::Fill(1); rows.len()])
        .split(area);
    for (a, (title, ring, max)) in areas.iter().zip(rows) {
        draw_series(frame, *a, title, ring, max, theme);
    }
}

/// Active tab shortcuts: (key, action). `Tab view · q quit` is always appended at the end.
fn tab_shortcuts(tab: ActiveTab) -> &'static [(&'static str, &'static str)] {
    match tab {
        ActiveTab::Aura => &[
            ("↑↓", "row"),
            ("←→", "value"),
            ("Shift", "fast"),
            ("Enter", "apply"),
            ("l", "solid"),
            ("m", "8 LEDs"),
            ("s", "save"),
        ],
        ActiveTab::Power => &[("↑↓", "row"), ("←→", "value"), ("Enter", "apply"), ("a", "apply all")],
        ActiveTab::Fans => &[
            ("←→", "point"),
            ("↑↓", "PWM"),
            ("[ ]", "temp"),
            ("Enter", "apply"),
            ("r", "auto"),
            ("f", "fan"),
        ],
        ActiveTab::Monitor => &[],
    }
}

fn shortcuts_line(tab: ActiveTab, theme: &Theme) -> Line<'static> {
    let key_style = Style::default().fg(theme.fg).add_modifier(Modifier::BOLD);
    let act_style = Style::default().fg(theme.muted);
    let mut spans = vec![Span::raw(" ")];
    for (k, a) in tab_shortcuts(tab).iter().chain(&[("Tab", "view"), ("q", "quit")]) {
        if spans.len() > 1 {
            spans.push(Span::styled(" · ", act_style));
        }
        spans.push(Span::styled(*k, key_style));
        spans.push(Span::styled(format!(" {a}"), act_style));
    }
    Line::from(spans)
}

fn draw_footer(frame: &mut Frame, area: Rect, app: &AppState, theme: &Theme) {
    let col = if app.status_is_err { theme.err } else { theme.ok };
    let mut spans: Vec<Span> = app
        .warnings()
        .into_iter()
        .map(|w| Span::styled(format!(" {w} │"), Style::default().fg(theme.warn).add_modifier(Modifier::BOLD)))
        .collect();
    spans.push(Span::styled(
        format!(" {} ", app.status_msg),
        Style::default().fg(col).add_modifier(Modifier::BOLD),
    ));
    let lines = vec![Line::from(spans), shortcuts_line(app.tab, theme)];
    frame.render_widget(
        Paragraph::new(lines).block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Plain)
                .border_style(Style::default().fg(theme.border))
                .style(Style::default().bg(theme.window_alt).fg(theme.fg)),
        ),
        area,
    );
}

fn sel_row(
    selected: bool,
    label: &str,
    value: String,
    val_col: Color,
    theme: &Theme,
) -> Line<'static> {
    let prefix = if selected { " ▶ " } else { "   " };
    let bg = if selected { theme.title_bg } else { theme.view_bg };
    let label_fg = if selected { theme.on_accent } else { theme.muted };
    // On Win98 #000080 selection background, forcing white text guarantees contrast in Light and Dark.
    let effective_val_fg = if selected { theme.on_accent } else { val_col };
    Line::from(vec![
        Span::styled(
            format!("{prefix}{label:<16} "),
            Style::default()
                .bg(bg)
                .fg(label_fg)
                .add_modifier(if selected { Modifier::BOLD } else { Modifier::empty() }),
        ),
        Span::styled(
            value,
            Style::default()
                .bg(bg)
                .fg(effective_val_fg)
                .add_modifier(if selected { Modifier::BOLD } else { Modifier::empty() }),
        ),
    ])
}

fn sel_row_with_swatch(
    selected: bool,
    label: &str,
    swatch: Color,
    value: String,
    theme: &Theme,
) -> Line<'static> {
    let prefix = if selected { " ▶ " } else { "   " };
    let bg = if selected { theme.title_bg } else { theme.view_bg };
    let label_fg = if selected { theme.on_accent } else { theme.muted };
    let text_fg = if selected { theme.on_accent } else { theme.fg };
    Line::from(vec![
        Span::styled(
            format!("{prefix}{label:<16} "),
            Style::default()
                .bg(bg)
                .fg(label_fg)
                .add_modifier(if selected { Modifier::BOLD } else { Modifier::empty() }),
        ),
        Span::styled("  ", Style::default().bg(swatch)),
        Span::styled(
            format!(" {value}"),
            Style::default()
                .bg(bg)
                .fg(text_fg)
                .add_modifier(if selected { Modifier::BOLD } else { Modifier::empty() }),
        ),
    ])
}

fn make_bar(ratio: f32, width: usize) -> String {
    let clamped = ratio.clamp(0.0, 1.0);
    let filled = (clamped * width as f32).round() as usize;
    let empty = width.saturating_sub(filled);
    format!("{}{}", "█".repeat(filled), "░".repeat(empty))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::theme::ThemeMode;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    fn render_to_buf(app: &AppState) -> ratatui::buffer::Buffer {
        let backend = TestBackend::new(110, 35);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|f| draw(f, app)).unwrap();
        terminal.backend().buffer().clone()
    }

    fn buf_to_string(buf: &ratatui::buffer::Buffer) -> String {
        let mut out = String::new();
        for y in 0..buf.area.height {
            for x in 0..buf.area.width {
                out.push_str(buf[(x, y)].symbol());
            }
            out.push('\n');
        }
        out
    }

    fn find_cell_fg(buf: &ratatui::buffer::Buffer, needle: &str) -> Option<Color> {
        for y in 0..buf.area.height {
            let row: String = (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect();
            if let Some(byte_idx) = row.find(needle) {
                let col_x = row[..byte_idx].chars().count() as u16;
                return Some(buf[(col_x, y)].fg);
            }
        }
        None
    }

    fn find_cell_bg(buf: &ratatui::buffer::Buffer, needle: &str) -> Option<Color> {
        for y in 0..buf.area.height {
            let row: String = (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect();
            if let Some(byte_idx) = row.find(needle) {
                let col_x = row[..byte_idx].chars().count() as u16;
                return Some(buf[(col_x, y)].bg);
            }
        }
        None
    }

    #[test]
    fn make_bar_and_sel_row_exact_outputs() {
        assert_eq!(make_bar(0.0, 10), "░░░░░░░░░░");
        assert_eq!(make_bar(0.5, 10), "█████░░░░░");
        assert_eq!(make_bar(1.0, 10), "██████████");
        assert_eq!(make_bar(-0.5, 4), "░░░░");
        assert_eq!(make_bar(1.5, 4), "████");

        let theme = Theme::dark();
        let s = sel_row(true, "Test", "Val".into(), theme.ok, &theme);
        let u = sel_row(false, "Test", "Val".into(), theme.ok, &theme);
        assert!(s.to_string().starts_with(" ▶ Test"));
        assert!(u.to_string().starts_with("   Test"));
    }

    #[test]
    fn renders_telemetry_thresholds_and_fan_bars_in_light_and_dark() {
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            let theme = Theme::for_mode(mode);
            let mut app = AppState::new();
            app.caps = crate::tui::state::full_caps();
            app.apply_caps();
            app.theme_watcher.set_mode(mode);
            app.cpu_temp = Some(85.0);
            app.fan_rpms = [Some(3000), Some(6000), Some(0)];
            app.active_profile = "performance".into();
            app.status_msg = "OK_TEST".into();

            let buf = render_to_buf(&app);
            let txt = buf_to_string(&buf);
            assert!(txt.contains("CPU Temp"));
            assert!(txt.contains("85.0°C"));
            assert_eq!(find_cell_fg(&buf, "85.0°C"), Some(theme.err));
            assert!(txt.contains("3000 RPM"));
            assert!(txt.contains("6000 RPM"));
            assert!(txt.contains("0 RPM"));
            assert!(txt.contains("██████░░░░░░")); // 3000/6000 = 0.5 of width 12
            assert!(txt.contains("OK_TEST"));
            assert!(txt.contains("Tab view · q quit"));
            assert!(txt.contains(mode.label()));
            assert_eq!(find_cell_bg(&buf, "[3] Turbo"), Some(theme.title_bg));
            assert_eq!(find_cell_fg(&buf, "[1] Quiet"), Some(theme.muted));
            // Outer window background matches Win98Classic / Win98Dark
            assert_eq!(buf[(0, 0)].bg, theme.window_bg);

            // Boundary 70.0°C -> WARN; 69.9°C -> OK
            app.cpu_temp = Some(70.0);
            let buf_warn = render_to_buf(&app);
            assert_eq!(find_cell_fg(&buf_warn, "70.0°C"), Some(theme.warn));

            app.cpu_temp = Some(69.9);
            let buf_ok = render_to_buf(&app);
            assert_eq!(find_cell_fg(&buf_ok, "69.9°C"), Some(theme.ok));

            // Header + cpu_temp / 100.0 bar (isolated from fan bars)
            app.cpu_temp = Some(50.0);
            app.fan_rpms = [None, None, None];
            app.daemon_online = true;
            let buf_half = render_to_buf(&app);
            let txt_half = buf_to_string(&buf_half);
            assert!(txt_half.contains("ROG Strix G16"));
            assert!(!txt_half.contains("[_][□][×]") && !txt_half.contains('■') && !txt_half.contains("BIOS"));
            assert!(!txt_half.contains("Daemon OK") && !txt_half.contains("Sin daemon"));
            assert!(txt_half.contains("██████░░░░░░"));
        }
    }

    #[test]
    fn renders_aura_tab_leds_and_presets() {
        let mut app = AppState::new();
        app.theme_watcher.set_mode(ThemeMode::Dark);
        app.tab = ActiveTab::Aura;
        app.global_rgb = [0xff, 0x00, 0x33];
        app.aura_target = AuraTarget::Led(0);
        app.led_rgb[0] = [200, 200, 1]; // sum = 401 > 400 -> black fg
        app.led_rgb[1] = [200, 200, 0]; // sum = 400 <= 400 -> white fg
        app.preset_slot_idx = 0;
        app.presets[0] = Some(crate::tui::state::RgbPreset {
            kind: "leds8".into(),
            color: "#ff0033".into(),
            mode: "static".into(),
            speed: "med".into(),
            zone: "all".into(),
            leds: vec!["#ff0033".into(); 8],
        });
        app.presets[1] = Some(crate::tui::state::RgbPreset {
            kind: "aura".into(),
            color: "#00ff00".into(),
            mode: "breathe".into(),
            speed: "med".into(),
            zone: "all".into(),
            leds: vec!["#00ff00".into(); 8],
        });
        app.presets[2] = Some(crate::tui::state::RgbPreset {
            kind: "leds8".into(),
            color: "#112233".into(),
            mode: "pulse".into(),
            speed: "med".into(),
            zone: "all".into(),
            leds: vec!["#112233".into(); 3], // < 4: must fall back to color (mode)
        });

        let buf = render_to_buf(&app);
        let txt = buf_to_string(&buf);
        assert!(txt.contains("Preview") && txt.contains("Presets") && txt.contains("LEDs") && txt.contains("Color"));
        assert!(!txt.contains("Enter: apply") && !txt.contains("Key 'm'"));
        assert!(txt.contains("l solid") && txt.contains("m 8 LEDs") && txt.contains("s save"));
        assert!(txt.contains("▶ Slot 1:"));
        assert!(txt.contains(" 8 LEDs"));
        assert!(txt.contains("#00ff00 (breathe)"));
        assert!(txt.contains("#112233 (pulse)"));

        let s0 = LED_SHORT[0].trim();
        let s1 = LED_SHORT[1].trim();
        assert!(txt.contains(&format!("[{s0}]")));
        assert_eq!(find_cell_fg(&buf, &format!("[{s0}]")), Some(Color::Rgb(0, 0, 0)));
        assert_eq!(find_cell_fg(&buf, &format!(" {s1} ")), Some(Color::Rgb(255, 255, 255)));
    }

    #[test]
    fn renders_power_and_fans_tabs_selections_and_bars() {
        let mut app = AppState::new();
        app.caps = crate::tui::state::full_caps();
        app.apply_caps();
        app.theme_watcher.set_mode(ThemeMode::Light);
        let theme = app.theme();
        app.tab = ActiveTab::Power;
        app.charge_limit = 100; // full bar, so only sliders[0] produces 50% bar
        app.sliders[0].value = 75; // (75-30)/(120-30) = 45/90 = 0.5 -> 10 filled of 20
        for s in app.sliders.iter_mut().skip(1) {
            s.value = s.min;
        }
        app.pending_reboot = true;

        let expected = [
            (0usize, " ▶ Battery limit"),
            (1, " ▶ CPU sustained"),
            (2, " ▶ CPU peak"),
            (6, " ▶ Panel overdrive"),
            (7, " ▶ Boot sound"),
            (8, " ▶ GPU MUX"),
        ];
        for (row, marker) in expected {
            app.power_row = row;
            let buf = render_to_buf(&app);
            let txt = buf_to_string(&buf);
            assert!(txt.contains(" Power "));
            assert!(txt.contains("Reboot to apply the change"));
            assert!(!txt.contains("pending_reboot") && !txt.contains("←/→: adjust"));
            assert!(txt.contains("←→ value · Enter apply · a apply all · Tab view · q quit"));
            assert!(txt.contains("██████████░░░░░░░░░░"), "slider 0 bar missing for row {row}");
            assert!(txt.contains(marker), "expected '{marker}' for power_row={row}");
            // Verify vertical spacing between sliders (at least 1 blank line between PL1 and PL2)
            let pl1_y = txt.lines().position(|l| l.contains("CPU sustained")).unwrap();
            let pl2_y = txt.lines().position(|l| l.contains("CPU peak")).unwrap();
            assert!(pl2_y >= pl1_y + 2, "expected spacing between PL1 and PL2 sliders");
        }

        app.tab = ActiveTab::Fans;
        app.fan_channel_idx = 1;
        app.fan_point_idx = 1;
        let buf = render_to_buf(&app);
        let txt = buf_to_string(&buf);
        assert!(txt.contains("Curve · GPU") && txt.contains("Points"));
        assert!(txt.contains("←→ point · ↑↓ PWM · [ ] temp · Enter apply · r auto · f fan · Tab view · q quit"));
        assert!(!txt.contains("pick point"));
        assert_eq!(find_cell_bg(&buf, "P2:"), Some(theme.title_bg));
        assert_ne!(find_cell_bg(&buf, "P1:"), Some(theme.title_bg));
    }

    #[test]
    fn uses_strictly_square_borders_across_all_tabs_and_modes() {
        let backend = TestBackend::new(MIN_COLS, MIN_ROWS);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = AppState::new();
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            app.theme_watcher.set_mode(mode);
            for tab in ActiveTab::ALL {
                app.tab = tab;
                terminal.draw(|f| draw(f, &app)).unwrap();
                let txt = buf_to_string(terminal.backend().buffer());
                for rounded in ['╭', '╮', '╰', '╯'] {
                    assert!(
                        !txt.contains(rounded),
                        "found rounded border '{rounded}' in {mode:?}/{tab:?}"
                    );
                }
                assert!(txt.contains('┌') && txt.contains('┘'));
            }
        }
    }

    /// Fake machine isolated from host: the sysfs root is dropped with `FakeRoot`.
    fn fake_app(caps: crate::caps::Capabilities) -> (crate::sysfs::fake::FakeRoot, AppState) {
        let r = crate::sysfs::fake::FakeRoot::new();
        let mut app = AppState::new();
        app.caps = caps;
        app.tab = ActiveTab::Aura;
        app.apply_caps();
        (r, app)
    }

    #[test]
    fn bare_machine_hides_controls_and_shows_unsupported_without_panic() {
        let (_r, mut app) = fake_app(crate::caps::Capabilities::from_text("board=unknown"));
        assert_eq!(app.visible_tabs(), [ActiveTab::Monitor]);
        assert_eq!(app.tab, ActiveTab::Monitor);
        for tab in ActiveTab::ALL {
            app.tab = tab; // even forcing a hidden tab must not panic
            let txt = buf_to_string(&render_to_buf(&app));
            assert!(txt.contains("not supported on this machine"), "{tab:?}");
            assert!(!txt.contains("Fan ") && !txt.contains("[F1]") && !txt.contains("[1] Quiet"));
        }
        app.tab = ActiveTab::Monitor;
        assert!(buf_to_string(&render_to_buf(&app)).contains("Not supported: this machine exposes no temperature"));
    }

    #[test]
    fn g614pr_shows_every_tab_and_two_fan_machine_hides_the_third() {
        let (_r, mut app) = fake_app(crate::tui::state::full_caps());
        assert_eq!(app.visible_tabs(), ActiveTab::ALL);
        let txt = buf_to_string(&render_to_buf(&app));
        assert!(["[F1]", "[F2]", "[F3]", "[F4] Monitor", "Mid Fan", "[2] Balanced"].iter().all(|t| txt.contains(t)));

        app.caps.fan_curves.pop();
        app.caps.profiles = vec!["balanced".into()];
        app.caps.aura = false;
        app.caps.charge_limit = false;
        app.apply_caps();
        let txt = buf_to_string(&render_to_buf(&app));
        assert!(!txt.contains("Mid Fan") && !txt.contains("[F1]") && !txt.contains("[1] Quiet"));
        assert!(txt.contains("GPU Fan") && txt.contains("[2] Balanced"));
        app.tab = ActiveTab::Power;
        assert!(!buf_to_string(&render_to_buf(&app)).contains("Battery limit"));
        assert_eq!(app.power_row, 1, "selection skips hidden charge limit row");
    }

    #[test]
    fn monitor_tab_snapshot_with_fixed_data() {
        let (_r, mut app) = fake_app(crate::tui::state::full_caps());
        app.tab = ActiveTab::Monitor;
        app.cpu_temp = Some(62.0);
        app.fan_rpms = [Some(3100), Some(2900), None];
        app.bat_power = Some(crate::sysfs::battery::BatteryPower { power_uw: 24_500_000, charging: false, minutes_left: Some(125) });
        for t in [40.0, 50.0, 62.0] {
            app.monitor.sample(Some(t), None, [Some(3000), Some(2900), None], Some(24_500_000));
        }
        let txt = buf_to_string(&render_to_buf(&app));
        for want in ["CPU: 62.0°C", "CPU Fan: 3100 RPM", "GPU Fan: 2900 RPM", "BATTERY: 24.5 W · ~2 h 05 min left"] {
            assert!(txt.contains(want), "missing {want:?}");
        }
        assert!(!txt.contains("AMD GPU") && !txt.contains("Mid Fan: "), "missing GPU hwmon or third fan data are not drawn");
        assert!(txt.chars().any(|c| ('▁'..='█').contains(&c)), "sparkline bars must be present");

        app.bat_power.as_mut().unwrap().charging = true;
        assert!(buf_to_string(&render_to_buf(&app)).contains("BATTERY: 24.5 W · charging"));
    }

    #[test]
    fn small_and_large_terminals_render_every_tab_without_panic() {
        let (_r, mut app) = fake_app(crate::tui::state::full_caps());
        let sizes = [
            (0, 0), (1, 1), (10, 3), (0, 10), (10, 0), (40, 10), (80, 24),
            (MIN_COLS - 1, MIN_ROWS), (MIN_COLS, MIN_ROWS - 1),
            (MIN_COLS, MIN_ROWS), (120, 40), (200, 60),
        ];
        for (w, h) in sizes {
            let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
            for tab in ActiveTab::ALL {
                app.tab = tab;
                terminal.draw(|f| draw(f, &app)).unwrap();
                let txt = buf_to_string(terminal.backend().buffer());
                let small = w < MIN_COLS || h < MIN_ROWS;
                assert_eq!(txt.contains("Enlarge"), small && w >= 7 && h >= 1, "{w}x{h} {tab:?}");
                if small {
                    assert!(!txt.contains("CPU Temp"), "{w}x{h} draws normal UI");
                } else {
                    assert!(txt.contains("CPU Temp") && !txt.contains("Enlarge"), "{w}x{h}");
                }
            }
        }
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        terminal.draw(|f| draw(f, &app)).unwrap();
        let txt = buf_to_string(terminal.backend().buffer());
        assert!(txt.contains("minimum 110×30 · now 80×24") && txt.contains("q quit"));
        app.tab = ActiveTab::Monitor;
        let txt = buf_to_string(&render_to_buf(&app));
        assert!(txt.contains("Tab view · q quit"));
    }

    #[test]
    fn shortcut_line_is_fully_visible_at_minimum_size_in_every_tab() {
        let (_r, mut app) = fake_app(crate::tui::state::full_caps());
        for tab in ActiveTab::ALL {
            app.tab = tab;
            let mut terminal = Terminal::new(TestBackend::new(MIN_COLS, MIN_ROWS)).unwrap();
            terminal.draw(|f| draw(f, &app)).unwrap();
            let txt = buf_to_string(terminal.backend().buffer());
            let want: String = shortcuts_line(tab, &app.theme()).spans.iter().map(|s| s.content.as_ref()).collect();
            assert!(txt.contains(want.trim_end()), "{tab:?}: truncated shortcuts");
            assert!(!txt.contains("Enlarge"), "{tab:?}");
        }
    }

    #[test]
    fn footer_shows_warnings_only_when_they_apply() {
        let (_r, mut app) = fake_app(crate::tui::state::full_caps());
        app.cpu_temp = Some(89.9);
        app.pending_reboot = false;
        assert!(app.warnings().is_empty());
        assert!(!buf_to_string(&render_to_buf(&app)).contains("[!]"));
        app.cpu_temp = Some(91.0);
        app.pending_reboot = true;
        app.active_rule = Some("juego".into());
        let txt = buf_to_string(&render_to_buf(&app));
        for want in ["[!] High temperature: 91°C", "[!] Reboot pending (MUX)", "Rule: juego"] {
            assert!(txt.contains(want), "missing {want:?}");
        }
    }
}
