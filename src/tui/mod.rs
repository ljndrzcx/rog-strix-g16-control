pub mod monitor;
pub mod render;
pub mod state;
pub mod theme;

use std::io;
use std::time::{Duration, Instant};

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;

use crate::hid::aura::Rgb;
use crate::protocol::{Command, MuxMode};
use crate::sysfs::profile::PlatformProfile;

use self::state::{
    ActiveTab, AppState, AuraTarget, AURA_MODES, AURA_SPEEDS, AURA_ZONES, QUICK_COLORS,
};

/// How often `rules` is queried from the daemon (not on every frame).
const RULE_POLL: Duration = Duration::from_secs(5);

pub fn run_tui() -> io::Result<()> {
    // Restore the terminal even on panic.
    let orig_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen);
        orig_hook(info);
    }));

    enable_raw_mode()?;
    // From here on every error must undo raw mode (and the alternate screen) before returning.
    let undo = |e: io::Error| {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen);
        e
    };
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen).map_err(undo)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend).map_err(undo)?;

    let mut app = AppState::new();
    let mut last_telemetry = Instant::now();
    let mut last_theme_check = Instant::now();
    let mut last_rule_check = Instant::now() - RULE_POLL;

    let res = loop {
        if let Err(e) = terminal.draw(|f| render::draw(f, &app)) {
            break Err(e);
        }

        // Sin `?`: un error de lectura (pty cerrado) debe pasar por el reseteo de la terminal de abajo.
        match event::poll(Duration::from_millis(50)) {
            Ok(true) => match event::read() {
                Ok(Event::Key(key)) if key.kind == KeyEventKind::Press => handle_key(&mut app, key),
                Ok(_) => {}
                Err(e) => break Err(e),
            },
            Ok(false) => {}
            Err(e) => break Err(e),
        }

        app.flush_live_rgb_if_due();

        if last_theme_check.elapsed() >= Duration::from_millis(500) {
            app.refresh_theme();
            last_theme_check = Instant::now();
        }

        if last_telemetry.elapsed() >= Duration::from_millis(1500) {
            app.refresh_telemetry();
            app.sample_monitor();
            last_telemetry = Instant::now();
        }

        if last_rule_check.elapsed() >= RULE_POLL {
            app.refresh_rule();
            last_rule_check = Instant::now();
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
    // Global shortcuts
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
            app.cycle_tab(1);
            return;
        }
        KeyCode::BackTab => {
            app.cycle_tab(-1);
            return;
        }
        KeyCode::F(n @ 1..=4) => {
            app.goto_tab(n as usize - 1);
            return;
        }
        KeyCode::Char(c @ '1'..='3') => {
            let (id, p) = [
                ("quiet", PlatformProfile::Quiet),
                ("balanced", PlatformProfile::Balanced),
                ("performance", PlatformProfile::Performance),
            ][c as usize - '1' as usize];
            if app.profile_available(id) {
                app.set_profile(p);
            }
            return;
        }
        _ => {}
    }

    match app.tab {
        ActiveTab::Aura => handle_aura_key(app, key),
        ActiveTab::Power => handle_power_key(app, key),
        ActiveTab::Fans => handle_fans_key(app, key),
        ActiveTab::Monitor => {}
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
        KeyCode::Right | KeyCode::Char('l') => {
            if key.code == KeyCode::Char('l') {
                // 'l' applies a solid LampArray directly
                let [r, g, b] = app.global_rgb;
                app.last_rgb_kind = "lamparray".into();
                app.run_cmd(&Command::AuraLampArray { color: Rgb { r, g, b }, intensity: 255 });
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
                app.run_cmd(&Command::AuraBrightness(next));
            }
        }
        1 => {
            // Cycle Global -> LED 0..7 -> Global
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
        KeyCode::Up | KeyCode::Char('k') => app.step_power_row(-1),
        KeyCode::Down | KeyCode::Char('j') => app.step_power_row(1),
        KeyCode::Left => adjust_power_row(app, -1),
        KeyCode::Right => adjust_power_row(app, 1),
        KeyCode::Char('a') => app.apply_all_power(),
        KeyCode::Enter | KeyCode::Char(' ') => match app.power_row {
            0 => {
                let lim = app.charge_limit;
                app.run_cmd(&Command::BatteryLimit(lim));
            }
            1..=5 => {
                let s = &app.sliders[app.power_row - 1];
                let cmd = Command::PowerSet { attr: s.attr.to_string(), value: s.value };
                app.run_cmd(&cmd);
            }
            6 => {
                // Se cambia en pantalla solo si el daemon lo aplicó: `refresh_telemetry` no relee este atributo.
                let on = !app.panel_overdrive;
                app.run_cmd(&Command::PowerSet { attr: "panel_overdrive".into(), value: i32::from(on) });
                if !app.status_is_err {
                    app.panel_overdrive = on;
                }
            }
            7 => {
                // Se cambia en pantalla solo si el daemon lo aplicó: `refresh_telemetry` no relee este atributo.
                let on = !app.boot_sound;
                app.run_cmd(&Command::PowerSet { attr: "boot_sound".into(), value: i32::from(on) });
                if !app.status_is_err {
                    app.boot_sound = on;
                }
            }
            8 => {
                let mode = if app.gpu_mux_hybrid { MuxMode::Hybrid } else { MuxMode::Dedicated };
                app.run_cmd(&Command::MuxSet(mode));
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
            app.fan_channel_idx = (app.fan_channel_idx + 1) % app.fan_channels().len().max(1);
            app.reload_fan_curve();
        }
        KeyCode::Enter => app.apply_fan_curve(),
        KeyCode::Char('r') => {
            app.run_cmd(&Command::FanAuto);
            app.reload_fan_curve();
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sysfs::fake::FakeRoot;
    use std::cell::RefCell;

    thread_local! {
        static SENT: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    fn record(cmd: &Command) -> Result<String, String> {
        SENT.with(|s| s.borrow_mut().push(cmd.to_string()));
        Ok(cmd.to_string())
    }

    fn sent() -> Vec<String> {
        SENT.with(|s| s.borrow_mut().drain(..).collect())
    }

    fn app() -> (FakeRoot, AppState) {
        let r = FakeRoot::new();
        let mut a = AppState::new();
        a.caps = state::full_caps();
        a.tab = ActiveTab::Aura;
        a.apply_caps();
        a.cmd_runner = record;
        a.presets_path = r.path("/presets.json");
        sent();
        (r, a)
    }

    fn key(a: &mut AppState, code: KeyCode) {
        handle_key(a, KeyEvent::new(code, KeyModifiers::NONE));
    }

    fn shift(a: &mut AppState, code: KeyCode) {
        handle_key(a, KeyEvent::new(code, KeyModifiers::SHIFT));
    }

    #[test]
    fn global_shortcuts() {
        let (_r, mut a) = app();
        key(&mut a, KeyCode::Char('c'));
        assert!(!a.should_quit);
        handle_key(&mut a, KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert!(a.should_quit);
        for quit in [KeyCode::Char('q'), KeyCode::Esc] {
            let (_r, mut b) = app();
            key(&mut b, quit);
            assert!(b.should_quit);
        }
        key(&mut a, KeyCode::Tab);
        assert_eq!(a.tab, ActiveTab::Power);
        key(&mut a, KeyCode::BackTab);
        key(&mut a, KeyCode::BackTab);
        assert_eq!(a.tab, ActiveTab::Monitor, "Aura -> Monitor when going back (the cycle includes Monitor)");
        for (f, t) in [(2, ActiveTab::Power), (3, ActiveTab::Fans), (1, ActiveTab::Aura)] {
            key(&mut a, KeyCode::F(f));
            assert_eq!(a.tab, t);
        }
        key(&mut a, KeyCode::F(4));
        assert_eq!(a.tab, ActiveTab::Monitor);
        key(&mut a, KeyCode::F(5));
        key(&mut a, KeyCode::F(1));
        assert_eq!(a.tab, ActiveTab::Aura);
        for (c, p) in [('1', "quiet"), ('2', "balanced"), ('3', "performance")] {
            key(&mut a, KeyCode::Char(c));
            assert_eq!(sent(), [format!("profile set {p}")]);
        }
        assert_eq!(a.tab, ActiveTab::Aura);
    }

    #[test]
    fn aura_navigation_wraps() {
        let (_r, mut a) = app();
        key(&mut a, KeyCode::Up);
        assert_eq!(a.aura_row, 9);
        key(&mut a, KeyCode::Char('j'));
        assert_eq!(a.aura_row, 0);
        key(&mut a, KeyCode::Down);
        assert_eq!(a.aura_row, 1);
        key(&mut a, KeyCode::Char('k'));
        assert_eq!(a.aura_row, 0);
        key(&mut a, KeyCode::Char('x'));
        assert_eq!(a.aura_row, 0);
        assert!(sent().is_empty());
    }

    #[test]
    fn aura_brightness_and_target_rows() {
        let (_r, mut a) = app();
        a.kbd_brightness = 2;
        key(&mut a, KeyCode::Right);
        assert_eq!((a.kbd_brightness, sent()), (3, vec!["aura brightness 3".to_string()]));
        key(&mut a, KeyCode::Right);
        assert_eq!((a.kbd_brightness, sent().len()), (3, 0));
        for _ in 0..3 {
            key(&mut a, KeyCode::Char('h'));
        }
        assert_eq!(a.kbd_brightness, 0);
        key(&mut a, KeyCode::Left);
        assert_eq!((a.kbd_brightness, sent().len()), (0, 3));

        a.aura_row = 1;
        key(&mut a, KeyCode::Left);
        assert_eq!(a.aura_target, AuraTarget::Led(7));
        key(&mut a, KeyCode::Right);
        assert_eq!(a.aura_target, AuraTarget::Global);
        key(&mut a, KeyCode::Right);
        assert_eq!(a.aura_target, AuraTarget::Led(0));
        key(&mut a, KeyCode::Right);
        assert_eq!(a.aura_target, AuraTarget::Led(1));
        key(&mut a, KeyCode::Left);
        key(&mut a, KeyCode::Left);
        assert_eq!(a.aura_target, AuraTarget::Global);
    }

    #[test]
    fn aura_color_channels_step_and_clamp() {
        let (_r, mut a) = app();
        a.global_rgb = [10, 250, 3];
        a.aura_row = 2;
        key(&mut a, KeyCode::Right);
        assert_eq!(a.global_rgb[0], 15);
        shift(&mut a, KeyCode::Right);
        assert_eq!(a.global_rgb[0], 30);
        shift(&mut a, KeyCode::Left);
        assert_eq!(a.global_rgb[0], 15);
        a.aura_row = 3;
        shift(&mut a, KeyCode::Right);
        assert_eq!(a.global_rgb[1], 255);
        a.aura_row = 4;
        key(&mut a, KeyCode::Left);
        assert_eq!(a.global_rgb[2], 0);
        assert_eq!(a.pending_rgb_cmd, Some(a.aura_cmd()));
        a.aura_target = AuraTarget::Led(3);
        a.led_rgb[3] = [0, 0, 0];
        a.aura_row = 3;
        key(&mut a, KeyCode::Right);
        assert_eq!(a.led_rgb[3], [0, 5, 0]);
        assert_eq!(a.last_rgb_kind, "leds8");
    }

    #[test]
    fn aura_mode_speed_zone_quick_and_slot_rows() {
        let (_r, mut a) = app();
        a.aura_target = AuraTarget::Led(2);
        for (row, get) in [(5, 0usize), (6, 1), (7, 2)] {
            a.aura_row = row;
            let before = [a.mode_idx, a.speed_idx, a.zone_idx][get];
            key(&mut a, KeyCode::Left);
            let n = [AURA_MODES.len(), AURA_SPEEDS.len(), AURA_ZONES.len()][get];
            assert_eq!([a.mode_idx, a.speed_idx, a.zone_idx][get], (before + n - 1) % n, "row {row}");
            assert_eq!(a.aura_target, AuraTarget::Global);
            key(&mut a, KeyCode::Right);
            assert_eq!([a.mode_idx, a.speed_idx, a.zone_idx][get], before);
            assert!(a.pending_rgb_cmd.take().is_some());
            a.aura_target = AuraTarget::Led(2);
        }
        a.aura_row = 8;
        key(&mut a, KeyCode::Left);
        assert_eq!(a.quick_color_idx, QUICK_COLORS.len() - 1);
        key(&mut a, KeyCode::Right);
        key(&mut a, KeyCode::Right);
        assert_eq!(a.quick_color_idx, 1);
        a.aura_row = 9;
        key(&mut a, KeyCode::Left);
        assert_eq!(a.preset_slot_idx, 2);
        key(&mut a, KeyCode::Right);
        assert_eq!(a.preset_slot_idx, 0);
        assert!(sent().is_empty());
    }

    #[test]
    fn aura_action_keys() {
        let (r, mut a) = app();
        a.global_rgb = [0xab, 0x01, 0x02];
        a.aura_row = 3;
        key(&mut a, KeyCode::Char('l'));
        assert_eq!((sent(), a.last_rgb_kind.as_str()), (vec!["aura lamparray ab0102 255".to_string()], "lamparray"));
        assert_eq!(a.global_rgb, [0xab, 0x01, 0x02]);
        key(&mut a, KeyCode::Char('m'));
        assert_eq!((sent(), a.last_rgb_kind.as_str()), (vec![a.leds_cmd().to_string()], "leds8"));

        a.aura_row = 0;
        a.aura_target = AuraTarget::Global;
        key(&mut a, KeyCode::Enter);
        assert_eq!((sent(), a.last_rgb_kind.as_str()), (vec![a.aura_cmd().to_string()], "aura"));
        a.aura_target = AuraTarget::Led(1);
        key(&mut a, KeyCode::Enter);
        assert_eq!((sent(), a.last_rgb_kind.as_str()), (vec![a.leds_cmd().to_string()], "leds8"));

        a.aura_row = 8;
        a.quick_color_idx = 2;
        key(&mut a, KeyCode::Enter);
        assert_eq!(a.led_rgb[1], QUICK_COLORS[2].1);
        assert_eq!(a.pending_rgb_cmd, Some(a.leds_cmd()));

        a.preset_slot_idx = 1;
        key(&mut a, KeyCode::Char('s'));
        assert!(a.presets[1].is_some() && r.path("/presets.json").exists());
        a.presets[1].as_mut().unwrap().kind = "lamparray".into();
        a.aura_row = 9;
        key(&mut a, KeyCode::Enter);
        assert_eq!(sent(), ["aura lamparray ab0102 255"]);
    }

    #[test]
    fn power_tab_keys() {
        let (_r, mut a) = app();
        a.tab = ActiveTab::Power;
        key(&mut a, KeyCode::Up);
        assert_eq!(a.power_row, 8);
        key(&mut a, KeyCode::Down);
        assert_eq!(a.power_row, 0);
        key(&mut a, KeyCode::Char('j'));
        key(&mut a, KeyCode::Char('k'));
        assert_eq!(a.power_row, 0);

        a.charge_limit = 80;
        key(&mut a, KeyCode::Right);
        assert_eq!(a.charge_limit, 85);
        for _ in 0..5 {
            key(&mut a, KeyCode::Right);
        }
        assert_eq!(a.charge_limit, 100);
        a.charge_limit = 42;
        key(&mut a, KeyCode::Left);
        assert_eq!(a.charge_limit, 40);
        key(&mut a, KeyCode::Enter);
        assert_eq!(sent(), ["battery limit 40"]);

        a.power_row = 1;
        let s0 = a.sliders[0].clone();
        key(&mut a, KeyCode::Left);
        assert_eq!(a.sliders[0].value, (s0.value - s0.step).clamp(s0.min, s0.max));
        a.sliders[0].value = a.sliders[0].max;
        key(&mut a, KeyCode::Right);
        assert_eq!(a.sliders[0].value, s0.max);
        a.power_row = 5;
        a.sliders[4].value = a.sliders[4].min;
        key(&mut a, KeyCode::Left);
        assert_eq!(a.sliders[4].value, a.sliders[4].min);
        key(&mut a, KeyCode::Char(' '));
        assert_eq!(sent(), [format!("power set {} {}", a.sliders[4].attr, a.sliders[4].min)]);

        a.power_row = 6;
        a.panel_overdrive = false;
        key(&mut a, KeyCode::Left);
        assert!(!a.panel_overdrive);
        key(&mut a, KeyCode::Enter);
        key(&mut a, KeyCode::Enter);
        assert_eq!(sent(), ["power set panel_overdrive 1", "power set panel_overdrive 0"]);
        a.power_row = 7;
        a.boot_sound = true;
        key(&mut a, KeyCode::Enter);
        key(&mut a, KeyCode::Enter);
        assert_eq!(sent(), ["power set boot_sound 0", "power set boot_sound 1"]);
        // Si el daemon responde ERR el interruptor no cambia en pantalla.
        a.cmd_runner = |_| Err("read-only".into());
        for (row, before) in [(6, a.panel_overdrive), (7, a.boot_sound)] {
            a.power_row = row;
            key(&mut a, KeyCode::Enter);
            assert!(a.status_is_err);
            assert_eq!(if row == 6 { a.panel_overdrive } else { a.boot_sound }, before, "row {row}");
        }
        a.cmd_runner = record;

        a.power_row = 8;
        a.gpu_mux_hybrid = false;
        key(&mut a, KeyCode::Right);
        assert!(a.gpu_mux_hybrid);
        key(&mut a, KeyCode::Enter);
        key(&mut a, KeyCode::Left);
        key(&mut a, KeyCode::Enter);
        assert_eq!(sent(), ["mux set hybrid", "mux set dedicated"]);

        key(&mut a, KeyCode::Char('a'));
        assert_eq!(sent().len(), a.sliders.len());
        key(&mut a, KeyCode::Char('z'));
        assert!(sent().is_empty());
    }

    #[test]
    fn fans_tab_keys() {
        let (_r, mut a) = app();
        a.tab = ActiveTab::Fans;
        a.fan_points = [(30, 0), (45, 10), (55, 25), (65, 40), (75, 60), (82, 75), (88, 98), (93, 100)];
        key(&mut a, KeyCode::Left);
        assert_eq!(a.fan_point_idx, 7);
        key(&mut a, KeyCode::Right);
        assert_eq!(a.fan_point_idx, 0);
        key(&mut a, KeyCode::Right);
        assert_eq!(a.fan_point_idx, 1);
        a.fan_point_idx = 4;
        key(&mut a, KeyCode::Left);
        assert_eq!(a.fan_point_idx, 3);
        a.fan_point_idx = 1;

        key(&mut a, KeyCode::Up);
        assert_eq!(a.fan_points[1].1, 15);
        key(&mut a, KeyCode::Down);
        key(&mut a, KeyCode::Down);
        key(&mut a, KeyCode::Down);
        assert_eq!(a.fan_points[1].1, 0);
        a.fan_point_idx = 6;
        key(&mut a, KeyCode::Up);
        assert_eq!(a.fan_points[6].1, 100);

        a.fan_point_idx = 1;
        a.fan_points[1].0 = 31;
        key(&mut a, KeyCode::Char('['));
        assert_eq!(a.fan_points[1].0, 30);
        key(&mut a, KeyCode::Char('['));
        assert_eq!(a.fan_points[1].0, 30);
        a.fan_points[1].0 = 54;
        key(&mut a, KeyCode::Char(']'));
        assert_eq!(a.fan_points[1].0, 55);
        key(&mut a, KeyCode::Char(']'));
        assert_eq!(a.fan_points[1].0, 55);
        a.fan_point_idx = 0;
        a.fan_points[0].0 = 21;
        key(&mut a, KeyCode::Char('['));
        key(&mut a, KeyCode::Char('['));
        assert_eq!(a.fan_points[0].0, 20);
        a.fan_point_idx = 7;
        a.fan_points[7].0 = 99;
        key(&mut a, KeyCode::Char(']'));
        key(&mut a, KeyCode::Char(']'));
        assert_eq!(a.fan_points[7].0, 100);

        key(&mut a, KeyCode::Enter);
        assert_eq!(sent(), [format!("fan set cpu {}", a.fan_curve_spec())]);
        key(&mut a, KeyCode::Char('f'));
        assert_eq!(a.fan_channel_idx, 1);
        assert_eq!(a.fan_points[0], (30, 0), "reloads the curve (fallback without hwmon)");
        key(&mut a, KeyCode::Char('f'));
        key(&mut a, KeyCode::Char('f'));
        assert_eq!(a.fan_channel_idx, 0);
        key(&mut a, KeyCode::Char('r'));
        assert_eq!(sent(), ["fan auto"]);
        key(&mut a, KeyCode::Char('x'));
        assert!(sent().is_empty());
    }
}
