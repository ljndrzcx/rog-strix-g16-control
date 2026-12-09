use super::evdev::{KEY_F23, KEY_LEFTMETA, KEY_LEFTSHIFT, KEY_RIGHTCTRL};

/// Evento de tecla de salida tras pasar por el remapeador de Copilot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyOut {
    pub code: u16,
    pub value: i32, // 0=up, 1=down, 2=repeat
}

/// Máquina de estados que detecta el acorde hardware de la tecla Copilot
/// (`KEY_LEFTMETA + KEY_LEFTSHIFT + KEY_F23`) y lo convierte en `KEY_RIGHTCTRL`.
///
/// Diseño conservador:
/// - No introduce latencia en escritura normal: `LEFTMETA` y `LEFTSHIFT` pasan
///   normalmente, y solo si llega `KEY_F23` mientras ambos están abajo se sueltan
///   los modificadores sintéticos y se pulsa `KEY_RIGHTCTRL`.
/// - Soporta combinaciones como `Copilot+C`, `Copilot+V`, `Copilot+Flechas`.
#[derive(Debug, Default)]
pub struct CopilotMapper {
    lmeta_down: bool,
    lshift_down: bool,
    copilot_active: bool,
    swallow_lmeta_up: bool,
    swallow_lshift_up: bool,
}

impl CopilotMapper {
    pub fn new() -> Self {
        Self::default()
    }

    /// Procesa un lote completo de teclas entre `SYN_REPORT`s.
    /// Si el teclado envía el acorde Copilot completo (`125+42+193 DOWN`) en el mismo frame,
    /// evita emitir `LEFTMETA`/`LEFTSHIFT` intermedios para no disparar el launcher del escritorio.
    pub fn process_frame(&mut self, events: &[(u16, i32)]) -> Vec<KeyOut> {
        let has_copilot_down = events.contains(&(KEY_LEFTMETA, 1))
            && events.contains(&(KEY_LEFTSHIFT, 1))
            && events.contains(&(KEY_F23, 1));
        if has_copilot_down && !self.copilot_active {
            self.lmeta_down = true;
            self.lshift_down = true;
            self.copilot_active = true;
            self.swallow_lmeta_up = true;
            self.swallow_lshift_up = true;
            let mut out = vec![KeyOut { code: KEY_RIGHTCTRL, value: 1 }];
            for &(c, v) in events {
                if !matches!((c, v), (KEY_LEFTMETA, 1) | (KEY_LEFTSHIFT, 1) | (KEY_F23, 1)) {
                    out.extend(self.process(c, v));
                }
            }
            return out;
        }

        let mut out = Vec::new();
        for &(c, v) in events {
            out.extend(self.process(c, v));
        }
        out
    }

