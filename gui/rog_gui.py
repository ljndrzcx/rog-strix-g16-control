#!/usr/bin/env python3
"""
ROG G614 Control — Interfaz nativa Qt6 estilo G-Helper para ASUS ROG Strix G16 (G614PR).
Habla con el daemon `rog-g614d` vía Unix socket (/run/rog-g614d.sock) sin necesidad de sudo
y lee telemetría en vivo directamente desde sysfs/hwmon.
"""

from __future__ import annotations

import json
import os
import socket
import sys
from pathlib import Path
from typing import Optional

from PyQt6.QtCore import QPointF, QRectF, Qt, QTimer, pyqtSignal
from PyQt6.QtGui import QColor, QPainter, QPainterPath, QPen
from PyQt6.QtWidgets import (
    QApplication,
    QCheckBox,
    QColorDialog,
    QComboBox,
    QFrame,
    QGridLayout,
    QHBoxLayout,
    QLabel,
    QMainWindow,
    QPushButton,
    QScrollArea,
    QSlider,
    QTabWidget,
    QVBoxLayout,
    QWidget,
)

SOCKET_PATH = "/run/rog-g614d.sock"
ARMOURY_ROOT = Path("/sys/class/firmware-attributes/asus-armoury/attributes")
PRESETS_PATH = Path.home() / ".config" / "rog-g614" / "rgb_presets.json"


# ---------------------------------------------------------------------------
# Helpers sysfs + cliente Unix socket (rog-g614d)
# ---------------------------------------------------------------------------

def read_text(path: Path) -> Optional[str]:
    try:
        return path.read_text().strip()
    except OSError:
        return None


def find_hwmon(target_name: str) -> Optional[Path]:
    hwmon_root = Path("/sys/class/hwmon")
    if not hwmon_root.exists():
        return None
    for entry in hwmon_root.iterdir():
        if read_text(entry / "name") == target_name:
            return entry
    return None


def read_armoury_attr(name: str) -> Optional[tuple[int, Optional[int], Optional[int]]]:
    d = ARMOURY_ROOT / name
    cur_s = read_text(d / "current_value")
    if cur_s is None:
        return None
    try:
        cur = int(cur_s)
    except ValueError:
        return None
    lo = read_text(d / "min_value")
    hi = read_text(d / "max_value")
    return (
        cur,
        int(lo) if lo and lo.lstrip("-").isdigit() else None,
        int(hi) if hi and hi.lstrip("-").isdigit() else None,
    )


def read_fan_curve(channel: int) -> list[tuple[int, int]]:
    """Lee los 8 puntos (temp_c, pct_0_100) desde hwmon asus_custom_fan_curve."""
    default = [(30, 0), (45, 10), (55, 25), (65, 40), (75, 60), (82, 75), (88, 90), (93, 100)]
    hw = find_hwmon("asus_custom_fan_curve")
    if hw is None:
        return default
    pts: list[tuple[int, int]] = []
    for idx in range(1, 9):
        t_s = read_text(hw / f"pwm{channel}_auto_point{idx}_temp")
        p_s = read_text(hw / f"pwm{channel}_auto_point{idx}_pwm")
        if t_s is None or p_s is None:
            return default
        pts.append((int(t_s), round(int(p_s) * 100 / 255)))
    return pts


def send_daemon_cmd(cmd: str) -> tuple[bool, str]:
    """Envía un comando al daemon rog-g614d por Unix socket."""
    try:
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as s:
            s.settimeout(2.0)
            s.connect(SOCKET_PATH)
            s.sendall((cmd.strip() + "\n").encode("utf-8"))
            chunks: list[bytes] = []
            while True:
                data = s.recv(4096)
                if not data:
                    break
                chunks.append(data)
        resp = b"".join(chunks).decode("utf-8", errors="replace").strip()
        if resp.startswith("OK"):
            return True, resp[2:].strip()
        if resp.startswith("ERR"):
            return False, resp[3:].strip()
        return True, resp
    except OSError as exc:
        return False, f"Daemon no disponible ({exc})"


def daemon_is_online() -> bool:
    return Path(SOCKET_PATH).exists()


def load_rgb_presets(path: Path = PRESETS_PATH) -> list[Optional[dict]]:
    slots: list[Optional[dict]] = [None, None, None]
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
        if isinstance(data, list):
            for i in range(min(3, len(data))):
                if isinstance(data[i], dict):
                    slots[i] = data[i]
    except OSError:
        pass
    except ValueError:
        pass
    return slots


def save_rgb_presets(slots: list[Optional[dict]], path: Path = PRESETS_PATH) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(slots[:3], indent=2), encoding="utf-8")


# ---------------------------------------------------------------------------
# Slider que ignora la rueda del mouse (evita cambios accidentales al scrollear)
# ---------------------------------------------------------------------------

class NoWheelSlider(QSlider):
    def wheelEvent(self, event) -> None:
        event.ignore()


# ---------------------------------------------------------------------------
# Widget interactivo de curva de ventilador (8 puntos arrastrables)
# ---------------------------------------------------------------------------

