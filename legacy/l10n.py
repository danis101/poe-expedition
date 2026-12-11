# l10n.py
import json

_translations = {}
_current_language = "en"
LANGUAGES = {"pl": "Polski", "en": "English"}

def load_language(lang_code):
    global _current_language, _translations
    _current_language = lang_code
    try:
        with open(f"lang/{lang_code}.json", "r", encoding="utf-8") as f:
            _translations = json.load(f)
    except:
        _translations = {}

def _(k, **kwargs):
    text = _translations.get(k, k)
    try:
        return text.format(**kwargs)
    except:
        return text