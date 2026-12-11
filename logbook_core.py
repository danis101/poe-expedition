import cv2
import numpy as np
import os
import json
import mss
import ctypes
from ctypes import wintypes
from datetime import datetime

DB_FILE = "rumors_db.json"

# ---------- BAZA DANYCH ----------
RUMORS_DB = {}
DB_LOADED = False

# ---------- SKALOWANIE ----------
# Template'y i wymiary obszaru skanu są wycięte/podane dla ekranu o wysokości 1440 px.
# UI w PoE skaluje się z WYSOKOŚCIĄ ekranu (szerokość nie ma znaczenia: 16:9, 21:9, 16:10...),
# więc skala automatyczna = wysokość monitora / 1440.
BASE_H = 1440

# Ręczna korekta z kalibratora (np. pod suwak skali UI w grze). 1.0 = brak korekty.
# To MNOŻNIK skali automatycznej, więc działa na każdej rozdzielczości i każdym monitorze.
SCALE_MULTIPLIER = 1.0

# Wysokość monitora z ostatniego zrzutu – potrzebna, gdy skanujemy wcześniej zrobiony obraz
# (podgląd w kalibratorze), żeby liczyć skalę dla monitora, z którego obraz pochodzi.
_last_capture_mon_h = None

# Cache przeskalowanych template'ów: {(plik, skala): obraz}
_template_cache = {}


def set_scale_multiplier(value):
    global SCALE_MULTIPLIER
    try:
        value = float(value)
    except (TypeError, ValueError):
        value = 1.0
    SCALE_MULTIPLIER = value if value > 0 else 1.0


def load_rumors_database():
    global RUMORS_DB, DB_LOADED
    if os.path.exists(DB_FILE):
        try:
            with open(DB_FILE, "r", encoding="utf-8") as f:
                RUMORS_DB = json.load(f)
            DB_LOADED = True
            print(f"DEBUG: Baza załadowana! Liczba wpisów: {len(RUMORS_DB)}")
            return True
        except Exception as e:
            print(f"DEBUG: Błąd odczytu: {e}")
            RUMORS_DB = {}
            DB_LOADED = False
            return False
    else:
        print("DEBUG: Plik NIE ISTNIEJE!")
        RUMORS_DB = {}
        DB_LOADED = False
        return False

# ---------- LOGOWANIE ----------
LOG_ENABLED = True

def set_log_enabled(state):
    global LOG_ENABLED
    LOG_ENABLED = state

def write_log_entry(entry):
    if not LOG_ENABLED:
        return
    try:
        with open("scan_log.txt", "a", encoding="utf-8") as f:
            f.write(f"[{datetime.now().strftime('%Y-%m-%d %H:%M:%S')}] {entry}\n")
    except Exception:
        pass

# ---------- FUNKCJE POMOCNICZE ----------
def get_tier_label(avg_score):
    if avg_score >= 5.5: return "S+ 🔥"
    if avg_score >= 4.5: return "A+ 🚀"
    if avg_score >= 3.6: return "A 👍"
    if avg_score >= 3.0: return "B+ 👌"
    if avg_score >= 2.2: return "B 😐"
    if avg_score >= 1.4: return "C 📉"
    return "D 💀"


# ---------- MONITORY I PRZECHWYTYWANIE ----------
# WAŻNE: proces musi być "Per-Monitor DPI Aware v2" (ustawiane na samym początku scanner.pyw).
# Wtedy GetCursorPos oraz monitory z mss są w pikselach FIZYCZNYCH na wszystkich monitorach,
# także przy różnym skalowaniu Windows na każdym z nich – nie trzeba nic przeliczać ręcznie.

def get_cursor_pos():
    point = wintypes.POINT()
    ctypes.windll.user32.GetCursorPos(ctypes.byref(point))
    return point.x, point.y


def _monitor_at(sct, x, y):
    """Zwraca monitor mss zawierający punkt (x, y); jeśli żaden – najbliższy."""
    mons = sct.monitors[1:] or sct.monitors[:1]
    for mon in mons:
        if (mon["left"] <= x < mon["left"] + mon["width"] and
                mon["top"] <= y < mon["top"] + mon["height"]):
            return mon

    def dist(mon):
        cx = min(max(x, mon["left"]), mon["left"] + mon["width"] - 1)
        cy = min(max(y, mon["top"]), mon["top"] + mon["height"] - 1)
        return (cx - x) ** 2 + (cy - y) ** 2
    return min(mons, key=dist)


def get_dpi_awareness_name():
    """Diagnostyka: jaki tryb DPI faktycznie ma proces (powinien być PER_MONITOR)."""
    try:
        user32 = ctypes.windll.user32
        user32.GetThreadDpiAwarenessContext.restype = ctypes.c_void_p
        user32.GetAwarenessFromDpiAwarenessContext.argtypes = [ctypes.c_void_p]
        ctx = user32.GetThreadDpiAwarenessContext()
        val = user32.GetAwarenessFromDpiAwarenessContext(ctx)
        return {0: "UNAWARE", 1: "SYSTEM_AWARE", 2: "PER_MONITOR_AWARE"}.get(val, str(val))
    except Exception as e:
        return f"unknown ({e})"