class FanCurveEditor(QWidget):
    curve_changed = pyqtSignal(list)

    def __init__(self, parent: Optional[QWidget] = None) -> None:
        super().__init__(parent)
        self.setMinimumHeight(185)
        self.points: list[tuple[int, int]] = [
            (30, 0), (45, 10), (55, 25), (65, 40),
            (75, 60), (82, 75), (88, 90), (93, 100),
        ]
        self._dragging: Optional[int] = None
        self.min_temp = 20
        self.max_temp = 100
        self.pad_l, self.pad_r, self.pad_t, self.pad_b = 38, 14, 14, 24

    def set_points(self, pts: list[tuple[int, int]]) -> None:
        if len(pts) == 8:
            self.points = list(pts)
            self.update()

    def to_spec(self) -> str:
        return ",".join(f"{t}:{p}" for t, p in self.points)

    def _plot_rect(self) -> QRectF:
        return QRectF(
            self.pad_l,
            self.pad_t,
            max(10, self.width() - self.pad_l - self.pad_r),
            max(10, self.height() - self.pad_t - self.pad_b),
        )

    def _pt_to_px(self, temp: int, pct: int) -> QPointF:
        r = self._plot_rect()
        x = r.left() + (temp - self.min_temp) / (self.max_temp - self.min_temp) * r.width()
        y = r.bottom() - (pct / 100.0) * r.height()
        return QPointF(x, y)

    def _px_to_pt(self, pos: QPointF) -> tuple[int, int]:
        r = self._plot_rect()
        tx = (pos.x() - r.left()) / r.width()
        ty = (r.bottom() - pos.y()) / r.height()
        temp = round(self.min_temp + max(0.0, min(1.0, tx)) * (self.max_temp - self.min_temp))
        pct = round(max(0.0, min(1.0, ty)) * 100)
        return int(temp), int(pct)

    def paintEvent(self, _event) -> None:
        p = QPainter(self)
        p.setRenderHint(QPainter.RenderHint.Antialiasing)
        r = self._plot_rect()

        # Fondo del gráfico
        p.fillRect(self.rect(), QColor("#151820"))
        p.setPen(QPen(QColor("#282e3d"), 1))
        for pct in (0, 25, 50, 75, 100):
            y = self._pt_to_px(self.min_temp, pct).y()
            p.drawLine(QPointF(r.left(), y), QPointF(r.right(), y))
            p.setPen(QColor("#7d879b"))
            p.drawText(4, int(y + 4), f"{pct}%")
            p.setPen(QPen(QColor("#282e3d"), 1))

        for temp in (20, 40, 60, 80, 100):
            x = self._pt_to_px(temp, 0).x()
            p.drawLine(QPointF(x, r.top()), QPointF(x, r.bottom()))
            p.setPen(QColor("#7d879b"))
            p.drawText(int(x - 10), int(r.bottom() + 16), f"{temp}°")
            p.setPen(QPen(QColor("#282e3d"), 1))

        # Curva
        coords = [self._pt_to_px(t, pct) for t, pct in self.points]
        path = QPainterPath(coords[0])
        for c in coords[1:]:
            path.lineTo(c)
        p.setPen(QPen(QColor("#ff3b5c"), 2.2))
        p.drawPath(path)

        # Puntos
        for idx, c in enumerate(coords):
            fill = QColor("#ffffff") if idx == self._dragging else QColor("#ff3b5c")
            p.setBrush(fill)
            p.setPen(QPen(QColor("#0f1218"), 1.5))
            p.drawEllipse(c, 5.5, 5.5)

    def mousePressEvent(self, event) -> None:
        pos = event.position()
        best_i = None
        best_d = 16.0
        for idx, (t, pct) in enumerate(self.points):
            c = self._pt_to_px(t, pct)
            d = ((c.x() - pos.x()) ** 2 + (c.y() - pos.y()) ** 2) ** 0.5
            if d < best_d:
                best_d = d
                best_i = idx
        self._dragging = best_i

    def mouseMoveEvent(self, event) -> None:
        if self._dragging is None:
            return
        i = self._dragging
        temp, pct = self._px_to_pt(event.position())
        lo_t = self.points[i - 1][0] if i > 0 else self.min_temp
        hi_t = self.points[i + 1][0] if i < 7 else self.max_temp
        temp = max(lo_t, min(hi_t, temp))
        self.points[i] = (temp, pct)
        self.update()
        self.curve_changed.emit(self.points)

    def mouseReleaseEvent(self, _event) -> None:
        self._dragging = None
        self.update()


# ---------------------------------------------------------------------------
# Ventana principal compacta estilo G-Helper
# ---------------------------------------------------------------------------

