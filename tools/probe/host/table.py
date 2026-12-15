"""Kennzahlen eines oder zweier Stände als Markdown-Tabelle.

    python table.py docs/messung/base [docs/messung/neu]

Je Ablauf und Abschnitt eine Zeile; bei zwei Ständen stehen die Werte als „vorher → nachher“.
"""
import json
import sys
from pathlib import Path

COLS = [
    ("Dauer ms", lambda e, v: e.get("duration_ms")),
    ("Fokus da ms", lambda e, v: (e.get("focus") or [None, None])[1]),
    ("Vorhang ab ms", lambda e, v: e.get("veil_on_ms")),
    ("Vorhang ms", lambda e, v: e.get("veil_ms")),
    ("Vorhänge", lambda e, v: e.get("veil_count")),
    ("unter Vorhang ms", lambda e, v: e.get("veil_total_ms")),
    ("Fokuswechsel", lambda e, v: e.get("fg_changes")),
    ("neues sichtbar ms", lambda e, v: e.get("first_new_visible_ms")),
    ("sichtb. Lagewechsel", lambda e, v: e.get("visible_moves")),
    ("Zwischenlagen", lambda e, v: e.get("intermediate")),
    ("Hin und Her", lambda e, v: e.get("reversals")),
    ("Ring fehlt ms", lambda e, v: e.get("ring_missing_ms")),
    ("Ring ohne Fenster ms", lambda e, v: e.get("ring_stray_ms")),
    ("Ring/Schatten blinzelt", lambda e, v: e.get("ring_blinks")),
    ("Video: Lagewechsel", lambda e, v: v.get("visible_moves") if v else None),
    ("Video: Lückenbilder", lambda e, v: v.get("hole_frames") if v else None),
    ("Video: ruhig nach ms", lambda e, v: v.get("settle_ms") if v else None),
]


def rows(folder):
    out = {}
    for m in sorted(Path(folder).glob("*/metrics.json")):
        try:
            data = json.loads(m.read_text(encoding="utf-8"))
        except (json.JSONDecodeError, UnicodeDecodeError):
            continue
        video = {s["segment"]: s for s in (data.get("video") or {}).get("segments", [])}
        for e in data["events"]:
            key = (m.parent.name, e["segment"])
            out[key] = [f(e, video.get(e["segment"])) for _, f in COLS]
        info = data.get("info", {})
        b = data.get("burst")
        if b:
            BURSTS[m.parent.name] = b
        if "ready_ms" in info:
            out[(m.parent.name, "tippbereit ms")] = [info["ready_ms"]] + [None] * (len(COLS) - 1)
    return out


BURSTS = {}
BURST_COLS = [
    ("Klicks", lambda b: b.get("clicks")),
    ("Klickspanne ms", lambda b: b.get("click_span_ms")),
    ("Fenster", lambda b: b.get("windows")),
    ("Anzahl ok", lambda b: b.get("count_ok")),
    ("Reihenfolge ok", lambda b: b.get("order_ok")),
    ("erstes tippbereit ms", lambda b: b.get("first_ready_ms")),
    ("alle tippbereit ms", lambda b: b.get("all_ready_ms")),
]


def burst_table(a, b):
    keys = sorted(set(a) | set(b or {}))
    if not keys:
        return
    print()
    print("| Ablauf | " + " | ".join(c for c, _ in BURST_COLS) + " |")
    print("|---|" + "---|" * len(BURST_COLS))
    for k in keys:
        va = [f(a[k]) if k in a else None for _, f in BURST_COLS]
        if b is None:
            cells = [fmt(x) for x in va]
        else:
            vb = [f(b[k]) if k in b else None for _, f in BURST_COLS]
            cells = [f"{fmt(x)} → {fmt(y)}" for x, y in zip(va, vb)]
        print(f"| {k} | " + " | ".join(cells) + " |")


def fmt(x):
    if x is None:
        return "–"
    if isinstance(x, float):
        return f"{x:.0f}"
    return str(x)


def main():
    a = rows(sys.argv[1])
    bursts_a = dict(BURSTS)
    BURSTS.clear()
    b = rows(sys.argv[2]) if len(sys.argv) > 2 else None
    bursts_b = dict(BURSTS) if b is not None else None
    print("| Ablauf | Abschnitt | " + " | ".join(c for c, _ in COLS) + " |")
    print("|---|---|" + "---|" * len(COLS))
    for key in sorted(set(a) | set(b or {})):
        va = a.get(key, [None] * len(COLS))
        if b is None:
            cells = [fmt(x) for x in va]
        else:
            vb = b.get(key, [None] * len(COLS))
            cells = [f"{fmt(x)} → {fmt(y)}" for x, y in zip(va, vb)]
        print(f"| {key[0]} | {key[1]} | " + " | ".join(cells) + " |")
    burst_table(bursts_a, bursts_b)


if __name__ == "__main__":
    main()
