import ctypes
import customtkinter as ctk
from tkinter import messagebox
import keyboard
import logbook_core
from PIL import Image
import os
import json
import sys
import threading
import urllib.request
import webbrowser
import cv2
from evaluation import evaluate_logbook
from tiering import get_tier_label
import l10n
from l10n import _

# --- DPI AWARENESS ---
try:
    ctypes.windll.shcore.SetProcessDpiAwareness(1)
except Exception:
    pass

VERSION = "1.0.7"
GITHUB_REPO = "danis101/poe-expedition"
GITHUB_API_URL = f"https://api.github.com/repos/{GITHUB_REPO}/releases/latest"

if getattr(sys, 'frozen', False):
    BASE_DIR = os.path.dirname(sys.executable)
    RESOURCE_DIR = getattr(sys, '_MEIPASS', BASE_DIR)
else:
    BASE_DIR = os.path.dirname(os.path.abspath(__file__))
    RESOURCE_DIR = BASE_DIR

CONFIG_FILE = os.path.join(BASE_DIR, "config.json")
ICON_FILE = os.path.join(RESOURCE_DIR, "icon.ico")

ctk.set_appearance_mode("Dark")
ctk.set_default_color_theme("blue")


class LogbookScannerGUI:
    def __init__(self, root):
        self.root = root
        self.root.title(_("app_title", version=VERSION))
        self.root.geometry("480x570")
        self.root.attributes("-topmost", True)

        if os.path.exists(ICON_FILE):
            try:
                self.root.iconbitmap(ICON_FILE)
            except Exception:
                pass

        self.root.protocol("WM_DELETE_WINDOW", self.on_close_app)

        self.pula_rumorow = set()

        self.presets = {
            "STD": {"w": 1000, "h": 800, "ox": 0, "oy": 0},
            "Własne (Custom)": None
        }

        self.hotkey_scan = "f11"
        self.hotkey_reset = "f12"
        self.priority_mode = "map"
        self.simple_view_mode = False
        self.current_preset = "STD"
        self.scan_w = 1000
        self.scan_h = 800
        self.scan_offset_x = 0
        self.scan_offset_y = 0
        self.log_enabled = True

        self.base_w = 2560
        self.base_h = 1440

        # --- NOWE: zapamiętana skala z kalibratora ---
        self.force_scale = None

        self.load_config()
        logbook_core.set_log_enabled(self.log_enabled)
        logbook_core.BASE_W = self.base_w
        logbook_core.BASE_H = self.base_h

        if not logbook_core.DB_LOADED:
            logbook_core.load_rumors_database()

        self.is_settings_open = False
        self.is_calibrating = False
        self.calib_win = None
        self.recording_target = None
        self.update_status_label = None
        self.last_captured_img = None
        self.scale_slider = None
        self.scale_label = None

        self.setup_base_ui()
        self.show_main_view()
        self.setup_hotkeys()
        self.root.after(2000, self.check_for_updates_background)

    # ---------- KONFIGURACJA ----------
    def load_config(self):
        if os.path.exists(CONFIG_FILE):
            try:
                with open(CONFIG_FILE, "r", encoding="utf-8") as f:
                    data = json.load(f)
                    self.hotkey_scan = data.get("hotkey_scan", self.hotkey_scan)
                    self.hotkey_reset = data.get("hotkey_reset", self.hotkey_reset)
                    self.priority_mode = data.get("priority_mode", self.priority_mode)
                    self.simple_view_mode = data.get("simple_view_mode", self.simple_view_mode)
                    self.log_enabled = data.get("log_enabled", True)
                    
                    lang = data.get("language", "en")
                    l10n.load_language(lang)

                    loaded_preset = data.get("current_preset", self.current_preset)
                    if loaded_preset in self.presets:
                        self.current_preset = loaded_preset
                    else:
                        self.current_preset = "STD"
                    self.scan_w = data.get("scan_w", self.scan_w)
                    self.scan_h = data.get("scan_h", self.scan_h)
                    self.scan_offset_x = data.get("scan_offset_x", self.scan_offset_x)
                    self.scan_offset_y = data.get("scan_offset_y", self.scan_offset_y)
                    self.base_w = data.get("base_screen_width", self.base_w)
                    self.base_h = data.get("base_screen_height", self.base_h)

                    # Wczytaj zapamiętaną skalę
                    self.force_scale = data.get("force_scale", None)

                    preset_data = self.presets.get(self.current_preset)
                    if preset_data is not None:
                        self.scan_w = preset_data["w"]
                        self.scan_h = preset_data["h"]
                        self.scan_offset_x = preset_data["ox"]
                        self.scan_offset_y = preset_data["oy"]
            except Exception as e:
                print(f"Błąd podczas wczytywania config.json: {e}")

    def save_config(self):
        data = {
            "hotkey_scan": self.hotkey_scan,
            "hotkey_reset": self.hotkey_reset,
            "priority_mode": self.priority_mode,
            "simple_view_mode": self.simple_view_mode,
            "log_enabled": self.log_enabled,
            "language": l10n._current_language,
            "current_preset": self.current_preset,
            "scan_w": self.scan_w,
            "scan_h": self.scan_h,
            "scan_offset_x": self.scan_offset_x,
            "scan_offset_y": self.scan_offset_y,
            "base_screen_width": self.base_w,
            "base_screen_height": self.base_h,
            "force_scale": self.force_scale   # <--- zapisujemy
        }
        try:
            with open(CONFIG_FILE, "w", encoding="utf-8") as f:
                json.dump(data, f, indent=4, ensure_ascii=False)
        except Exception as e:
            print(f"Błąd podczas zapisu config.json: {e}")

    # ---------- AKTUALIZACJE ----------
    def check_for_updates_background(self):
        threading.Thread(target=self._check_updates_thread, args=(False,), daemon=True).start()

    def check_for_updates_manual(self):
        if self.update_status_label:
            self.update_status_label.configure(text=_("checking_update"), text_color="#FFD700")
        threading.Thread(target=self._check_updates_thread, args=(True,), daemon=True).start()

    def _check_updates_thread(self, manual=False):
        try:
            req = urllib.request.Request(GITHUB_API_URL, headers={"Accept": "application/json"})
            with urllib.request.urlopen(req, timeout=5) as response:
                data = json.loads(response.read().decode("utf-8"))
                latest_version = data.get("tag_name", "").lstrip("v")
                release_url = data.get("html_url", "")
            if not latest_version:
                self.root.after(0, lambda: self._update_status(_("update_error"), "#FF6B6B", manual))
                return
            if self._is_newer_version(latest_version, VERSION):
                self.root.after(0, lambda: self._update_status(_("update_available", version=latest_version), "#FFD700", manual))
                self.root.after(0, lambda: self._display_update_link(release_url))
            else:
                self.root.after(0, lambda: self._update_status(_("update_current"), "#32CD32", manual))
        except Exception as e:
            print(f"Błąd podczas sprawdzania aktualizacji: {e}")
            if manual:
                self.root.after(0, lambda: self._update_status(_("update_error"), "#FF6B6B", True))

    def _update_status(self, text, color, manual):
        if self.update_status_label:
            self.update_status_label.configure(text=text, text_color=color)

    def _display_update_link(self, url):
        if hasattr(self, 'update_link_btn'):
            self.update_link_btn.destroy()
        
        self.update_link_btn = ctk.CTkButton(
            self.content_frame, text=_("download_button"), fg_color="#32CD32", 
            hover_color="#28A745", command=lambda: webbrowser.open(url)
        )
        self.update_link_btn.pack(pady=(5, 5), padx=15)

    @staticmethod
    def _is_newer_version(latest, current):
        try:
            l_parts = list(map(int, latest.split('.')))
            c_parts = list(map(int, current.split('.')))
            while len(l_parts) < len(c_parts):
                l_parts.append(0)
            while len(c_parts) < len(l_parts):
                c_parts.append(0)
            return l_parts > c_parts
        except:
            return latest > current

    # ---------- INTERFEJS ----------
    def setup_base_ui(self):
        self.nav_frame = ctk.CTkFrame(self.root, height=40, fg_color="transparent")
        self.nav_frame.pack(fill="x", padx=15, pady=(10, 0))
        self.title_label = ctk.CTkLabel(self.nav_frame, text=_("main_view_title"), font=("Helvetica", 16, "bold"))
        self.title_label.pack(side="left")
        self.settings_btn = ctk.CTkButton(
            self.nav_frame, text="⚙", width=35, height=35, font=("Helvetica", 18),
            fg_color="#2B2B2B", hover_color="#3D3D3D", command=self.toggle_view
        )
        self.settings_btn.pack(side="right")
        self.content_frame = ctk.CTkFrame(self.root, corner_radius=10)
        self.content_frame.pack(fill="both", expand=True, padx=15, pady=15)

    def show_main_view(self):
        for widget in self.content_frame.winfo_children():
            widget.destroy()

        view_text = _("simple_view") if self.simple_view_mode else _("advanced_view")
        log_text = _("log_on") if self.log_enabled else _("log_off")

        self.info_label = ctk.CTkLabel(
            self.content_frame,
            text=_("info_label", scan=self.hotkey_scan.upper(), reset=self.hotkey_reset.upper(), view=view_text, log=log_text),
            font=("Helvetica", 11, "italic"), text_color="#888888"
        )
        self.info_label.pack(anchor="w", padx=15, pady=(10, 5))

        self.tier_label = ctk.CTkLabel(
            self.content_frame,
            text=_("tier_label_no_data"),
            font=("Helvetica", 15, "bold"), text_color="#FFD700"
        )
        self.tier_label.pack(anchor="w", padx=15, pady=5)

        self.text_area = ctk.CTkTextbox(
            self.content_frame,
            font=("Consolas", 13),
            corner_radius=8,
            border_width=1,
            border_color="#333333"
        )
        self.text_area.pack(fill="both", expand=True, padx=15, pady=10)

        if not logbook_core.DB_LOADED:
            logbook_core.load_rumors_database()
            if not logbook_core.DB_LOADED:
                self.text_area.configure(state="normal")
                self.text_area.insert("0.0", _("critical_error_msg", db_file="rumors_db.json"))
                self.text_area.configure(state="disabled")
                return

        self.reset_btn = ctk.CTkButton(
            self.content_frame,
            text=_("reset_button", reset=self.hotkey_reset.upper()),
            font=("Helvetica", 13, "bold"),
            fg_color="#A83232", hover_color="#7A2222",
            corner_radius=6,
            command=self.reset_pule
        )
        self.reset_btn.pack(fill="x", padx=15, pady=(5, 15))

        self.odswiez_widok_gui()

    def show_settings_view(self):
        for widget in self.content_frame.winfo_children():
            widget.destroy()
        
        sett_title = ctk.CTkLabel(self.content_frame, text=_("settings_title"), font=("Helvetica", 14, "bold"))
        sett_title.pack(anchor="w", padx=15, pady=(10, 5))

        # Wybór języka
        lang_frame = ctk.CTkFrame(self.content_frame, fg_color="transparent")
        lang_frame.pack(fill="x", padx=15, pady=5)
        ctk.CTkLabel(lang_frame, text=_("settings_language")).pack(side="left", padx=5)
        lang_menu = ctk.CTkOptionMenu(lang_frame, values=list(l10n.LANGUAGES.values()), command=self.change_language)
        lang_menu.set(l10n.LANGUAGES.get(l10n._current_language, "English"))
        lang_menu.pack(side="left", padx=5)

        compact_frame = ctk.CTkFrame(self.content_frame, fg_color="transparent")
        compact_frame.pack(fill="x", padx=15, pady=5)

        self.view_switch = ctk.CTkSwitch(compact_frame, text=_("switch_simple"), command=self.save_settings, variable=ctk.BooleanVar(value=self.simple_view_mode))
        self.view_switch.grid(row=0, column=0, padx=5, pady=5, sticky="w")
        self.log_switch = ctk.CTkSwitch(compact_frame, text=_("switch_logs"), command=self.save_settings, variable=ctk.BooleanVar(value=self.log_enabled))
        self.log_switch.grid(row=0, column=1, padx=5, pady=5, sticky="w")

        prio_frame = ctk.CTkFrame(self.content_frame, fg_color="transparent")
        prio_frame.pack(fill="x", padx=15, pady=5)
        ctk.CTkLabel(prio_frame, text=_("priority_label")).pack(side="left", padx=5)
        self.prio_var = ctk.StringVar(value=self.priority_mode)
        ctk.CTkRadioButton(prio_frame, text=_("priority_map"), variable=self.prio_var, value="map", command=self.save_settings).pack(side="left", padx=5)
        ctk.CTkRadioButton(prio_frame, text=_("priority_boss"), variable=self.prio_var, value="boss", command=self.save_settings).pack(side="left", padx=5)

        hk_frame = ctk.CTkFrame(self.content_frame, fg_color="#222222", corner_radius=6)
        hk_frame.pack(fill="x", padx=15, pady=10)
        self.btn_hk_scan = ctk.CTkButton(hk_frame, text=_("hk_scan_button", key=self.hotkey_scan.upper()), width=140, command=lambda: self.start_recording("scan"))
        self.btn_hk_scan.pack(side="left", padx=10, pady=10)
        self.btn_hk_reset = ctk.CTkButton(hk_frame, text=_("hk_reset_button", key=self.hotkey_reset.upper()), width=140, command=lambda: self.start_recording("reset"))
        self.btn_hk_reset.pack(side="right", padx=10, pady=10)

        self.calib_btn = ctk.CTkButton(self.content_frame, text=_("calibrate_button"), fg_color="#D35400", command=self.open_calibration_window)
        self.calib_btn.pack(fill="x", padx=15, pady=5)

        self.upd_btn = ctk.CTkButton(self.content_frame, text=_("update_button"), fg_color="#1F6AA5", command=self.check_for_updates_manual)
        self.upd_btn.pack(fill="x", padx=15, pady=5)
        self.update_status_label = ctk.CTkLabel(self.content_frame, text="", font=("Helvetica", 11))
        self.update_status_label.pack()

        self.root.bind("<Key>", self.on_key_pressed)

    def change_language(self, lang_name):
        code = [k for k, v in l10n.LANGUAGES.items() if v == lang_name][0]
        l10n.load_language(code)
        self.save_config()
        self.show_settings_view()

    # ---------- KALIBRACJA ----------
    def open_calibration_window(self):
        if self.calib_win is not None and self.calib_win.winfo_exists():
            self.calib_win.lift()
            self.calib_win.focus_force()
            return
        self.is_calibrating = True
        self.calib_win = ctk.CTkToplevel(self.root)
        if os.path.exists(ICON_FILE):
            try:
                self.calib_win.iconbitmap(ICON_FILE)
            except Exception:
                pass
        self.calib_win.title(_("calibration_window_title"))
        self.calib_win.geometry("600x650")
        self.calib_win.attributes("-topmost", True)
        self.calib_win.protocol("WM_DELETE_WINDOW", self.close_calibration_window)

        config_frame = ctk.CTkFrame(self.calib_win)
        config_frame.pack(fill="x", padx=10, pady=10)
        ctk.CTkLabel(config_frame, text=_("calibration_preset_label"), font=("Helvetica", 11, "bold")).grid(row=0, column=0, padx=5, pady=5, sticky="w")
        self.preset_combo = ctk.CTkComboBox(
            config_frame, values=list(self.presets.keys()), command=self.on_preset_change, width=150
        )
        self.preset_combo.set(self.current_preset)
        self.preset_combo.grid(row=0, column=1, columnspan=2, padx=5, pady=5, sticky="w")

        ctk.CTkLabel(config_frame, text=_("calibration_width")).grid(row=1, column=0, padx=5, pady=5)
        self.ent_w = ctk.CTkEntry(config_frame, width=70)
        self.ent_w.insert(0, str(self.scan_w))
        self.ent_w.grid(row=1, column=1, padx=5, pady=5)

        ctk.CTkLabel(config_frame, text=_("calibration_height")).grid(row=1, column=2, padx=5, pady=5)
        self.ent_h = ctk.CTkEntry(config_frame, width=70)
        self.ent_h.insert(0, str(self.scan_h))
        self.ent_h.grid(row=1, column=3, padx=5, pady=5)

        ctk.CTkLabel(config_frame, text=_("calibration_offset_x")).grid(row=2, column=0, padx=5, pady=5)
        self.ent_ox = ctk.CTkEntry(config_frame, width=70)
        self.ent_ox.insert(0, str(self.scan_offset_x))
        self.ent_ox.grid(row=2, column=1, padx=5, pady=5)

        ctk.CTkLabel(config_frame, text=_("calibration_offset_y")).grid(row=2, column=2, padx=5, pady=5)
        self.ent_oy = ctk.CTkEntry(config_frame, width=70)
        self.ent_oy.insert(0, str(self.scan_offset_y))
        self.ent_oy.grid(row=2, column=3, padx=5, pady=5)

        self.update_entry_states()

        scale_frame = ctk.CTkFrame(self.calib_win)
        scale_frame.pack(fill="x", padx=10, pady=5)

        ctk.CTkLabel(scale_frame, text=_("calibration_scale_label")).pack(side="left", padx=5)
        self.scale_slider = ctk.CTkSlider(scale_frame, from_=0.5, to=2.0, number_of_steps=30, command=self.on_scale_change)
        self.scale_slider.pack(side="left", fill="x", expand=True, padx=10)
        self.scale_label = ctk.CTkLabel(scale_frame, text="1.00")
        self.scale_label.pack(side="left", padx=5)

        # Ustawiamy domyślną skalę 1.0, ponieważ DPI jest obsługiwane w logbook_core
        self.scale_slider.set(1.0)
        self.scale_label.configure(text="1.00")

        btn_save_scale = ctk.CTkButton(scale_frame, text=_("calibration_save_preset"), width=120, command=self.save_scale_preset)
        btn_save_scale.pack(side="right", padx=5)

        self.img_label = ctk.CTkLabel(
            self.calib_win,
            text=_("calibration_instruction"),
            fg_color="#151515", corner_radius=6, font=("Helvetica", 12)
        )
        self.img_label.pack(fill="both", expand=True, padx=10, pady=(0, 5))

        self.result_label = ctk.CTkLabel(self.calib_win, text="", font=("Helvetica", 12, "bold"))
        self.result_label.pack(pady=(0, 5))

        btn_capture = ctk.CTkButton(self.calib_win, text=_("calibration_capture"), command=self.capture_calibration_image)
        btn_capture.pack(pady=5)

        self.last_captured_img = None

    def on_preset_change(self, choice):
        self.current_preset = choice
        preset_data = self.presets[choice]
        if preset_data:
            self.scan_w = preset_data["w"]
            self.scan_h = preset_data["h"]
            self.scan_offset_x = preset_data["ox"]
            self.scan_offset_y = preset_data["oy"]
            for ent, val in [(self.ent_w, self.scan_w), (self.ent_h, self.scan_h), (self.ent_ox, self.scan_offset_x), (self.ent_oy, self.scan_offset_y)]:
                ent.configure(state="normal")
                ent.delete(0, "end")
                ent.insert(0, str(val))
        self.update_entry_states()
        self.save_config()

    def update_entry_states(self):
        state = "normal" if self.current_preset == "Własne (Custom)" else "disabled"
        self.ent_w.configure(state=state)
        self.ent_h.configure(state=state)
        self.ent_ox.configure(state=state)
        self.ent_oy.configure(state=state)

    def close_calibration_window(self):
        if self.calib_win is None:
            return
        if self.current_preset == "Własne (Custom)":
            try:
                self.scan_w = int(self.ent_w.get())
                self.scan_h = int(self.ent_h.get())
                self.scan_offset_x = int(self.ent_ox.get())
                self.scan_offset_y = int(self.ent_oy.get())
            except ValueError:
                pass
        self.save_config()
        self.is_calibrating = False
        self.calib_win.destroy()
        self.calib_win = None
        self.last_captured_img = None

    def on_scale_change(self, val):
        self.scale_label.configure(text=f"{val:.2f}")
        if self.last_captured_img is not None:
            self.run_calibration_scan(force_scale=float(val), use_existing_img=True)

    def save_scale_preset(self):
        curr_w, curr_h = logbook_core.get_current_monitor_resolution()
        scale = self.scale_slider.get()
        if scale <= 0:
            return
        new_base_w = int(curr_w / scale)
        new_base_h = int(curr_h / scale)
        self.base_w = new_base_w
        self.base_h = new_base_h
        logbook_core.BASE_W = new_base_w
        logbook_core.BASE_H = new_base_h

        # --- ZAPAMIĘTUJ SKALĘ ---
        self.force_scale = float(scale)

        self.save_config()
        if self.last_captured_img is not None:
            self.run_calibration_scan(force_scale=scale, use_existing_img=True)
        messagebox.showinfo(_("calibration_save_ok"), _("calibration_save_msg", w=new_base_w, h=new_base_h), parent=self.root)

    def capture_calibration_image(self):
        if self.current_preset == "Własne (Custom)":
            try:
                self.scan_w = int(self.ent_w.get())
                self.scan_h = int(self.ent_h.get())
                self.scan_offset_x = int(self.ent_ox.get())
                self.scan_offset_y = int(self.ent_oy.get())
            except ValueError:
                messagebox.showerror(_("error_invalid_number"), _("error_invalid_number"), parent=self.root)
                return

        img = logbook_core.capture_area_above_mouse(
            width=self.scan_w, height=self.scan_h,
            offset_x=self.scan_offset_x, offset_y=self.scan_offset_y
        )
        if img is None:
            messagebox.showerror(_("error_capture_failed"), _("error_capture_failed"), parent=self.root)
            return

        self.last_captured_img = img
        self.run_calibration_scan(use_existing_img=True)

    def run_calibration_scan(self, force_scale=None, use_existing_img=False):
        if use_existing_img and self.last_captured_img is None:
            return

        if not use_existing_img:
            self.capture_calibration_image()
            return

        img = self.last_captured_img
        if force_scale is None:
            force_scale = self.scale_slider.get()

        try:
            wykryte = logbook_core.scan_above_mouse(
                width=self.scan_w, height=self.scan_h,
                offset_x=self.scan_offset_x, offset_y=self.scan_offset_y,
                save_debug=False,
                force_scale=force_scale,
                img_rgb=img
            )
        except Exception as e:
            messagebox.showerror(_("error_scan_failed"), str(e), parent=self.root)
            wykryte = []

        img_display = cv2.cvtColor(img, cv2.COLOR_BGR2RGB)
        pil_img = Image.fromarray(img_display)
        pil_img.thumbnail((500, 320))
        ctk_img = ctk.CTkImage(light_image=pil_img, dark_image=pil_img, size=pil_img.size)
        self.img_label.configure(image=ctk_img, text="")
        self.img_label.image = ctk_img

        if wykryte:
            self.result_label.configure(text=_("calibration_detected", items=", ".join(wykryte)), text_color="#32CD32")
        else:
            self.result_label.configure(text=_("calibration_not_detected"), text_color="#FF6B6B")

    # ---------- SKRÓTY I SKANOWANIE ----------
    def start_recording(self, target):
        if self.recording_target:
            self.stop_recording_ui()
        self.recording_target = target
        if target == "scan":
            self.btn_hk_scan.configure(text="...", fg_color="#1A6F8A")
        elif target == "reset":
            self.btn_hk_reset.configure(text="...", fg_color="#1A6F8A")

    def on_key_pressed(self, event):
        if not self.recording_target:
            return
        if event.keysym in ["Control_L", "Control_R", "Shift_L", "Shift_R", "Alt_L", "Alt_R", "Super_L", "Super_R"]:
            return

        key_mapping = {
            "prior": "page up", "next": "page down", "Caps_Lock": "caps lock",
            "Return": "enter", "BackSpace": "backspace", "Escape": "esc"
        }
        clean_key = key_mapping.get(event.keysym, event.keysym.lower())
        final_hotkey = clean_key

        if self.recording_target == "scan":
            self.hotkey_scan = final_hotkey
            self.btn_hk_scan.configure(text=_("hk_scan_button", key=final_hotkey.upper()), fg_color="#2E7D32")
        elif self.recording_target == "reset":
            self.hotkey_reset = final_hotkey
            self.btn_hk_reset.configure(text=_("hk_reset_button", key=final_hotkey.upper()), fg_color="#2E7D32")

        self.recording_target = None
        self.setup_hotkeys()
        self.save_config()

    def stop_recording_ui(self):
        self.btn_hk_scan.configure(text=_("hk_scan_button", key=self.hotkey_scan.upper()), fg_color="#1F538D")
        self.btn_hk_reset.configure(text=_("hk_reset_button", key=self.hotkey_reset.upper()), fg_color="#1F538D")

    def toggle_view(self):
        if self.is_settings_open:
            self.is_settings_open = False
            self.recording_target = None
            self.root.unbind("<Key>")
            self.settings_btn.configure(text="⚙", fg_color="#2B2B2B")
            self.show_main_view()
        else:
            self.is_settings_open = True
            self.settings_btn.configure(text="✕", fg_color="#A83232")
            self.show_settings_view()

    def save_settings(self):
        self.simple_view_mode = self.view_switch.get()
        self.log_enabled = self.log_switch.get()
        self.priority_mode = self.prio_var.get()
        logbook_core.set_log_enabled(self.log_enabled)
        self.save_config()
        if not self.is_settings_open:
            self.show_main_view()
        else:
            self.update_info_label()

    def update_info_label(self):
        if hasattr(self, 'info_label'):
            view_text = _("simple_view") if self.simple_view_mode else _("advanced_view")
            log_text = _("log_on") if self.log_enabled else _("log_off")
            self.info_label.configure(
                text=_("info_label", scan=self.hotkey_scan.upper(), reset=self.hotkey_reset.upper(), view=view_text, log=log_text)
            )

    def setup_hotkeys(self):
        try:
            keyboard.unhook_all()
            keyboard.add_hotkey(self.hotkey_scan, lambda: self.root.after(0, self.trigger_scan))
            keyboard.add_hotkey(self.hotkey_reset, lambda: self.root.after(0, self.reset_pule))
        except Exception as e:
            print(f"Błąd rejestracji hotkeya: {e}")

    def trigger_scan(self):
        if self.is_calibrating:
            self.capture_calibration_image()
            return
        if self.is_settings_open:
            return

        wykryte = logbook_core.scan_above_mouse(
            width=self.scan_w, height=self.scan_h,
            offset_x=self.scan_offset_x, offset_y=self.scan_offset_y,
            save_debug=False,
            force_scale=self.force_scale
        )

        nowe_dodane = False
        for rumor in wykryte:
            if rumor not in self.pula_rumorow:
                self.pula_rumorow.add(rumor)
                nowe_dodane = True
        if nowe_dodane or not wykryte:
            self.odswiez_widok_gui()

    def odswiez_widok_gui(self):
        if not hasattr(self, 'text_area') or self.is_settings_open:
            return
        self.text_area.configure(state="normal")
        self.text_area.delete("0.0", "end")

        if not self.pula_rumorow:
            self.text_area.insert("0.0", _("empty_pool"))
            self.tier_label.configure(text=_("tier_label_no_data"), text_color="#FFD700")
            self.text_area.configure(state="disabled")
            return

        sections = {
            "map": {"title": _("sections_grand"), "items": [], "total": 0},
            "unique": {"title": _("sections_unique"), "items": [], "total": 0},
            "boss": {"title": _("sections_boss"), "items": [], "total": 0},
            "unknown": {"title": _("sections_unknown"), "items": [], "total": 0}
        }

        total_score = 0
        wazne_skladniki = 0
        rumors_for_eval = []

        for name in self.pula_rumorow:
            if name in logbook_core.RUMORS_DB:
                data = logbook_core.RUMORS_DB[name]
                mnoznik = 1.5 if data["type"] == self.priority_mode else 1.0
                efektywny_score = data["score"] * mnoznik
                total_score += efektywny_score
                wazne_skladniki += 1
                rumors_for_eval.append((name, data, efektywny_score, mnoznik))
                r_type = data["type"] if data["type"] in sections else "unknown"
                sections[r_type]["items"].append((name, data, efektywny_score, mnoznik))
                sections[r_type]["total"] += efektywny_score
            else:
                sections["unknown"]["items"].append((name, None, 0, 1.0))
                wazne_skladniki += 1
                rumors_for_eval.append((name, None, 0, 1.0))

        if self.simple_view_mode:
            self.text_area.insert("end", _("section_summary"))
            for s_key, s_data in sections.items():
                count = len(s_data["items"])
                if count == 0 and s_key == "unknown":
                    continue
                avg_sec = s_data["total"] / count if count > 0 else 0
                sec_tier = get_tier_label(avg_sec) if count > 0 else "Brak"
                self.text_area.insert("end", f"{s_data['title']}:\n")
                self.text_area.insert("end", _("section_count", count=count))
                self.text_area.insert("end", _("section_avg_tier", tier=sec_tier, avg=avg_sec) + "\n")
        else:
            for s_key, s_data in sections.items():
                count = len(s_data["items"])
                if count == 0:
                    continue
                avg_sec = s_data["total"] / count if count > 0 else 0
                self.text_area.insert("end", _("section_header", title=s_data['title'], count=count, avg=avg_sec))
                for name, data, score, mnoznik in s_data["items"]:
                    prio_star = "⭐ " if mnoznik > 1.0 else ""
                    if data:
                        self.text_area.insert("end", _("line_rumor", star=prio_star, tier=data['tier'], name=name, desc=data['desc'], score=score))
                    else:
                        self.text_area.insert("end", _("line_unknown", name=name))
                self.text_area.insert("end", "\n")

        if wazne_skladniki > 0:
            result = evaluate_logbook(rumors_for_eval, self.priority_mode)
            final_tier = result['tier_label']
            avg_score = result['avg_score']
            count = result['count']

            kolor = "#32CD32" if "S+" in final_tier or "A+" in final_tier or "👑" in final_tier or "S 🔥" in final_tier else ("#FF4500" if "D" in final_tier or "📉" in final_tier else "#FFD700")
            
            self.tier_label.configure(
                text=_("tier_label", tier=final_tier, avg=avg_score, count=count),
                text_color=kolor
            )

        self.text_area.configure(state="disabled")

    def reset_pule(self):
        self.pula_rumorow.clear()
        self.odswiez_widok_gui()

    def on_close_app(self):
        self.save_config()
        self.root.destroy()