DARK_QSS = """
QMainWindow, QWidget {
    background-color: #11141b;
    color: #e6ebf5;
    font-size: 13px;
}
QFrame#card {
    background-color: #181c26;
    border: 1px solid #252b3b;
    border-radius: 10px;
}
QLabel#title {
    font-size: 16px;
    font-weight: 700;
    color: #ffffff;
}
QLabel#section {
    font-size: 11px;
    font-weight: 700;
    color: #8a95ad;
    letter-spacing: 0.6px;
}
QLabel#metricValue {
    font-size: 16px;
    font-weight: 700;
    color: #ffffff;
}
QLabel#metricLabel {
    font-size: 11px;
    color: #8a95ad;
}
QPushButton {
    background-color: #212736;
    border: 1px solid #30384d;
    border-radius: 7px;
    padding: 6px 10px;
    color: #e6ebf5;
    font-weight: 600;
}
QPushButton:hover {
    background-color: #2a3245;
    border-color: #465270;
}
QPushButton:checked, QPushButton#accent {
    background-color: #e11d48;
    border-color: #fb7185;
    color: #ffffff;
}
QPushButton#accent:hover {
    background-color: #f43f5e;
}
QTabWidget::pane {
    border: 1px solid #252b3b;
    border-radius: 10px;
    background-color: #181c26;
    top: -1px;
}
QTabBar::tab {
    background-color: #151822;
    color: #8a95ad;
    padding: 7px 14px;
    border: 1px solid #252b3b;
    border-bottom: none;
    border-top-left-radius: 8px;
    border-top-right-radius: 8px;
    margin-right: 4px;
    font-weight: 600;
}
QTabBar::tab:selected {
    background-color: #181c26;
    color: #ffffff;
    border-bottom: 2px solid #e11d48;
}
QComboBox {
    background-color: #212736;
    border: 1px solid #30384d;
    border-radius: 6px;
    padding: 4px 8px;
}
QSlider::groove:horizontal {
    height: 6px;
    background: #252b3b;
    border-radius: 3px;
}
QSlider::sub-page:horizontal {
    background: #e11d48;
    border-radius: 3px;
}
QSlider::handle:horizontal {
    background: #ffffff;
    width: 14px;
    height: 14px;
    margin: -4px 0;
    border-radius: 7px;
}
"""