def get_current_monitor_resolution():
    """Fizyczna rozdzielczość (width, height) monitora, na którym jest kursor."""
    with mss.mss() as sct:
        mon = _monitor_at(sct, *get_cursor_pos())
        return mon["width"], mon["height"]


def get_auto_scale(monitor_height):
    return monitor_height / BASE_H


def capture_area_above_mouse(width, height, offset_x, offset_y):
    """
    Przechwytuje obszar wokół kursora. width/height/offset są podawane w pikselach
    ekranu 1440p i skalowane do wysokości monitora, na którym jest kursor.
    """
    global _last_capture_mon_h
    write_log_entry("")
    write_log_entry("========== CAPTURE ==========")

    with mss.mss() as sct:
        mx, my = get_cursor_pos()
        mon = _monitor_at(sct, mx, my)
        area_scale = get_auto_scale(mon["height"])

        for i, m in enumerate(sct.monitors[1:], start=1):
            write_log_entry(f"Monitor {i}: left={m['left']} top={m['top']} "
                            f"width={m['width']} height={m['height']}")
        write_log_entry(f"DPI awareness: {get_dpi_awareness_name()}")
        write_log_entry(f"Cursor: x={mx} y={my}")
        write_log_entry(f"Target monitor: {mon}, area_scale={area_scale:.3f}")

        w = min(max(int(width * area_scale), 1), mon["width"])
        h = min(max(int(height * area_scale), 1), mon["height"])
        left = mx - w // 2 + int(offset_x * area_scale)
        top = my - h // 2 + int(offset_y * area_scale)
        # Nie wychodzimy poza monitor, na którym jest kursor
        left = max(mon["left"], min(left, mon["left"] + mon["width"] - w))
        top = max(mon["top"], min(top, mon["top"] + mon["height"] - h))

        grab = {"left": left, "top": top, "width": w, "height": h}
        write_log_entry(f"Grab: {grab}")

        try:
            img_rgb = cv2.cvtColor(np.array(sct.grab(grab)), cv2.COLOR_BGRA2BGR)
        except Exception as e:
            write_log_entry(f"Capture ERROR: {e}")
            print(e)
            return None

    _last_capture_mon_h = mon["height"]

    debug = img_rgb.copy()
    cv2.drawMarker(debug, (mx - left, my - top), (0, 0, 255),
                   markerType=cv2.MARKER_CROSS, markerSize=40, thickness=2)
    cv2.imwrite("capture_debug.png", debug)

    write_log_entry(f"Captured image: {img_rgb.shape[1]}x{img_rgb.shape[0]}")
    return img_rgb


def _get_scaled_template(template_path, scale):
    key = (template_path, scale)
    if key not in _template_cache:
        template = cv2.imread(template_path, 0)
        if template is None:
            _template_cache[key] = None
        else:
            new_w = max(int(template.shape[1] * scale), 1)
            new_h = max(int(template.shape[0] * scale), 1)
            interp = cv2.INTER_AREA if scale < 1 else cv2.INTER_CUBIC
            _template_cache[key] = cv2.resize(template, (new_w, new_h), interpolation=interp)
    return _template_cache[key]


def scan_above_mouse(templates_dir="templates", threshold=0.68, width=500, height=500,
                     offset_x=0, offset_y=0, save_debug=False, scale_multiplier=None, img_rgb=None):
    """
    scale_multiplier – korekta skali (None = użyj zapisanej SCALE_MULTIPLIER).
    img_rgb – gotowy obraz (np. podgląd w kalibratorze); skala liczona dla monitora,
              z którego pochodził ostatni zrzut.
    """
    if not DB_LOADED:
        write_log_entry("Baza danych nie jest załadowana – skanowanie przerwane")
        return []

    if img_rgb is None:
        img_rgb = capture_area_above_mouse(width, height, offset_x, offset_y)
        if img_rgb is None:
            return []

    img_gray = cv2.cvtColor(img_rgb, cv2.COLOR_BGR2GRAY)
    img_gray = cv2.GaussianBlur(img_gray, (3, 3), 0)

    mon_h = _last_capture_mon_h
    if mon_h is None:
        mon_h = get_current_monitor_resolution()[1]
    if scale_multiplier is None:
        scale_multiplier = SCALE_MULTIPLIER
    scale = round(get_auto_scale(mon_h) * scale_multiplier, 3)
    write_log_entry(f"Scan: monitor_h={mon_h}, multiplier={scale_multiplier:.3f}, scale={scale}")

    wykryte = []
    template_files = [f for f in os.listdir(templates_dir) if f.lower().endswith(('.png', '.jpg', '.jpeg'))]

    for template_file in template_files:
        template_scaled = _get_scaled_template(os.path.join(templates_dir, template_file), scale)
        if template_scaled is None:
            continue
        th, tw = template_scaled.shape[:2]
        if th > img_gray.shape[0] or tw > img_gray.shape[1]:
            continue

        res = cv2.matchTemplate(img_gray, template_scaled, cv2.TM_CCOEFF_NORMED)
        _, max_val, _, _ = cv2.minMaxLoc(res)

        if max_val >= threshold:
            wykryte.append(os.path.splitext(template_file)[0])
            write_log_entry(f"  ✅ WYKRYTO: {template_file} (max_val={max_val:.3f}, scale={scale})")

    return wykryte
