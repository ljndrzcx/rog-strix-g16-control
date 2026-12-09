use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::symbols::Marker;
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Axis, Block, BorderType, Borders, Chart, Dataset, GraphType, Paragraph, Tabs,
};
use ratatui::Frame;

use super::state::{
    parse_hex_rgb, ActiveTab, AppState, AuraTarget, AURA_MODES, AURA_SPEEDS, AURA_ZONES,
    LED_NAMES, LED_SHORT, LED_VISUAL_ROWS, QUICK_COLORS,
};

const BG: Color = Color::Rgb(17, 20, 27);
const CARD: Color = Color::Rgb(24, 28, 38);
const BORDER: Color = Color::Rgb(46, 54, 74);
const ACCENT: Color = Color::Rgb(225, 29, 72);
const CYAN: Color = Color::Rgb(56, 189, 248);
const OK: Color = Color::Rgb(74, 222, 128);
const WARN: Color = Color::Rgb(251, 146, 60);
const FG: Color = Color::Rgb(230, 235, 245);
const MUTED: Color = Color::Rgb(138, 149, 173);
const SEL_BG: Color = Color::Rgb(39, 46, 66);

pub fn draw(frame: &mut Frame, app: &AppState) {
    let area = frame.area();
    frame.render_widget(Block::default().style(Style::default().bg(BG).fg(FG)), area);

    let root = Layout::default()
        .direction(Direction::Vertical)
        .margin(1)
        .constraints([
            Constraint::Length(3), // Cabecera + Daemon badge
            Constraint::Length(4), // Telemetría (Temp + 3 Fans)
            Constraint::Length(3), // Perfiles + Tabs
            Constraint::Min(14),   // Contenido pestaña activa
            Constraint::Length(3), // Barra de estado + atajos
        ])
        .split(area);

    draw_header(frame, root[0], app);
    draw_telemetry(frame, root[1], app);
    draw_profiles_and_tabs(frame, root[2], app);

    match app.tab {
        ActiveTab::Aura => draw_aura_tab(frame, root[3], app),
        ActiveTab::Power => draw_power_tab(frame, root[3], app),
        ActiveTab::Fans => draw_fans_tab(frame, root[3], app),
    }

    draw_footer(frame, root[4], app);
}

fn card_block(title: &str) -> Block<'_> {
    Block::default()
        .title(Span::styled(
            format!(" {title} "),
            Style::default().fg(MUTED).add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(BORDER))
        .style(Style::default().bg(CARD).fg(FG))
}

fn draw_header(frame: &mut Frame, area: Rect, app: &AppState) {
    let ac_str = match app.bat_ac {
        Some(true) => "AC",
        Some(false) => "BAT",
        None => "?",
    };
    let cap_str = app
        .bat_capacity
        .map(|v| format!("{v}%"))
        .unwrap_or_else(|| "?%".into());

    let (badge_txt, badge_col) = if app.daemon_online {
        (" ● DAEMON OK ", OK)
    } else {
        (" ● SIN DAEMON ", WARN)
    };

    let line = Line::from(vec![
        Span::styled(
            " ROG STRIX G16 · G614PR ",
            Style::default().fg(Color::White).bg(ACCENT).add_modifier(Modifier::BOLD),
        ),
        Span::raw("  "),
        Span::styled(format!("BIOS {}", app.board.bios_version), Style::default().fg(MUTED)),
        Span::raw("  │  "),
        Span::styled(format!("Bat {cap_str} ({ac_str})"), Style::default().fg(CYAN)),
        Span::raw("  │  "),
        Span::styled(
            badge_txt,
            Style::default().fg(badge_col).add_modifier(Modifier::BOLD),
        ),
    ]);

    let p = Paragraph::new(line)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(BORDER))
                .style(Style::default().bg(CARD)),
        )
        .alignment(Alignment::Left);
    frame.render_widget(p, area);
}

