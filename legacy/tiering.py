# tiering.py
TIER_THRESHOLDS = [
    (5.5, "S+ 🔥"),
    (4.5, "A+ 🚀"),
    (3.6, "A 👍"),
    (3.0, "B+ 👌"),
    (2.2, "B 😐"),
    (1.4, "C 📉"),
    (0.0, "D 💀")
]

def get_tier_label(avg_score):
    for threshold, label in TIER_THRESHOLDS:
        if avg_score >= threshold:
            return label
    return "D 💀"