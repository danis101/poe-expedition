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

# ---------- KONFIGURACJA BAZOWEJ ROZDZIELCZOŚCI ----------
BASE_W = 2560
BASE_H = 1440

# Cache przeskalowanych template'ów
_template_cache = {}
_last_scale = None

# ---------- STRUKTURY I POMOCNIKI WINAPI DLA FIZYCZNYCH MONITORÓW ----------
class POINTL(ctypes.Structure):
    _fields_ = [("x", wintypes.LONG), ("y", wintypes.LONG)]

class DEVMODEW(ctypes.Structure):
    _fields_ = [
        ("dmDeviceName", wintypes.WCHAR * 32),
        ("dmSpecVersion", wintypes.WORD),
        ("dmDriverVersion", wintypes.WORD),
        ("dmSize", wintypes.WORD),
        ("dmDriverExtra", wintypes.WORD),
        ("dmFields", wintypes.DWORD),
        ("dmPosition", POINTL),
        ("dmDisplayOrientation", wintypes.DWORD),
        ("dmDisplayFixedOutput", wintypes.DWORD),
        ("dmColor", wintypes.SHORT),
        ("dmDuplex", wintypes.SHORT),
        ("dmYResolution", wintypes.SHORT),
        ("dmTTOption", wintypes.SHORT),
        ("dmCollate", wintypes.SHORT),
        ("dmFormName", wintypes.WCHAR * 32),
        ("dmLogPixels", wintypes.WORD),
        ("dmBitsPerPel", wintypes.DWORD),
        ("dmPelsWidth", wintypes.DWORD),
        ("dmPelsHeight", wintypes.DWORD),
        ("dmDisplayFlags", wintypes.DWORD),
        ("dmDisplayFrequency", wintypes.DWORD),
        ("dmICMMethod", wintypes.DWORD),
        ("dmICMIntent", wintypes.DWORD),
        ("dmMediaType", wintypes.DWORD),
        ("dmDitherType", wintypes.DWORD),
        ("dmReserved1", wintypes.DWORD),
        ("dmReserved2", wintypes.DWORD),
        ("dmPanningWidth", wintypes.DWORD),
        ("dmPanningHeight", wintypes.DWORD),
    ]

class MONITORINFOEXW(ctypes.Structure):
    _fields_ = [
        ("cbSize", wintypes.DWORD),
        ("rcMonitor", wintypes.RECT),
        ("rcWork", wintypes.RECT),
        ("dwFlags", wintypes.DWORD),
        ("szDevice", wintypes.WCHAR * 32)
    ]

def _get_physical_monitors():
    """Zwraca listę monitorów z mapowaniem ich współrzędnych logicznych na fizyczne."""
    user32 = ctypes.windll.user32
    monitors = []

    def callback(hmonitor, hdc, lprect, lparam):
        mi = MONITORINFOEXW()
        mi.cbSize = ctypes.sizeof(MONITORINFOEXW)
        if user32.GetMonitorInfoW(hmonitor, ctypes.byref(mi)):
            dm = DEVMODEW()
            dm.dmSize = ctypes.sizeof(DEVMODEW)
            if user32.EnumDisplaySettingsW(mi.szDevice, -1, ctypes.byref(dm)):
                monitors.append({
                    "log_left": mi.rcMonitor.left,
                    "log_top": mi.rcMonitor.top,
                    "log_width": mi.rcMonitor.right - mi.rcMonitor.left,
                    "log_height": mi.rcMonitor.bottom - mi.rcMonitor.top,
                    "phys_left": dm.dmPosition.x,
                    "phys_top": dm.dmPosition.y,
                    "phys_width": dm.dmPelsWidth,
                    "phys_height": dm.dmPelsHeight
                })
        return True

    MonitorEnumProc = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HMONITOR, wintypes.HDC, ctypes.POINTER(wintypes.RECT), wintypes.LPARAM)
    user32.EnumDisplayMonitors(None, None, MonitorEnumProc(callback), 0)
    return monitors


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