fn draw_telemetry(frame: &mut Frame, area: Rect, app: &AppState) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(25),
            Constraint::Percentage(25),
            Constraint::Percentage(25),
            Constraint::Percentage(25),
        ])
        .split(area);

    let temp_val = app
        .cpu_temp
        .map(|t| format!("{t:.1}°C"))
        .unwrap_or_else(|| "—".into());
    let temp_col = match app.cpu_temp {
        Some(t) if t >= 85.0 => ACCENT,
        Some(t) if t >= 70.0 => WARN,
        _ => OK,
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
        .block(card_block("CPU TEMP")),
        cols[0],
    );

    let fan_labels = ["CPU FAN", "GPU FAN", "MID FAN"];
    for i in 0..3 {
        let rpm = app.fan_rpms[i];
        let txt = rpm.map(|v| format!("{v} RPM")).unwrap_or_else(|| "—".into());
        let ratio = rpm.map(|v| (v as f32 / 6000.0).min(1.0)).unwrap_or(0.0);
        let bar = make_bar(ratio, 12);
        frame.render_widget(
            Paragraph::new(vec![
                Line::from(Span::styled(
                    txt,
                    Style::default().fg(Color::White).add_modifier(Modifier::BOLD),
                )),
                Line::from(Span::styled(bar, Style::default().fg(CYAN))),
            ])
            .alignment(Alignment::Center)
            .block(card_block(fan_labels[i])),
            cols[i + 1],
        );
    }
}

fn draw_profiles_and_tabs(frame: &mut Frame, area: Rect, app: &AppState) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(48), Constraint::Percentage(52)])
        .split(area);

    let profs = [
        ("1", "quiet", "Silencioso"),
        ("2", "balanced", "Balanceado"),
        ("3", "performance", "Turbo"),
    ];
    let mut spans = Vec::new();
    for (k, id, label) in profs {
        let active = app.active_profile == id;
        let style = if active {
            Style::default().bg(ACCENT).fg(Color::White).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(MUTED)
        };
        spans.push(Span::styled(format!(" [{k}] {label} "), style));
        spans.push(Span::raw(" "));
    }
    frame.render_widget(
        Paragraph::new(Line::from(spans)).block(card_block("PERFIL")),
        cols[0],
    );

    let titles = vec![" [F1] Aura & 8 LEDs ", " [F2] Potencia & GPU ", " [F3] Curvas Fan "];
    let tabs = Tabs::new(titles)
        .select(app.tab as usize)
        .block(card_block("VISTA (Tab)"))
        .style(Style::default().fg(MUTED))
        .highlight_style(Style::default().fg(Color::White).bg(ACCENT).add_modifier(Modifier::BOLD))
        .divider("│");
    frame.render_widget(tabs, cols[1]);
}

