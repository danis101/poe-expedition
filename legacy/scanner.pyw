# --- DPI AWARENESS: MUSI być PIERWSZE, przed importem czegokolwiek innego ---
# Tryb DPI procesu można ustawić tylko raz. Jeśli zrobi to wcześniej jakiś import
# (np. ui / customtkinter / mss), zostanie gorszy tryb i przy dwóch monitorach
# z różnym skalowaniem Windows współrzędne kursora i zrzutu ekranu się rozjadą.
import ctypes

def _enable_per_monitor_dpi():
    try:
        # DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2 (Windows 10 1703+)
        if ctypes.windll.user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4)):
            return
    except Exception:
        pass
    try:
        ctypes.windll.shcore.SetProcessDpiAwareness(2)  # PROCESS_PER_MONITOR_DPI_AWARE (8.1+)
        return
    except Exception:
        pass
    try:
        ctypes.windll.user32.SetProcessDPIAware()
    except Exception:
        pass

_enable_per_monitor_dpi()

import customtkinter as ctk
from tkinter import messagebox
import os
import sys
import logbook_core
from ui import LogbookScannerGUI
import json
import l10n


import platform
import mss

print("================================")
print("Windows:", platform.platform())
print("Python:", platform.python_version())
print("MSS:", mss.__version__)

try:
    ctx = ctypes.windll.user32.GetThreadDpiAwarenessContext()
    print("Thread DPI Context:", ctx)
except Exception as e:
    print("GetThreadDpiAwarenessContext:", e)

try:
    dpi = ctypes.windll.user32.GetDpiForSystem()
    print("System DPI:", dpi)
except Exception as e:
    print("GetDpiForSystem:", e)

print("================================")



def get_resource_path(relative_path):
    if getattr(sys, 'frozen', False):
        return os.path.join(os.path.dirname(sys.executable), relative_path)
    return os.path.join(os.path.abspath("."), relative_path)

from l10n import _

if __name__ == "__main__":
    # Wczytaj język z configu (aby komunikat o błędzie był w odpowiednim języku)

    from l10n import _

    # Sprawdzenie bazy
    if not logbook_core.load_rumors_database():
        root = ctk.CTk()
        root.withdraw()
        messagebox.showerror(
            _("critical_error_title"),
            _("critical_error_msg", db_file=logbook_core.DB_FILE)
        )
        sys.exit(1)

    # Uruchom GUI
    root = ctk.CTk()
    l10n.load_language("en") 
    icon_path = get_resource_path("icon.ico")
    if os.path.exists(icon_path):
        root.iconbitmap(icon_path)

    app = LogbookScannerGUI(root)
    root.mainloop()