def get_dpi_scale():
    """Zwraca współczynnik skali DPI systemu (np. 1.25 dla 125%)."""
    try:
        hdc = ctypes.windll.user32.GetDC(0)
        dpi = ctypes.windll.gdi32.GetDeviceCaps(hdc, 88)  # LOGPIXELSX
        ctypes.windll.user32.ReleaseDC(0, hdc)
        return dpi / 96.0
    except Exception:
        return 1.0

def get_current_monitor_resolution():
    """Zwraca rzeczywistą (fizyczną) rozdzielczość (width, height) monitora, na którym znajduje się kursor."""
    try:
        point = wintypes.POINT()
        ctypes.windll.user32.GetCursorPos(ctypes.byref(point))
        mx, my = point.x, point.y

        phys_mons = _get_physical_monitors()
        for mon in phys_mons:
            if (mon["log_left"] <= mx < mon["log_left"] + mon["log_width"] and
                mon["log_top"] <= my < mon["log_top"] + mon["log_height"]):
                return mon["phys_width"], mon["phys_height"]
    except Exception as e:
        write_log_entry(f"Error getting physical resolution: {e}")

    # Fallback na wypadek błędu API
    with mss.mss() as sct:
        point = wintypes.POINT()
        ctypes.windll.user32.GetCursorPos(ctypes.byref(point))
        mx, my = point.x, point.y
        for mon in sct.monitors[1:]:
            if (mon["left"] <= mx < mon["left"] + mon["width"] and
                mon["top"] <= my < mon["top"] + mon["height"]):
                return mon["width"], mon["height"]
        return sct.monitors[0]["width"], sct.monitors[0]["height"]