    pub fn process(&mut self, code: u16, value: i32) -> Vec<KeyOut> {
        let mut out = Vec::new();

        match (code, value) {
            (KEY_LEFTMETA, 1) => {
                self.lmeta_down = true;
                out.push(KeyOut { code, value: 1 });
            }
            (KEY_LEFTSHIFT, 1) => {
                self.lshift_down = true;
                out.push(KeyOut { code, value: 1 });
            }
            (KEY_F23, 1) if self.lmeta_down && self.lshift_down && !self.copilot_active => {
                // Acorde Copilot detectado: soltar LMeta+LShift sintéticos y bajar RCtrl.
                self.copilot_active = true;
                self.swallow_lmeta_up = true;
                self.swallow_lshift_up = true;
                out.push(KeyOut { code: KEY_LEFTSHIFT, value: 0 });
                out.push(KeyOut { code: KEY_LEFTMETA, value: 0 });
                out.push(KeyOut { code: KEY_RIGHTCTRL, value: 1 });
            }
            (KEY_F23, 2) if self.copilot_active => {
                // Suprimir autorepeat de F23 mientras Copilot actúa como RCtrl.
            }
            (KEY_F23, 0) if self.copilot_active => {
                self.copilot_active = false;
                out.push(KeyOut { code: KEY_RIGHTCTRL, value: 0 });
            }
            (KEY_LEFTMETA, 0) => {
                self.lmeta_down = false;
                if self.swallow_lmeta_up {
                    self.swallow_lmeta_up = false;
                } else {
                    out.push(KeyOut { code, value: 0 });
                }
            }
            (KEY_LEFTSHIFT, 0) => {
                self.lshift_down = false;
                if self.swallow_lshift_up {
                    self.swallow_lshift_up = false;
                } else {
                    out.push(KeyOut { code, value: 0 });
                }
            }
            // Si algún firmware envía solo F23 sin modificadores, también lo mapeamos a RCtrl.
            (KEY_F23, 1) => {
                self.copilot_active = true;
                out.push(KeyOut { code: KEY_RIGHTCTRL, value: 1 });
            }
            (KEY_F23, 0) => {
                self.copilot_active = false;
                out.push(KeyOut { code: KEY_RIGHTCTRL, value: 0 });
            }
            _ => {
                out.push(KeyOut { code, value });
            }
        }

        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remaps_copilot_chord_to_right_ctrl_with_combo() {
        let mut m = CopilotMapper::new();
        assert_eq!(m.process(KEY_LEFTMETA, 1), vec![KeyOut { code: KEY_LEFTMETA, value: 1 }]);
        assert_eq!(m.process(KEY_LEFTSHIFT, 1), vec![KeyOut { code: KEY_LEFTSHIFT, value: 1 }]);
        assert_eq!(
            m.process(KEY_F23, 1),
            vec![
                KeyOut { code: KEY_LEFTSHIFT, value: 0 },
                KeyOut { code: KEY_LEFTMETA, value: 0 },
                KeyOut { code: KEY_RIGHTCTRL, value: 1 },
            ]
        );
        // Pulsar C (code 46) mientras Copilot está abajo -> pasa como Ctrl+C
        assert_eq!(m.process(46, 1), vec![KeyOut { code: 46, value: 1 }]);
        assert_eq!(m.process(46, 0), vec![KeyOut { code: 46, value: 0 }]);
        // Soltar Copilot
        assert_eq!(m.process(KEY_F23, 0), vec![KeyOut { code: KEY_RIGHTCTRL, value: 0 }]);
        assert_eq!(m.process(KEY_LEFTSHIFT, 0), vec![]);
        assert_eq!(m.process(KEY_LEFTMETA, 0), vec![]);
    }

    #[test]
    fn preserves_normal_super_shift_shortcuts() {
        let mut m = CopilotMapper::new();
        assert_eq!(m.process(KEY_LEFTMETA, 1), vec![KeyOut { code: KEY_LEFTMETA, value: 1 }]);
        assert_eq!(m.process(KEY_LEFTSHIFT, 1), vec![KeyOut { code: KEY_LEFTSHIFT, value: 1 }]);
        assert_eq!(m.process(46, 1), vec![KeyOut { code: 46, value: 1 }]);
        assert_eq!(m.process(KEY_LEFTSHIFT, 0), vec![KeyOut { code: KEY_LEFTSHIFT, value: 0 }]);
        assert_eq!(m.process(KEY_LEFTMETA, 0), vec![KeyOut { code: KEY_LEFTMETA, value: 0 }]);
    }

    #[test]
    fn handles_g614pr_captured_frame_without_leaking_super() {
        let mut m = CopilotMapper::new();
        // Captura real en G614PR: DOWN 125,42,193 -> UP 125,42,193
        assert_eq!(
            m.process_frame(&[(KEY_LEFTMETA, 1), (KEY_LEFTSHIFT, 1), (KEY_F23, 1)]),
            vec![KeyOut { code: KEY_RIGHTCTRL, value: 1 }]
        );
        assert_eq!(
            m.process_frame(&[(KEY_LEFTMETA, 0), (KEY_LEFTSHIFT, 0), (KEY_F23, 0)]),
            vec![KeyOut { code: KEY_RIGHTCTRL, value: 0 }]
        );
    }
}

#[cfg(test)]
mod more_tests {
    use super::*;