fn draw_aura_tab(frame: &mut Frame, area: Rect, app: &AppState) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(60), Constraint::Percentage(40)])
        .split(area);

    // Panel izquierdo: controles navegables con ↑/↓ y ←/→
    let [r, g, b] = app.current_rgb();
    let target_label = match app.aura_target {
        AuraTarget::Global => "Global Aura (0x5D)".to_string(),
        AuraTarget::Led(i) => LED_NAMES[i.min(7)].to_string(),
    };

    let rows: Vec<Line> = vec![
        sel_row(app.aura_row == 0, "Brillo (0x5A)", format!("{} / 3  {}", app.kbd_brightness, make_bar(app.kbd_brightness as f32 / 3.0, 12)), CYAN),
        sel_row(app.aura_row == 1, "Objetivo", format!("◀ {target_label} ▶"), Color::White),
        sel_row(app.aura_row == 2, "Rojo   (R)", format!("{r:3}  {}", make_bar(r as f32 / 255.0, 18)), Color::Rgb(255, 80, 80)),
        sel_row(app.aura_row == 3, "Verde  (G)", format!("{g:3}  {}", make_bar(g as f32 / 255.0, 18)), Color::Rgb(80, 255, 120)),
        sel_row(app.aura_row == 4, "Azul   (B)", format!("{b:3}  {}", make_bar(b as f32 / 255.0, 18)), Color::Rgb(90, 160, 255)),
        sel_row(app.aura_row == 5, "Modo Aura", format!("◀ {} ▶", AURA_MODES[app.mode_idx].as_str()), FG),
        sel_row(app.aura_row == 6, "Velocidad", format!("◀ {} ▶", AURA_SPEEDS[app.speed_idx].as_str()), FG),
        sel_row(app.aura_row == 7, "Zona Aura", format!("◀ {} ▶", AURA_ZONES[app.zone_idx].as_str()), FG),
        sel_row(
            app.aura_row == 8,
            "Color rápido",
            format!("◀ {} ▶  (Enter aplica)", QUICK_COLORS[app.quick_color_idx].0),
            {
                let [qr, qg, qb] = QUICK_COLORS[app.quick_color_idx].1;
                Color::Rgb(qr, qg, qb)
            },
        ),
        sel_row(
            app.aura_row == 9,
            "Preset Slot",
            format!("◀ Slot {} ▶  (Enter=Cargar · s=Guardar)", app.preset_slot_idx + 1),
            WARN,
        ),
    ];

    frame.render_widget(
        Paragraph::new(rows).block(card_block("CONTROLES RGB EN TIEMPO REAL (←/→ ajusta · Shift=paso rápido)")),
        cols[0],
    );

    // Panel derecho: Vista previa TrueColor + 8 LEDs + 3 Presets guardados
    let right = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(5), // Color actual
            Constraint::Length(6), // 8 LEDs (teclado + lightbar)
            Constraint::Min(5),    // 3 Presets guardados
        ])
        .split(cols[1]);

    // Vista previa del color activo
    let hex = format!("#{r:02X}{g:02X}{b:02X}");
    let preview_lines = vec![
        Line::from(vec![
            Span::raw("  "),
            Span::styled("            ", Style::default().bg(Color::Rgb(r, g, b))),
            Span::raw("  "),
            Span::styled(hex, Style::default().fg(Color::White).add_modifier(Modifier::BOLD)),
        ]),
        Line::from(Span::styled(
            "  Enter: aplicar · l: LampArray sólido",
            Style::default().fg(MUTED),
        )),
    ];
    frame.render_widget(
        Paragraph::new(preview_lines).block(card_block("VISTA PREVIA TRUECOLOR")),
        right[0],
    );

    // 8 LEDs independientes en orden físico Izq -> Der (Fila 0: Teclado, Fila 1: Lightbar)
    let row_tags = ["Tecl: ", "Barr: "];
    let mut led_lines = Vec::new();
    for (row_i, row_ids) in LED_VISUAL_ROWS.iter().enumerate() {
        let mut spans = vec![Span::styled(row_tags[row_i], Style::default().fg(MUTED))];
        for &idx in row_ids {
            let [lr, lg, lb] = app.led_rgb[idx];
            let selected = app.aura_target == AuraTarget::Led(idx);
            let fg_c = if (lr as u16 + lg as u16 + lb as u16) > 400 {
                Color::Rgb(15, 18, 25)
            } else {
                Color::White
            };
            let short = LED_SHORT[idx].trim();
            let label = if selected { format!("[{short}]") } else { format!(" {short} ") };
            spans.push(Span::styled(
                label,
                Style::default().bg(Color::Rgb(lr, lg, lb)).fg(fg_c).add_modifier(Modifier::BOLD),
            ));
            spans.push(Span::raw(" "));
        }
        led_lines.push(Line::from(spans));
    }
    led_lines.push(Line::from(Span::styled(
        " Tecla 'm': aplicar 8 LEDs ahora",
        Style::default().fg(MUTED),
    )));
    frame.render_widget(
        Paragraph::new(led_lines).block(card_block("8 LEDs (TECLADO + LIGHTBAR)")),
        right[1],
    );

    // 3 Presets guardados
    let mut p_lines = Vec::new();
    for i in 0..3 {
        let marker = if app.preset_slot_idx == i { "▶" } else { " " };
        let mut spans = vec![Span::styled(
            format!("{marker} Slot {}: ", i + 1),
            Style::default().fg(if app.preset_slot_idx == i { Color::White } else { MUTED }),
        )];
        if let Some(ref pr) = app.presets[i] {
            if pr.kind == "leds8" && pr.leds.len() >= 4 {
                for hx in pr.leds.iter().take(4) {
                    if let Some([cr, cg, cb]) = parse_hex_rgb(hx) {
                        spans.push(Span::styled("  ", Style::default().bg(Color::Rgb(cr, cg, cb))));
                    }
                }
                spans.push(Span::styled(" 8 LEDs", Style::default().fg(FG)));
            } else {
                if let Some([cr, cg, cb]) = parse_hex_rgb(&pr.color) {
                    spans.push(Span::styled("    ", Style::default().bg(Color::Rgb(cr, cg, cb))));
                }
                spans.push(Span::styled(format!(" {} ({})", pr.color, pr.mode), Style::default().fg(FG)));
            }
        } else {
            spans.push(Span::styled("(vacío)", Style::default().fg(MUTED)));
        }
        p_lines.push(Line::from(spans));
    }
    frame.render_widget(
        Paragraph::new(p_lines).block(card_block("3 PRESETS GUARDADOS (s=guardar)")),
        right[2],
    );
}

