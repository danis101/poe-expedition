"""
Moduł oceny całego logbooka (zbioru rumorów).
Uwzględnia liczbę rumorów, średnią punktów i rozkład kategorii.
"""

from tiering import get_tier_label

def evaluate_logbook(rumors_data, priority_mode="map"):
    """
    Ocenia cały logbook na podstawie listy rumorów.
    
    Args:
        rumors_data: lista krotek (name, data, score, multiplier)
        priority_mode: "map" lub "boss" – wpływa na mnożniki
    
    Returns:
        dict: {
            "total_score": float,
            "avg_score": float,
            "count": int,
            "tier_label": str,
            "raw_score": float  # do sortowania
        }
    """
    if not rumors_data:
        return {
            "total_score": 0,
            "avg_score": 0,
            "count": 0,
            "tier_label": "Brak danych",
            "raw_score": 0
        }
    
    total = sum(score for _, _, score, _ in rumors_data)
    count = len(rumors_data)
    avg = total / count if count > 0 else 0
    
    # ---- NOWA LOGIKA OCENY ----
    # Premia za ilość (im więcej rumorów, tym lepiej)
    count_bonus = count * 0.3
    
    # Premia za wysokie tier-y (zliczamy ile jest S+, A+, itd.)
    high_tier_count = 0
    for name, data, score, multiplier in rumors_data:
        if data:
            tier = data.get("tier", "")
            if tier in ["S+", "A+"]:
                high_tier_count += 1
    
    high_tier_bonus = high_tier_count * 0.5
    
    # Premia za różnorodność (jeśli są różne typy)
    types = set()
    for name, data, score, multiplier in rumors_data:
        if data:
            types.add(data.get("type", "unknown"))
    diversity_bonus = len(types) * 0.2
    
    # Surowa ocena
    raw_score = total + count_bonus + high_tier_bonus + diversity_bonus
    
    # ---- MAPOWANIE NA TIER ----
    if count >= 6 and avg >= 4.0:
        tier = "S+ 👑"
    elif count >= 5 and avg >= 3.7:
        tier = "S 🔥"
    elif count >= 4 and avg >= 3.5:
        tier = "A+ 🚀"
    elif count >= 4 and avg >= 3.0:
        tier = "A 👍"
    elif count >= 3 and avg >= 2.8:
        tier = "B+ 👌"
    elif count >= 3 and avg >= 2.2:
        tier = "B 😐"
    elif count >= 2 and avg >= 1.8:
        tier = "C 📉"
    else:
        tier = "D 💀"
    
    return {
        "total_score": total,
        "avg_score": avg,
        "count": count,
        "tier_label": tier,
        "raw_score": raw_score,
        "high_tier_count": high_tier_count,
        "diversity": len(types)
    }


def get_logbook_tier(avg_score, count, high_tier_count=0):
    """
    Prostsza wersja – tylko na podstawie średniej i liczby.
    Zachowana dla kompatybilności.
    """
    if count >= 6 and avg_score >= 4.0:
        return "S+ 👑"
    elif count >= 5 and avg_score >= 3.7:
        return "S 🔥"
    elif count >= 4 and avg_score >= 3.5:
        return "A+ 🚀"
    elif count >= 4 and avg_score >= 3.0:
        return "A 👍"
    elif count >= 3 and avg_score >= 2.8:
        return "B+ 👌"
    elif count >= 3 and avg_score >= 2.2:
        return "B 😐"
    elif count >= 2 and avg_score >= 1.8:
        return "C 📉"
    else:
        return "D 💀"