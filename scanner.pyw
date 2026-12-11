import ctypes
import customtkinter as ctk
from tkinter import messagebox
import os
import sys
import logbook_core
from ui import LogbookScannerGUI
import json
import l10n

# DPI Awareness
try:
    ctypes.windll.user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
except Exception:
    try:
        ctypes.windll.shcore.SetProcessDpiAwareness(2)
    except Exception:
        try:
            ctypes.windll.user32.SetProcessDPIAware()
        except Exception:
            pass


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