def capture_area_above_mouse(width, height, offset_x, offset_y):
    """Przechwytuje obszar o podanych wymiarach fizycznych, wyśrodkowany na pozycji kursora."""
    write_log_entry("")
    write_log_entry("========== CAPTURE ==========")
    write_log_entry(
        f"Requested physical: width={width}, height={height}, "
        f"offset=({offset_x},{offset_y})"
    )

    with mss.mss() as sct:
        write_log_entry("---- MSS MONITORS (LOGICAL) ----")
        for i, mon in enumerate(sct.monitors):
            write_log_entry(
                f"Monitor {i}: left={mon['left']} top={mon['top']} width={mon['width']} height={mon['height']}"
            )

        point = wintypes.POINT()
        ctypes.windll.user32.GetCursorPos(ctypes.byref(point))
        mx, my = point.x, point.y
        write_log_entry(f"Cursor (Logical): x={mx} y={my}")

        # Znajdź fizyczne parametry właściwego monitora
        target_mon = None
        try:
            phys_mons = _get_physical_monitors()
            for mon in phys_mons:
                if (mon["log_left"] <= mx < mon["log_left"] + mon["log_width"] and
                    mon["log_top"] <= my < mon["log_top"] + mon["log_height"]):
                    target_mon = mon
                    break
        except Exception as e:
            write_log_entry(f"Failed to get physical monitors: {e}")

        if target_mon:
            write_log_entry(
                "Target monitor (Physical mapping): "
                f"log_left={target_mon['log_left']} log_top={target_mon['log_top']} "
                f"phys_left={target_mon['phys_left']} phys_top={target_mon['phys_top']} "
                f"phys_width={target_mon['phys_width']} phys_height={target_mon['phys_height']}"
            )

            # Przelicz pozycję myszy z logicznej na fizyczną
            scale_x = target_mon["phys_width"] / target_mon["log_width"]
            scale_y = target_mon["phys_height"] / target_mon["log_height"]
            
            phys_mx = target_mon["phys_left"] + int((mx - target_mon["log_left"]) * scale_x)
            phys_my = target_mon["phys_top"] + int((my - target_mon["log_top"]) * scale_y)
            
            write_log_entry(f"Cursor (Physical calculated): x={phys_mx} y={phys_my}")

            mon_w = target_mon["phys_width"]
            mon_h = target_mon["phys_height"]
            mon_left = target_mon["phys_left"]
            mon_top = target_mon["phys_top"]
            
            width = min(width, mon_w)
            height = min(height, mon_h)

            left = (phys_mx - width // 2) + offset_x
            top = (phys_my - height // 2) + offset_y

            write_log_entry(f"Before clamp (Physical): left={left} top={top}")

            left = max(mon_left, min(left, mon_left + mon_w - width))
            top = max(mon_top, min(top, mon_top + mon_h - height))

            write_log_entry(f"After clamp (Physical): left={left} top={top}")
        else:
            # Fallback w przypadku awarii WinAPI
            write_log_entry("CRITICAL FALLBACK: Using logical MSS mapping")
            mss_mon = sct.monitors[0]
            for mon in sct.monitors[1:]:
                if (mon["left"] <= mx < mon["left"] + mon["width"] and
                    mon["top"] <= my < mon["top"] + mon["height"]):
                    mss_mon = mon
                    break
            mon_w = mss_mon["width"]
            mon_h = mss_mon["height"]
            width = min(width, mon_w)
            height = min(height, mon_h)
            left = (mx - width // 2) + offset_x
            top = (my - height // 2) + offset_y
            left = max(mss_mon["left"], min(left, mss_mon["left"] + mon_w - width))
            top = max(mss_mon["top"], min(top, mss_mon["top"] + mon_h - height))

        monitor = {
            "left": left,
            "top": top,
            "width": width,
            "height": height
        }

        write_log_entry(f"Grab dict sent to MSS: {monitor}")

        try:
            screenshot = sct.grab(monitor)
            img_rgb = np.array(screenshot)
            img_rgb = cv2.cvtColor(img_rgb, cv2.COLOR_BGRA2BGR)

            # Zapis debug screena
            debug = img_rgb.copy()
            cv2.drawMarker(
                debug,
                (width // 2, height // 2),
                (0, 0, 255),
                markerType=cv2.MARKER_CROSS,
                markerSize=40,
                thickness=2
            )
            cv2.imwrite("capture_debug.png", debug)

            write_log_entry(f"Captured image: {img_rgb.shape[1]}x{img_rgb.shape[0]}")
            return img_rgb

        except Exception as e:
            write_log_entry(f"Capture ERROR: {e}")
            print(e)
            return None

def scan_above_mouse(templates_dir="templates", threshold=0.68, width=500, height=500,
                     offset_x=0, offset_y=0, save_debug=False, force_scale=None, img_rgb=None):
    global _template_cache, _last_scale

    if not DB_LOADED:
        write_log_entry("Baza danych nie jest załadowana – skanowanie przerwane")
        return []

    if img_rgb is None:
        img_rgb = capture_area_above_mouse(width, height, offset_x, offset_y)
        if img_rgb is None: return []

    img_gray = cv2.cvtColor(img_rgb, cv2.COLOR_BGR2GRAY)
    img_gray = cv2.GaussianBlur(img_gray, (3, 3), 0)

    # Obliczamy skalę na podstawie rzeczywistej rozdzielczości fizycznej monitora
    if force_scale is not None:
        scale = force_scale
    else:
        curr_w, curr_h = get_current_monitor_resolution()
        scale = round(min(curr_w / BASE_W, curr_h / BASE_H), 3)

    wykryte = []
    template_files = [f for f in os.listdir(templates_dir) if f.lower().endswith(('.png', '.jpg', '.jpeg'))]

    for template_file in template_files:
        template_path = os.path.join(templates_dir, template_file)
        template = cv2.imread(template_path, 0)
        if template is None: continue
        
        new_w = int(template.shape[1] * scale)
        new_h = int(template.shape[0] * scale)
        template_scaled = cv2.resize(template, (new_w, new_h), interpolation=cv2.INTER_AREA)

        res = cv2.matchTemplate(img_gray, template_scaled, cv2.TM_CCOEFF_NORMED)
        _, max_val, _, _ = cv2.minMaxLoc(res)
        
        if max_val >= threshold:
            wykryte.append(os.path.splitext(template_file)[0])
            write_log_entry(f"  ✅ WYKRYTO: {template_file} (max_val={max_val:.3f}, scale={scale})")

    return wykryte