    const fn k(code: u16, value: i32) -> KeyOut {
        KeyOut { code, value }
    }

    #[test]
    fn bare_f23_maps_to_right_ctrl() {
        let mut m = CopilotMapper::new();
        assert_eq!(m.process(KEY_F23, 1), [k(KEY_RIGHTCTRL, 1)]);
        assert_eq!(m.process(KEY_F23, 2), []);
        assert_eq!(m.process(KEY_F23, 0), [k(KEY_RIGHTCTRL, 0)]);
        // Sin Copilot activo, el autorepeat y un release suelto de F23 pasan/mapean tal cual.
        assert_eq!(m.process(KEY_F23, 2), [k(KEY_F23, 2)]);
        assert_eq!(m.process(KEY_F23, 0), [k(KEY_RIGHTCTRL, 0)]);
    }

    #[test]
    fn f23_with_one_modifier_is_not_the_chord() {
        let mut m = CopilotMapper::new();
        assert_eq!(m.process(KEY_LEFTMETA, 1), [k(KEY_LEFTMETA, 1)]);
        assert_eq!(m.process(KEY_F23, 1), [k(KEY_RIGHTCTRL, 1)]);
        assert_eq!(m.process(KEY_F23, 0), [k(KEY_RIGHTCTRL, 0)]);
        assert_eq!(m.process(KEY_LEFTMETA, 0), [k(KEY_LEFTMETA, 0)]);
        let mut s = CopilotMapper::new();
        s.process(KEY_LEFTSHIFT, 1);
        assert_eq!(s.process(KEY_F23, 1), [k(KEY_RIGHTCTRL, 1)]);
        assert_eq!(s.process(KEY_LEFTSHIFT, 0), [k(KEY_LEFTSHIFT, 0)]);
    }

    #[test]
    fn second_chord_while_active_is_not_retriggered() {
        let mut m = CopilotMapper::new();
        m.process(KEY_LEFTMETA, 1);
        m.process(KEY_LEFTSHIFT, 1);
        m.process(KEY_F23, 1);
        assert_eq!(m.process(KEY_F23, 1), [k(KEY_RIGHTCTRL, 1)]);
        assert_eq!(m.process(KEY_F23, 2), []);
    }

    #[test]
    fn frame_chord_forwards_other_keys_and_ignores_when_active() {
        let mut m = CopilotMapper::new();
        let out = m.process_frame(&[(KEY_LEFTMETA, 1), (KEY_LEFTSHIFT, 1), (KEY_F23, 1), (46, 1)]);
        assert_eq!(out, [k(KEY_RIGHTCTRL, 1), k(46, 1)]);
        // Ya activo: el mismo frame no vuelve a emitir RCtrl; los modificadores pasan uno a uno.
        let again = m.process_frame(&[(KEY_LEFTMETA, 1), (KEY_LEFTSHIFT, 1), (KEY_F23, 1)]);
        assert_eq!(again, [k(KEY_LEFTMETA, 1), k(KEY_LEFTSHIFT, 1), k(KEY_RIGHTCTRL, 1)]);
        // Frame parcial: no es acorde.
        let mut p = CopilotMapper::new();
        assert_eq!(p.process_frame(&[(KEY_LEFTMETA, 1), (KEY_F23, 1)]), [k(KEY_LEFTMETA, 1), k(KEY_RIGHTCTRL, 1)]);
        let mut q = CopilotMapper::new();
        assert_eq!(q.process_frame(&[(KEY_LEFTSHIFT, 1), (KEY_F23, 1)]), [k(KEY_LEFTSHIFT, 1), k(KEY_RIGHTCTRL, 1)]);
        let mut z = CopilotMapper::new();
        assert_eq!(z.process_frame(&[(KEY_LEFTMETA, 1), (KEY_LEFTSHIFT, 1)]), [k(KEY_LEFTMETA, 1), k(KEY_LEFTSHIFT, 1)]);
    }
}