fn draw_power_tab(frame: &mut Frame, area: Rect, app: &AppState) {
    let mut lines = Vec::new();
    lines.push(sel_row(
        app.power_row == 0,
        "Límite batería",
        format!("{:3}%  {}  [40..100]", app.charge_limit, make_bar((app.charge_limit as f32 - 40.0) / 60.0, 20)),
        OK,
    ));

    for (idx, s) in app.sliders.iter().enumerate() {
        let ratio = (s.value - s.min) as f32 / (s.max - s.min).max(1) as f32;
        lines.push(sel_row(
            app.power_row == idx + 1,
            s.label,
            format!("{:3} {:<2} {}  [{}..{}]", s.value, s.unit, make_bar(ratio, 20), s.min, s.max),
            CYAN,
        ));
    }

    lines.push(sel_row(
        app.power_row == 6,
        "Panel Overdrive",
        if app.panel_overdrive { "[✓] Activado" } else { "[ ] Desactivado" }.into(),
        if app.panel_overdrive { OK } else { MUTED },
    ));
    lines.push(sel_row(
        app.power_row == 7,
        "Boot Sound",
        if app.boot_sound { "[✓] Activado" } else { "[ ] Desactivado" }.into(),
        if app.boot_sound { OK } else { MUTED },
    ));
    let mux_txt = if app.gpu_mux_hybrid { "Hybrid / Optimus (1)" } else { "Dedicated / dGPU (0)" };
    lines.push(sel_row(
        app.power_row == 8,
        "GPU MUX (reboot)",
        format!("◀ {mux_txt} ▶"),
        WARN,
    ));

    lines.push(Line::raw(""));
    if app.pending_reboot {
        lines.push(Line::from(Span::styled(
            "  [!] Cambio pendiente de reinicio (pending_reboot=1)",
            Style::default().fg(WARN).add_modifier(Modifier::BOLD),
        )));
    }
    lines.push(Line::from(Span::styled(
        "  ←/→: ajustar valor · Enter/Space: aplicar fila · a: aplicar todos los límites CPU/GPU",
        Style::default().fg(MUTED),
    )));

    frame.render_widget(
        Paragraph::new(lines).block(card_block("POTENCIA, BATERÍA Y GPU MUX (ASUS-ARMOURY)")),
        area,
    );
}

