pub mod render;
pub mod state;

use std::io;
use std::time::{Duration, Instant};

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;

use self::state::{
    ActiveTab, AppState, AuraTarget, AURA_MODES, AURA_SPEEDS, AURA_ZONES, QUICK_COLORS,
};

pub fn run_tui() -> io::Result<()> {
    // Restaurar terminal incluso ante panic.
    let orig_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen);
        orig_hook(info);
    }));

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let mut app = AppState::new();
    let mut last_telemetry = Instant::now();

    let res = loop {
        if let Err(e) = terminal.draw(|f| render::draw(f, &app)) {
            break Err(e);
        }

        if event::poll(Duration::from_millis(50))? {
            if let Event::Key(key) = event::read()? {
                if key.kind == KeyEventKind::Press {
                    handle_key(&mut app, key);
                }
            }
        }

        app.flush_live_rgb_if_due();

        if last_telemetry.elapsed() >= Duration::from_millis(1500) {
            app.refresh_telemetry();
            last_telemetry = Instant::now();
        }

        if app.should_quit {
            break Ok(());
        }
    };

    let _ = disable_raw_mode();
    let _ = execute!(terminal.backend_mut(), LeaveAlternateScreen);
    let _ = terminal.show_cursor();
    res
}

fn handle_key(app: &mut AppState, key: KeyEvent) {
    // Atajos globales
    match key.code {
        KeyCode::Char('q') | KeyCode::Esc => {
            app.should_quit = true;
            return;
        }
        KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            app.should_quit = true;
            return;
        }
        KeyCode::Tab => {
            app.tab = app.tab.next();
            return;
        }
        KeyCode::BackTab => {
            app.tab = app.tab.prev();
            return;
        }
        KeyCode::F(1) => {
            app.tab = ActiveTab::Aura;
            return;
        }
        KeyCode::F(2) => {
            app.tab = ActiveTab::Power;
            return;
        }
        KeyCode::F(3) => {
            app.tab = ActiveTab::Fans;
            return;
        }
        KeyCode::Char('1') => {
            app.set_profile("quiet");
            return;
        }
        KeyCode::Char('2') => {
            app.set_profile("balanced");
            return;
        }
        KeyCode::Char('3') => {
            app.set_profile("performance");
            return;
        }
        _ => {}
    }

    match app.tab {
        ActiveTab::Aura => handle_aura_key(app, key),
        ActiveTab::Power => handle_power_key(app, key),
        ActiveTab::Fans => handle_fans_key(app, key),
    }
}

fn handle_aura_key(app: &mut AppState, key: KeyEvent) {
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
    let rgb_step: i16 = if shift { 15 } else { 5 };

    match key.code {
        KeyCode::Up | KeyCode::Char('k') => {
            app.aura_row = if app.aura_row == 0 { 9 } else { app.aura_row - 1 };
        }
        KeyCode::Down | KeyCode::Char('j') => {
            app.aura_row = (app.aura_row + 1) % 10;
        }
        KeyCode::Left | KeyCode::Char('h') => adjust_aura_row(app, -1, -rgb_step),
        KeyCode::Right | KeyCode::Char('l') if app.aura_row != 10 => {
            if key.code == KeyCode::Char('l') {
                // 'l' aplica LampArray sólido directamente
                let [r, g, b] = app.global_rgb;
                app.last_rgb_kind = "lamparray".into();
                app.run_cmd(&format!("aura lamparray {r:02x}{g:02x}{b:02x} 255"));
            } else {
                adjust_aura_row(app, 1, rgb_step);
            }
        }
        KeyCode::Char('m') => {
            app.last_rgb_kind = "leds8".into();
            let cmd = app.leds_cmd();
            app.run_cmd(&cmd);
        }
        KeyCode::Char('s') => {
            app.save_preset(app.preset_slot_idx);
        }
        KeyCode::Enter => match app.aura_row {
            8 => {
                let rgb = QUICK_COLORS[app.quick_color_idx].1;
                *app.current_rgb_mut() = rgb;
                app.schedule_live_rgb();
            }
            9 => app.load_preset(app.preset_slot_idx),
            _ => match app.aura_target {
                AuraTarget::Global => {
                    app.last_rgb_kind = "aura".into();
                    let cmd = app.aura_cmd();
                    app.run_cmd(&cmd);
                }
                AuraTarget::Led(_) => {
                    app.last_rgb_kind = "leds8".into();
                    let cmd = app.leds_cmd();
                    app.run_cmd(&cmd);
                }
            },
        },
        _ => {}
    }
}