class RogControlWindow(QMainWindow):
    def __init__(self) -> None:
        super().__init__()
        self.setWindowTitle("ROG G614 Control")
        self.resize(470, 690)
        self.setStyleSheet(DARK_QSS)

        self.selected_color = QColor("#ff0033")
        self.led_colors: list[QColor] = [
            QColor("#ff0033"), QColor("#3366ff"), QColor("#00ffcc"), QColor("#a855f7"),
            QColor("#ff0033"), QColor("#3366ff"), QColor("#00ffcc"), QColor("#a855f7"),
        ]
        self.led_buttons: list[QPushButton] = []
        self.last_rgb_kind: str = "aura"  # "aura" | "leds8" | "lamparray"
        self.rgb_presets: list[Optional[dict]] = load_rgb_presets()
        self.preset_apply_btns: list[QPushButton] = []
        self._pending_rgb_cmd: Optional[str] = None
        self._rgb_throttle = QTimer(self)
        self._rgb_throttle.setSingleShot(True)
        self._rgb_throttle.setInterval(65)
        self._rgb_throttle.timeout.connect(self._flush_live_rgb)

        self.profile_buttons: dict[str, QPushButton] = {}
        self.brightness_buttons: dict[int, QPushButton] = {}
        self.power_sliders: dict[str, tuple[QSlider, QLabel]] = {}

        central = QWidget()
        self.setCentralWidget(central)
        root = QVBoxLayout(central)
        root.setContentsMargins(14, 14, 14, 12)
        root.setSpacing(10)

        # --- Cabecera ---
        header = QHBoxLayout()
        title_box = QVBoxLayout()
        title = QLabel("ROG Strix G16 · G614PR")
        title.setObjectName("title")
        self.sub_label = QLabel("Cargando estado...")
        self.sub_label.setObjectName("metricLabel")
        title_box.addWidget(title)
        title_box.addWidget(self.sub_label)
        header.addLayout(title_box)
        header.addStretch()

        self.daemon_badge = QLabel("● Daemon")
        self.daemon_badge.setStyleSheet(
            "padding: 4px 10px; border-radius: 10px; font-weight: 700; font-size: 11px;"
        )
        header.addWidget(self.daemon_badge)
        root.addLayout(header)

        # --- Telemetría en vivo ---
        metrics_card = QFrame()
        metrics_card.setObjectName("card")
        mg = QGridLayout(metrics_card)
        mg.setContentsMargins(12, 10, 12, 10)
        self.lbl_temp = self._add_metric(mg, 0, "CPU TEMP")
        self.lbl_fan_cpu = self._add_metric(mg, 1, "CPU FAN")
        self.lbl_fan_gpu = self._add_metric(mg, 2, "GPU FAN")
        self.lbl_fan_mid = self._add_metric(mg, 3, "MID FAN")
        root.addWidget(metrics_card)

        # --- Perfiles de rendimiento (siempre visibles arriba) ---
        prof_card = QFrame()
        prof_card.setObjectName("card")
        pl = QVBoxLayout(prof_card)
        pl.setContentsMargins(12, 10, 12, 10)
        pl.setSpacing(8)
        sec = QLabel("PERFIL DE RENDIMIENTO")
        sec.setObjectName("section")
        pl.addWidget(sec)
        prow = QHBoxLayout()
        for key, label in [("quiet", "Silencioso"), ("balanced", "Balanceado"), ("performance", "Turbo")]:
            btn = QPushButton(label)
            btn.setCheckable(True)
            btn.clicked.connect(lambda _checked, k=key: self._set_profile(k))
            self.profile_buttons[key] = btn
            prow.addWidget(btn)
        pl.addLayout(prow)
        root.addWidget(prof_card)

        # --- Pestañas compactas: Aura RGB | Potencia & Batería | Curvas Fan ---
        tabs = QTabWidget()
        tabs.addTab(self._build_aura_tab(), "Aura RGB")
        tabs.addTab(self._build_power_tab(), "Potencia y GPU")
        tabs.addTab(self._build_fans_tab(), "Curvas Fan")
        root.addWidget(tabs, stretch=1)

        # --- Barra de estado inferior ---
        self.status_msg = QLabel("Listo.")
        self.status_msg.setObjectName("metricLabel")
        root.addWidget(self.status_msg)

        # Inicializar estado y timer de telemetría (2 s)
        self._load_initial_controls()
        self._refresh_telemetry()
        self.timer = QTimer(self)
        self.timer.timeout.connect(self._refresh_telemetry)
        self.timer.start(2000)

    def _add_metric(self, grid: QGridLayout, col: int, label_text: str) -> QLabel:
        lbl = QLabel(label_text)
        lbl.setObjectName("metricLabel")
        lbl.setAlignment(Qt.AlignmentFlag.AlignCenter)
        val = QLabel("—")
        val.setObjectName("metricValue")
        val.setAlignment(Qt.AlignmentFlag.AlignCenter)
        grid.addWidget(lbl, 0, col)
        grid.addWidget(val, 1, col)
        return val

    # --- Tab 1: Aura RGB + Brillo + LampArray + 3 Presets ---
    def _build_aura_tab(self) -> QWidget:
        scroll = QScrollArea()
        scroll.setWidgetResizable(True)
        scroll.setFrameShape(QFrame.Shape.NoFrame)
        w = QWidget()
        lay = QVBoxLayout(w)
        lay.setContentsMargins(12, 12, 12, 12)
        lay.setSpacing(10)

        s1 = QLabel("BRILLO TECLADO (HID 0x5A)")
        s1.setObjectName("section")
        lay.addWidget(s1)
        brow = QHBoxLayout()
        for lvl, text in [(0, "Apagado"), (1, "Bajo"), (2, "Medio"), (3, "Máx")]:
            b = QPushButton(text)
            b.clicked.connect(lambda _c, l=lvl: self._run_cmd(f"aura brightness {l}"))
            self.brightness_buttons[lvl] = b
            brow.addWidget(b)
        lay.addLayout(brow)

        s2 = QLabel("COLOR Y EFECTO AURA (TIEMPO REAL)")
        s2.setObjectName("section")
        lay.addWidget(s2)

        crow = QHBoxLayout()
        self.color_preview = QPushButton("#ff0033")
        self.color_preview.clicked.connect(self._pick_color)
        self._update_color_button()
        crow.addWidget(self.color_preview, stretch=2)

        for preset in ("#ff0033", "#3366ff", "#00ffcc", "#a855f7", "#ffffff"):
            pb = QPushButton()
            pb.setFixedSize(28, 28)
            pb.setStyleSheet(f"background-color: {preset}; border-radius: 6px; border: 1px solid #3c465c;")
            pb.clicked.connect(lambda _c, hx=preset: self._set_preset_color(hx))
            crow.addWidget(pb)
        lay.addLayout(crow)

        grid = QGridLayout()
        self.cmb_mode = QComboBox()
        self.cmb_mode.addItems(["static", "breathe", "cycle", "wave", "pulse"])
        self.cmb_mode.currentTextChanged.connect(lambda _t: self._apply_aura())
        self.cmb_speed = QComboBox()
        self.cmb_speed.addItems(["low", "med", "high"])
        self.cmb_speed.setCurrentText("med")
        self.cmb_speed.currentTextChanged.connect(lambda _t: self._apply_aura())
        self.cmb_zone = QComboBox()
        self.cmb_zone.addItems(["all", "key1", "key2", "key3", "key4", "lightbar"])
        self.cmb_zone.currentTextChanged.connect(lambda _t: self._apply_aura())

        grid.addWidget(QLabel("Modo"), 0, 0)
        grid.addWidget(self.cmb_mode, 0, 1)
        grid.addWidget(QLabel("Velocidad"), 1, 0)
        grid.addWidget(self.cmb_speed, 1, 1)
        grid.addWidget(QLabel("Zona"), 2, 0)
        grid.addWidget(self.cmb_zone, 2, 1)
        lay.addLayout(grid)

        act = QHBoxLayout()
        btn_aura = QPushButton("Aplicar Aura (0x5D)")
        btn_aura.setObjectName("accent")
        btn_aura.clicked.connect(self._apply_aura)
        btn_lamp = QPushButton("Sólido LampArray (8 LEDs)")
        btn_lamp.clicked.connect(self._apply_lamparray)
        act.addWidget(btn_aura)
        act.addWidget(btn_lamp)
        lay.addLayout(act)

        # Control independiente de los 8 LEDs físicos (Teclado + Lightbar)
        s3 = QLabel("8 LEDs INDEPENDIENTES (TECLADO + LIGHTBAR)")
        s3.setObjectName("section")
        lay.addWidget(s3)

        led_grid = QGridLayout()
        led_grid.setSpacing(6)
        for idx in range(8):
            btn = QPushButton(f"LED {idx}")
            btn.clicked.connect(lambda _c, i=idx: self._pick_led_color(i))
            self.led_buttons.append(btn)
            self._update_led_button(idx)
            led_grid.addWidget(btn, idx // 4, idx % 4)
        lay.addLayout(led_grid)

        btn_multi = QPushButton("Aplicar 8 LEDs (Teclado + Lightbar)")
        btn_multi.setObjectName("accent")
        btn_multi.clicked.connect(self._apply_lamparray_multi)
        lay.addWidget(btn_multi)

        # 3 Presets guardados (compacto en una sola fila)
        s4 = QLabel("CONFIGURACIONES GUARDADAS (3 SLOTS)")
        s4.setObjectName("section")
        lay.addWidget(s4)

        prow = QHBoxLayout()
        prow.setSpacing(6)
        for slot_idx in range(3):
            box = QVBoxLayout()
            box.setSpacing(4)
            btn_load = QPushButton(f"Preset {slot_idx + 1}")
            btn_load.clicked.connect(lambda _c, i=slot_idx: self._load_preset_slot(i))
            btn_save = QPushButton("Guardar")
            btn_save.setStyleSheet("font-size: 11px; padding: 3px 6px;")
            btn_save.clicked.connect(lambda _c, i=slot_idx: self._save_preset_slot(i))
            self.preset_apply_btns.append(btn_load)
            box.addWidget(btn_load)
            box.addWidget(btn_save)
            prow.addLayout(box)
        lay.addLayout(prow)
        self._refresh_preset_buttons()

        lay.addStretch()
        scroll.setWidget(w)
        return scroll

    # --- Tab 2: Potencia CPU/GPU, Batería y MUX ---
    def _build_power_tab(self) -> QWidget:
        scroll = QScrollArea()
        scroll.setWidgetResizable(True)
        scroll.setFrameShape(QFrame.Shape.NoFrame)
        w = QWidget()
        lay = QVBoxLayout(w)
        lay.setContentsMargins(12, 12, 12, 12)
        lay.setSpacing(10)

        # Límite de carga batería
        s_bat = QLabel("LÍMITE DE CARGA DE BATERÍA")
        s_bat.setObjectName("section")
        lay.addWidget(s_bat)
        bat_row = QHBoxLayout()
        self.sld_bat = NoWheelSlider(Qt.Orientation.Horizontal)
        self.sld_bat.setRange(40, 100)
        self.sld_bat.setSingleStep(5)
        self.lbl_bat_val = QLabel("80%")
        self.lbl_bat_val.setFixedWidth(42)
        self.sld_bat.valueChanged.connect(lambda v: self.lbl_bat_val.setText(f"{v}%"))
        btn_bat = QPushButton("Aplicar")
        btn_bat.clicked.connect(lambda: self._run_cmd(f"battery limit {self.sld_bat.value()}"))
        bat_row.addWidget(self.sld_bat)
        bat_row.addWidget(self.lbl_bat_val)
        bat_row.addWidget(btn_bat)
        lay.addLayout(bat_row)

        # Sliders asus-armoury
        s_pwr = QLabel("LÍMITES CPU / GPU (ASUS-ARMOURY)")
        s_pwr.setObjectName("section")
        lay.addWidget(s_pwr)

        specs = [
            ("ppt_pl1_spl", "CPU PL1 (SPL)", "W", 30, 120),
            ("ppt_pl2_sppt", "CPU PL2 (SPPT)", "W", 65, 145),
            ("nv_tgp", "GPU TGP", "W", 65, 115),
            ("nv_dynamic_boost", "Dynamic Boost", "W", 5, 25),
            ("nv_temp_target", "GPU Temp Target", "°C", 75, 87),
        ]
        for attr, title, unit, def_lo, def_hi in specs:
            row_lbl = QHBoxLayout()
            row_lbl.addWidget(QLabel(title))
            val_lbl = QLabel(f"— {unit}")
            val_lbl.setAlignment(Qt.AlignmentFlag.AlignRight)
            row_lbl.addWidget(val_lbl)
            lay.addLayout(row_lbl)

            sld = NoWheelSlider(Qt.Orientation.Horizontal)
            sld.setRange(def_lo, def_hi)
            sld.valueChanged.connect(lambda v, l=val_lbl, u=unit: l.setText(f"{v} {u}"))
            lay.addWidget(sld)
            self.power_sliders[attr] = (sld, val_lbl)

        btn_pwr = QPushButton("Aplicar límites de potencia")
        btn_pwr.setObjectName("accent")
        btn_pwr.clicked.connect(self._apply_power_limits)
        lay.addWidget(btn_pwr)

        # Extras: Panel Overdrive, Boot Sound y GPU MUX
        s_ext = QLabel("PANTALLA, SONIDO Y GPU MUX")
        s_ext.setObjectName("section")
        lay.addWidget(s_ext)

        ex_row = QHBoxLayout()
        self.chk_overdrive = QCheckBox("Panel Overdrive")
        self.chk_overdrive.clicked.connect(
            lambda c: self._run_cmd(f"power set panel_overdrive {1 if c else 0}")
        )
        self.chk_boot_sound = QCheckBox("Boot Sound")
        self.chk_boot_sound.clicked.connect(
            lambda c: self._run_cmd(f"power set boot_sound {1 if c else 0}")
        )
        ex_row.addWidget(self.chk_overdrive)
        ex_row.addWidget(self.chk_boot_sound)
        lay.addLayout(ex_row)

        mux_row = QHBoxLayout()
        mux_row.addWidget(QLabel("GPU MUX (requiere reinicio):"))
        self.cmb_mux = QComboBox()
        self.cmb_mux.addItems(["dedicated", "hybrid"])
        btn_mux = QPushButton("Aplicar MUX")
        btn_mux.clicked.connect(lambda: self._run_cmd(f"mux set {self.cmb_mux.currentText()}"))
        mux_row.addWidget(self.cmb_mux)
        mux_row.addWidget(btn_mux)
        lay.addLayout(mux_row)

        lay.addStretch()
        scroll.setWidget(w)
        return scroll

    # --- Tab 3: Editor de Curvas de Ventilador ---
    def _build_fans_tab(self) -> QWidget:
        w = QWidget()
        lay = QVBoxLayout(w)
        lay.setContentsMargins(12, 12, 12, 12)
        lay.setSpacing(10)

        top = QHBoxLayout()
        top.addWidget(QLabel("Ventilador:"))
        self.cmb_fan = QComboBox()
        self.cmb_fan.addItems(["cpu", "gpu", "mid"])
        self.cmb_fan.currentTextChanged.connect(self._load_selected_fan_curve)
        top.addWidget(self.cmb_fan)
        top.addStretch()
        hint = QLabel("Arrastra los 8 puntos")
        hint.setObjectName("metricLabel")
        top.addWidget(hint)
        lay.addLayout(top)

        self.curve_editor = FanCurveEditor()
        self.lbl_curve_spec = QLabel("")
        self.lbl_curve_spec.setObjectName("metricLabel")
        self.lbl_curve_spec.setWordWrap(True)
        self.curve_editor.curve_changed.connect(
            lambda _pts: self.lbl_curve_spec.setText(self.curve_editor.to_spec())
        )
        lay.addWidget(self.curve_editor)
        lay.addWidget(self.lbl_curve_spec)

        brow = QHBoxLayout()
        btn_apply = QPushButton("Aplicar curva")
        btn_apply.setObjectName("accent")
        btn_apply.clicked.connect(
            lambda: self._run_cmd(f"fan set {self.cmb_fan.currentText()} {self.curve_editor.to_spec()}")
        )
        btn_auto = QPushButton("Restaurar Auto (EC)")
        btn_auto.clicked.connect(lambda: self._run_cmd("fan auto"))
        brow.addWidget(btn_apply)
        brow.addWidget(btn_auto)
        lay.addLayout(brow)
        lay.addStretch()
        return w

    # --- Acciones y carga inicial ---
    def _load_initial_controls(self) -> None:
        bat_lim = read_text(Path("/sys/class/power_supply/BAT0/charge_control_end_threshold"))
        if bat_lim and bat_lim.isdigit():
            self.sld_bat.setValue(int(bat_lim))

        for attr, (sld, _lbl) in self.power_sliders.items():
            info = read_armoury_attr(attr)
            if info:
                cur, lo, hi = info
                if lo is not None and hi is not None:
                    sld.setRange(lo, hi)
                sld.setValue(cur)

        od = read_armoury_attr("panel_overdrive")
        if od:
            self.chk_overdrive.setChecked(od[0] == 1)
        bs = read_armoury_attr("boot_sound")
        if bs:
            self.chk_boot_sound.setChecked(bs[0] == 1)
        mux = read_armoury_attr("gpu_mux_mode")
        if mux:
            self.cmb_mux.setCurrentText("dedicated" if mux[0] == 0 else "hybrid")

        self._load_selected_fan_curve("cpu")

    def _load_selected_fan_curve(self, fan_name: str) -> None:
        ch = {"cpu": 1, "gpu": 2, "mid": 3}.get(fan_name, 1)
        pts = read_fan_curve(ch)
        self.curve_editor.set_points(pts)
        self.lbl_curve_spec.setText(self.curve_editor.to_spec())

    def _refresh_telemetry(self) -> None:
        online = daemon_is_online()
        if online:
            self.daemon_badge.setText("● Daemon OK")
            self.daemon_badge.setStyleSheet(
                "background-color: #133524; color: #4ade80; padding: 4px 10px; border-radius: 10px; font-weight: 700; font-size: 11px;"
            )
        else:
            self.daemon_badge.setText("● Sin daemon")
            self.daemon_badge.setStyleSheet(
                "background-color: #3b2314; color: #fb923c; padding: 4px 10px; border-radius: 10px; font-weight: 700; font-size: 11px;"
            )

        # Batería / AC / BIOS
        cap = read_text(Path("/sys/class/power_supply/BAT0/capacity")) or "?"
        ac = read_text(Path("/sys/class/power_supply/ADP0/online"))
        ac_str = "AC conectado" if ac == "1" else "En batería"
        bios = read_text(Path("/sys/class/dmi/id/bios_version")) or ""
        self.sub_label.setText(f"BIOS {bios} · Batería {cap}% ({ac_str})")

        # Temp CPU
        k10 = find_hwmon("k10temp")
        t_raw = read_text(k10 / "temp1_input") if k10 else None
        self.lbl_temp.setText(f"{int(t_raw)/1000:.1f}°C" if t_raw and t_raw.isdigit() else "—")

        # RPM fans
        asus_hw = find_hwmon("asus")
        for idx, lbl in [(1, self.lbl_fan_cpu), (2, self.lbl_fan_gpu), (3, self.lbl_fan_mid)]:
            rpm = read_text(asus_hw / f"fan{idx}_input") if asus_hw else None
            lbl.setText(f"{rpm}" if rpm else "—")

        # Perfil activo
        prof = read_text(Path("/sys/firmware/acpi/platform_profile")) or ""
        for key, btn in self.profile_buttons.items():
            btn.setChecked(key == prof)

    def _run_cmd(self, cmd: str) -> None:
        ok, msg = send_daemon_cmd(cmd)
        if ok:
            self.status_msg.setText(f"✓ {msg.splitlines()[0] if msg else cmd}")
            self._refresh_telemetry()
        else:
            self.status_msg.setText(f"✗ {msg}")

    def _set_profile(self, key: str) -> None:
        self._run_cmd(f"profile set {key}")

    def _schedule_live_rgb(self, cmd: str) -> None:
        self._pending_rgb_cmd = cmd
        if not self._rgb_throttle.isActive():
            self._rgb_throttle.start()

    def _flush_live_rgb(self) -> None:
        if self._pending_rgb_cmd is not None:
            cmd = self._pending_rgb_cmd
            self._pending_rgb_cmd = None
            ok, msg = send_daemon_cmd(cmd)
            if ok:
                self.status_msg.setText(f"✓ {msg.splitlines()[0] if msg else cmd}")
            else:
                self.status_msg.setText(f"✗ {msg}")

    def _aura_cmd_for(self, color: QColor) -> str:
        hx = color.name().lstrip("#")
        mode = self.cmb_mode.currentText()
        speed = self.cmb_speed.currentText()
        zone = self.cmb_zone.currentText()
        return f"aura color {hx} {mode} {speed} {zone}"

    def _leds_cmd(self) -> str:
        spec = ",".join(f"{i}:{c.name().lstrip('#')}" for i, c in enumerate(self.led_colors))
        return f"aura leds {spec}"

    def _pick_color(self) -> None:
        prev = QColor(self.selected_color)
        dlg = QColorDialog(prev, self)
        dlg.setWindowTitle("Elegir color RGB (vista previa en vivo)")

        def on_live(c: QColor) -> None:
            if c.isValid():
                self.selected_color = QColor(c)
                self._update_color_button()
                self.last_rgb_kind = "aura"
                self._schedule_live_rgb(self._aura_cmd_for(c))

        dlg.currentColorChanged.connect(on_live)
        if dlg.exec() == QColorDialog.DialogCode.Accepted and dlg.selectedColor().isValid():
            self.selected_color = dlg.selectedColor()
            self._update_color_button()
            self._apply_aura()
        else:
            self.selected_color = prev
            self._update_color_button()
            self._apply_aura()

    def _set_preset_color(self, hex_str: str) -> None:
        self.selected_color = QColor(hex_str)
        self._update_color_button()
        self._apply_aura()

    def _update_color_button(self) -> None:
        hx = self.selected_color.name()
        fg = "#11141b" if self.selected_color.lightness() > 140 else "#ffffff"
        self.color_preview.setText(hx.upper())
        self.color_preview.setStyleSheet(
            f"background-color: {hx}; color: {fg}; border-radius: 7px; font-weight: 700; padding: 6px;"
        )

    def _apply_aura(self) -> None:
        self.last_rgb_kind = "aura"
        self._run_cmd(self._aura_cmd_for(self.selected_color))

    def _apply_lamparray(self) -> None:
        self.last_rgb_kind = "lamparray"
        hx = self.selected_color.name().lstrip("#")
        self._run_cmd(f"aura lamparray {hx} 255")

    def _pick_led_color(self, idx: int) -> None:
        prev = QColor(self.led_colors[idx])
        dlg = QColorDialog(prev, self)
        dlg.setWindowTitle(f"Color para LED #{idx} (vista previa en vivo)")

        def on_live(c: QColor) -> None:
            if c.isValid():
                self.led_colors[idx] = QColor(c)
                self._update_led_button(idx)
                self.last_rgb_kind = "leds8"
                self._schedule_live_rgb(self._leds_cmd())

        dlg.currentColorChanged.connect(on_live)
        if dlg.exec() == QColorDialog.DialogCode.Accepted and dlg.selectedColor().isValid():
            self.led_colors[idx] = dlg.selectedColor()
            self._update_led_button(idx)
            self._apply_lamparray_multi()
        else:
            self.led_colors[idx] = prev
            self._update_led_button(idx)
            self._apply_lamparray_multi()

    def _update_led_button(self, idx: int) -> None:
        c = self.led_colors[idx]
        hx = c.name()
        fg = "#11141b" if c.lightness() > 140 else "#ffffff"
        self.led_buttons[idx].setStyleSheet(
            f"background-color: {hx}; color: {fg}; border-radius: 6px; font-weight: 700; padding: 5px;"
        )

    def _apply_lamparray_multi(self) -> None:
        self.last_rgb_kind = "leds8"
        self._run_cmd(self._leds_cmd())

    def _save_preset_slot(self, slot_idx: int) -> None:
        self.rgb_presets[slot_idx] = {
            "kind": self.last_rgb_kind,
            "color": self.selected_color.name(),
            "mode": self.cmb_mode.currentText(),
            "speed": self.cmb_speed.currentText(),
            "zone": self.cmb_zone.currentText(),
            "leds": [c.name() for c in self.led_colors],
        }
        try:
            save_rgb_presets(self.rgb_presets)
            self._refresh_preset_buttons()
            self.status_msg.setText(f"✓ Preset {slot_idx + 1} guardado ({self.last_rgb_kind}).")
        except OSError as exc:
            self.status_msg.setText(f"✗ Error guardando preset: {exc}")

    def _load_preset_slot(self, slot_idx: int) -> None:
        preset = self.rgb_presets[slot_idx]
        if not preset:
            self.status_msg.setText(f"Preset {slot_idx + 1} vacío — pulsa 'Guardar' para almacenar el RGB actual.")
            return
        if isinstance(preset.get("color"), str):
            self.selected_color = QColor(preset["color"])
            self._update_color_button()
        if isinstance(preset.get("leds"), list) and len(preset["leds"]) == 8:
            for i, hx in enumerate(preset["leds"]):
                self.led_colors[i] = QColor(hx)
                self._update_led_button(i)
        # Bloquear señales de los combos para no disparar 3 comandos intermedios
        for cmb, key in [(self.cmb_mode, "mode"), (self.cmb_speed, "speed"), (self.cmb_zone, "zone")]:
            val = preset.get(key)
            if isinstance(val, str):
                cmb.blockSignals(True)
                cmb.setCurrentText(val)
                cmb.blockSignals(False)

        kind = preset.get("kind", "aura")
        if kind == "leds8":
            self._apply_lamparray_multi()
        elif kind == "lamparray":
            self._apply_lamparray()
        else:
            self._apply_aura()

    def _refresh_preset_buttons(self) -> None:
        for i, btn in enumerate(self.preset_apply_btns):
            preset = self.rgb_presets[i]
            if not preset:
                btn.setText(f"Preset {i + 1}\n(vacío)")
                btn.setStyleSheet("")
                continue
            kind = preset.get("kind", "aura")
            if kind == "leds8" and isinstance(preset.get("leds"), list) and len(preset["leds"]) >= 4:
                c0, c1, c2, c3 = preset["leds"][0], preset["leds"][1], preset["leds"][2], preset["leds"][3]
                btn.setText(f"Preset {i + 1}\n8 LEDs")
                btn.setStyleSheet(
                    f"background: qlineargradient(x1:0,y1:0,x2:1,y2:0, stop:0 {c0}, stop:0.33 {c1}, stop:0.66 {c2}, stop:1 {c3});"
                    "color: #ffffff; border: 1px solid #465270; border-radius: 7px; font-weight: 700; padding: 5px;"
                )
            else:
                hx = preset.get("color", "#ff0033")
                c = QColor(hx)
                fg = "#11141b" if c.lightness() > 140 else "#ffffff"
                label = preset.get("mode", "static") if kind == "aura" else "Lamp"
                btn.setText(f"Preset {i + 1}\n{label}")
                btn.setStyleSheet(
                    f"background-color: {hx}; color: {fg}; border: 1px solid #465270; border-radius: 7px; font-weight: 700; padding: 5px;"
                )

    def _apply_power_limits(self) -> None:
        errors = []
        for attr, (sld, _lbl) in self.power_sliders.items():
            ok, msg = send_daemon_cmd(f"power set {attr} {sld.value()}")
            if not ok:
                errors.append(f"{attr}: {msg}")
        if errors:
            self.status_msg.setText("✗ " + "; ".join(errors[:2]))
        else:
            self.status_msg.setText("✓ Límites CPU/GPU aplicados correctamente.")


def main() -> int:
    # Wayland nativo en KDE Plasma
    os.environ.setdefault("QT_QPA_PLATFORM", "wayland;xcb")
    app = QApplication(sys.argv)
    app.setApplicationName("rog-g614-gui")
    app.setDesktopFileName("rog-g614-gui")
    win = RogControlWindow()
    win.show()
    return app.exec()


if __name__ == "__main__":
    raise SystemExit(main())