fn draw_fans_tab(frame: &mut Frame, area: Rect, app: &AppState) {
    let split = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(10), Constraint::Length(5)])
        .split(area);

    let data: Vec<(f64, f64)> = app
        .fan_points
        .iter()
        .map(|&(t, p)| (t as f64, p as f64))
        .collect();
    let sel_pt = vec![data[app.fan_point_idx]];

    let datasets = vec![
        Dataset::default()
            .name(format!("Curva {} (8 pts)", app.fan_channel().label().to_uppercase()))
            .marker(Marker::Braille)
            .graph_type(GraphType::Line)
            .style(Style::default().fg(ACCENT))
            .data(&data),
        Dataset::default()
            .name("Punto activo")
            .marker(Marker::Dot)
            .graph_type(GraphType::Scatter)
            .style(Style::default().fg(Color::White).add_modifier(Modifier::BOLD))
            .data(&sel_pt),
    ];

    let chart_title = format!(
        "CURVA VENTILADOR: {}  (f: cambiar cpu/gpu/mid)",
        app.fan_channel().label().to_uppercase()
    );
    let chart = Chart::new(datasets)
        .block(card_block(&chart_title))
        .x_axis(
            Axis::default()
                .title("Temp °C")
                .style(Style::default().fg(MUTED))
                .bounds([20.0, 100.0])
                .labels(["20°", "40°", "60°", "80°", "100°"]),
        )
        .y_axis(
            Axis::default()
                .title("PWM %")
                .style(Style::default().fg(MUTED))
                .bounds([0.0, 100.0])
                .labels(["0%", "50%", "100%"]),
        );
    frame.render_widget(chart, split[0]);

    let mut pts_spans = vec![Span::raw(" ")];
    for (i, &(t, p)) in app.fan_points.iter().enumerate() {
        let style = if i == app.fan_point_idx {
            Style::default().bg(ACCENT).fg(Color::White).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(FG)
        };
        pts_spans.push(Span::styled(format!(" P{}:{t}°/{p}% ", i + 1), style));
    }
    let info = vec![
        Line::from(pts_spans),
        Line::from(Span::styled(
            " ←/→: elegir punto · ↑/↓: PWM ±5% · [/]: Temp ±1°C · Enter: aplicar · r: Auto (EC) · f: cambiar fan",
            Style::default().fg(MUTED),
        )),
    ];
    frame.render_widget(
        Paragraph::new(info).block(card_block("PUNTOS DE CURVA")),
        split[1],
    );
}

fn draw_footer(frame: &mut Frame, area: Rect, app: &AppState) {
    let col = if app.status_is_err { ACCENT } else { OK };
    let line = Line::from(vec![
        Span::styled(format!(" {} ", app.status_msg), Style::default().fg(col)),
        Span::styled("  │  q: salir", Style::default().fg(MUTED)),
    ]);
    frame.render_widget(
        Paragraph::new(line).block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(BORDER))
                .style(Style::default().bg(CARD)),
        ),
        area,
    );
}