fn adjust_aura_row(app: &mut AppState, dir: i32, rgb_delta: i16) {
    match app.aura_row {
        0 => {
            let next = (app.kbd_brightness as i32 + dir).clamp(0, 3) as u8;
            if next != app.kbd_brightness {
                app.kbd_brightness = next;
                app.run_cmd(&format!("aura brightness {next}"));
            }
        }
        1 => {
            // Ciclar Global -> LED 0..7 -> Global
            let cur: i32 = match app.aura_target {
                AuraTarget::Global => 0,
                AuraTarget::Led(i) => (i as i32) + 1,
            };
            let next = (cur + dir).rem_euclid(9);
            app.aura_target = if next == 0 {
                AuraTarget::Global
            } else {
                AuraTarget::Led((next - 1) as usize)
            };
        }
        2..=4 => {
            let ch = app.aura_row - 2;
            let rgb = app.current_rgb_mut();
            rgb[ch] = (rgb[ch] as i16 + rgb_delta).clamp(0, 255) as u8;
            app.schedule_live_rgb();
        }
        5 => {
            app.mode_idx = (app.mode_idx as i32 + dir).rem_euclid(AURA_MODES.len() as i32) as usize;
            app.aura_target = AuraTarget::Global;
            app.schedule_live_rgb();
        }
        6 => {
            app.speed_idx = (app.speed_idx as i32 + dir).rem_euclid(AURA_SPEEDS.len() as i32) as usize;
            app.aura_target = AuraTarget::Global;
            app.schedule_live_rgb();
        }
        7 => {
            app.zone_idx = (app.zone_idx as i32 + dir).rem_euclid(AURA_ZONES.len() as i32) as usize;
            app.aura_target = AuraTarget::Global;
            app.schedule_live_rgb();
        }
        8 => {
            app.quick_color_idx =
                (app.quick_color_idx as i32 + dir).rem_euclid(QUICK_COLORS.len() as i32) as usize;
        }
        9 => {
            app.preset_slot_idx = (app.preset_slot_idx as i32 + dir).rem_euclid(3) as usize;
        }
        _ => {}
    }
}

fn handle_power_key(app: &mut AppState, key: KeyEvent) {
    match key.code {
        KeyCode::Up | KeyCode::Char('k') => {
            app.power_row = if app.power_row == 0 { 8 } else { app.power_row - 1 };
        }
        KeyCode::Down | KeyCode::Char('j') => {
            app.power_row = (app.power_row + 1) % 9;
        }
        KeyCode::Left => adjust_power_row(app, -1),
        KeyCode::Right => adjust_power_row(app, 1),
        KeyCode::Char('a') => app.apply_all_power(),
        KeyCode::Enter | KeyCode::Char(' ') => match app.power_row {
            0 => {
                let lim = app.charge_limit;
                app.run_cmd(&format!("battery limit {lim}"));
            }
            1..=5 => {
                let s = &app.sliders[app.power_row - 1];
                let cmd = format!("power set {} {}", s.attr, s.value);
                app.run_cmd(&cmd);
            }
            6 => {
                app.panel_overdrive = !app.panel_overdrive;
                let v = if app.panel_overdrive { 1 } else { 0 };
                app.run_cmd(&format!("power set panel_overdrive {v}"));
            }
            7 => {
                app.boot_sound = !app.boot_sound;
                let v = if app.boot_sound { 1 } else { 0 };
                app.run_cmd(&format!("power set boot_sound {v}"));
            }
            8 => {
                let mode = if app.gpu_mux_hybrid { "hybrid" } else { "dedicated" };
                app.run_cmd(&format!("mux set {mode}"));
                app.refresh_telemetry();
            }
            _ => {}
        },
        _ => {}
    }
}

fn adjust_power_row(app: &mut AppState, dir: i32) {
    match app.power_row {
        0 => {
            app.charge_limit = (app.charge_limit as i32 + dir * 5).clamp(40, 100) as u8;
        }
        1..=5 => {
            let s = &mut app.sliders[app.power_row - 1];
            s.value = (s.value + dir * s.step).clamp(s.min, s.max);
        }
        8 => {
            app.gpu_mux_hybrid = !app.gpu_mux_hybrid;
        }
        _ => {}
    }
}

fn handle_fans_key(app: &mut AppState, key: KeyEvent) {
    let i = app.fan_point_idx;
    match key.code {
        KeyCode::Left => {
            app.fan_point_idx = if i == 0 { 7 } else { i - 1 };
        }
        KeyCode::Right => {
            app.fan_point_idx = (i + 1) % 8;
        }
        KeyCode::Up => {
            app.fan_points[i].1 = (app.fan_points[i].1 + 5).min(100);
        }
        KeyCode::Down => {
            app.fan_points[i].1 = app.fan_points[i].1.saturating_sub(5);
        }
        KeyCode::Char('[') => {
            let lo = if i > 0 { app.fan_points[i - 1].0 } else { 20 };
            app.fan_points[i].0 = app.fan_points[i].0.saturating_sub(1).max(lo);
        }
        KeyCode::Char(']') => {
            let hi = if i < 7 { app.fan_points[i + 1].0 } else { 100 };
            app.fan_points[i].0 = (app.fan_points[i].0 + 1).min(hi);
        }
        KeyCode::Char('f') => {
            app.fan_channel_idx = (app.fan_channel_idx + 1) % 3;
            app.reload_fan_curve();
        }
        KeyCode::Enter => app.apply_fan_curve(),
        KeyCode::Char('r') => {
            app.run_cmd("fan auto");
            app.reload_fan_curve();
        }
        _ => {}
    }
}