fn sel_row(selected: bool, label: &str, value: String, val_col: Color) -> Line<'static> {
    let prefix = if selected { " ▶ " } else { "   " };
    let bg = if selected { SEL_BG } else { CARD };
    Line::from(vec![
        Span::styled(
            format!("{prefix}{label:<16} "),
            Style::default()
                .bg(bg)
                .fg(if selected { Color::White } else { MUTED })
                .add_modifier(if selected { Modifier::BOLD } else { Modifier::empty() }),
        ),
        Span::styled(value, Style::default().bg(bg).fg(val_col)),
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
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    fn render_to_buf(app: &AppState) -> ratatui::buffer::Buffer {
        let backend = TestBackend::new(110, 32);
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

        let s = sel_row(true, "Test", "Val".into(), OK);
        let u = sel_row(false, "Test", "Val".into(), OK);
        assert!(s.to_string().starts_with(" ▶ Test"));
        assert!(u.to_string().starts_with("   Test"));
    }

    #[test]
    fn renders_telemetry_thresholds_and_fan_bars() {
        let mut app = AppState::new();
        app.cpu_temp = Some(85.0);
        app.fan_rpms = [Some(3000), Some(6000), Some(0)];
        app.active_profile = "performance".into();
        app.status_msg = "OK_TEST".into();

        let buf = render_to_buf(&app);
        let txt = buf_to_string(&buf);
        assert!(txt.contains("CPU TEMP"));
        assert!(txt.contains("85.0°C"));
        assert_eq!(find_cell_fg(&buf, "85.0°C"), Some(ACCENT));
        assert!(txt.contains("3000 RPM"));
        assert!(txt.contains("6000 RPM"));
        assert!(txt.contains("0 RPM"));
        assert!(txt.contains("██████░░░░░░")); // 3000/6000 = 0.5 of width 12
        assert!(txt.contains("OK_TEST"));
        assert!(txt.contains("q: salir"));
        assert_eq!(find_cell_bg(&buf, "[3] Turbo"), Some(ACCENT));
        assert_eq!(find_cell_fg(&buf, "[1] Silencioso"), Some(MUTED));

        // Boundary 70.0°C -> WARN; 69.9°C -> OK
        app.cpu_temp = Some(70.0);
        let buf_warn = render_to_buf(&app);
        assert_eq!(find_cell_fg(&buf_warn, "70.0°C"), Some(WARN));

        app.cpu_temp = Some(69.9);
        let buf_ok = render_to_buf(&app);
        assert_eq!(find_cell_fg(&buf_ok, "69.9°C"), Some(OK));

        // Header + cpu_temp / 100.0 bar (isolated from fan bars)
        app.cpu_temp = Some(50.0);
        app.fan_rpms = [None, None, None];
        app.daemon_online = true;
        let buf_half = render_to_buf(&app);
        let txt_half = buf_to_string(&buf_half);
        assert!(txt_half.contains("ROG STRIX G16"));
        assert!(txt_half.contains("DAEMON OK"));
        assert!(txt_half.contains("██████░░░░░░"));
    }

    #[test]
    fn renders_aura_tab_leds_and_presets() {
        let mut app = AppState::new();
        app.tab = ActiveTab::Aura;
        app.global_rgb = [0xff, 0x00, 0x33];
        app.aura_target = AuraTarget::Led(0);
        app.led_rgb[0] = [200, 200, 1]; // sum = 401 > 400 -> dark fg
        app.led_rgb[1] = [200, 200, 0]; // sum = 400 <= 400 -> White fg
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
        assert!(txt.contains("VISTA PREVIA TRUECOLOR"));
        assert!(txt.contains("▶ Slot 1:"));
        assert!(txt.contains(" 8 LEDs"));
        assert!(txt.contains("#00ff00 (breathe)"));
        assert!(txt.contains("#112233 (pulse)"));

        let s0 = LED_SHORT[0].trim();
        let s1 = LED_SHORT[1].trim();
        assert!(txt.contains(&format!("[{s0}]")));
        assert_eq!(find_cell_fg(&buf, &format!("[{s0}]")), Some(Color::Rgb(15, 18, 25)));
        assert_eq!(find_cell_fg(&buf, &format!(" {s1} ")), Some(Color::White));
    }

    #[test]
    fn renders_power_and_fans_tabs_selections_and_bars() {
        let mut app = AppState::new();
        app.tab = ActiveTab::Power;
        app.charge_limit = 100; // full bar, so only sliders[0] produces 50% bar
        app.sliders[0].value = 75; // (75-30)/(120-30) = 45/90 = 0.5 -> 10 filled of 20
        for s in app.sliders.iter_mut().skip(1) {
            s.value = s.min;
        }
        app.pending_reboot = true;

        let expected = [
            (0usize, " ▶ Límite batería"),
            (1, " ▶ CPU PL1 (SPL)"),
            (2, " ▶ CPU PL2 (SPPT)"),
            (6, " ▶ Panel Overdrive"),
            (7, " ▶ Boot Sound"),
            (8, " ▶ GPU MUX (reboot)"),
        ];
        for (row, marker) in expected {
            app.power_row = row;
            let buf = render_to_buf(&app);
            let txt = buf_to_string(&buf);
            assert!(txt.contains("POTENCIA, BATERÍA Y GPU MUX"));
            assert!(txt.contains("pending_reboot=1"));
            assert!(txt.contains("██████████░░░░░░░░░░"), "slider 0 bar missing for row {row}");
            assert!(txt.contains(marker), "expected '{marker}' for power_row={row}");
        }

        app.tab = ActiveTab::Fans;
        app.fan_channel_idx = 1;
        app.fan_point_idx = 1;
        let buf = render_to_buf(&app);
        let txt = buf_to_string(&buf);
        assert!(txt.contains("CURVA VENTILADOR: GPU"));
        assert_eq!(find_cell_bg(&buf, "P2:"), Some(ACCENT));
        assert_ne!(find_cell_bg(&buf, "P1:"), Some(ACCENT));
    }

    #[test]
    fn renders_all_three_tabs_without_panic() {
        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = AppState::new();
        for tab in [ActiveTab::Aura, ActiveTab::Power, ActiveTab::Fans] {
            app.tab = tab;
            terminal.draw(|f| draw(f, &app)).unwrap();
        }
    }
}
