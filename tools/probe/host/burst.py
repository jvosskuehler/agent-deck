"""Kennzahlen der Abläufe mit mehreren neuen Chats (guest/bursts.ps1), siehe analyze.py.

Aus info.json kommen die Klicks (Zeit auf der Uhr des Protokolls, Slot, wann die
Attrappe das erste Mal gezeichnet hat) und die erwartete Endlage je Block; aus dem
Protokoll die Lage aller Fenster am Ende. Daraus:

- count_ok: so viele sichtbare Agentenfenster wie erwartet, keines doppelt, keines fehlt
- order_ok: jeder Block liegt in der erwarteten Reihenfolge (alte Lage, dann Klickfolge)
- first_ready_ms / all_ready_ms: erster Klick bis zur ersten bzw. letzten Zeichnung
  einer neuen Attrappe (tippbereit, ob schon sichtbar oder nicht)
"""
from collections import Counter


def screen_rows(wins):
    """Reihen von oben nach unten, je Reihe von links nach rechts (`arrange::screen_rows`).
    `wins` = {Name: (links, oben, rechts, unten)}."""
    rest = sorted(wins.items(), key=lambda kv: (kv[1][1], kv[1][0]))
    rows = []
    while rest:
        top, bottom = rest[0][1][1], rest[0][1][3]
        row = [kv for kv in rest if top <= (kv[1][1] + kv[1][3]) // 2 < bottom] or rest[:1]
        rest = [kv for kv in rest if kv not in row]
        rows.append([n for n, _ in sorted(row, key=lambda kv: (kv[1][0], kv[1][1]))])
    return rows


def summarize(info, final):
    """`final` = {Titel: Rahmen} der sichtbaren Agentenfenster am Ende des Ablaufs."""
    clicks = info.get("clicks") or []
    if isinstance(clicks, dict):
        clicks = [clicks]
    expect = info.get("expect") or {}
    if not clicks and not expect:
        return None
    titles = info.get("titles") or list(final)
    if isinstance(titles, str):
        titles = [titles]
    dup = sorted(t for t, n in Counter(titles).items() if n > 1)
    want = [s for block in expect.values() for s in (block if isinstance(block, list) else [block])]
    missing = sorted(set(want) - set(final))
    extra = sorted(set(final) - set(want))
    orders = {}
    for block, slots in expect.items():
        slots = slots if isinstance(slots, list) else [slots]
        lying = [s for row in screen_rows({t: r for t, r in final.items() if t[:1] == block}) for s in row]
        orders[block] = {"want": slots, "got": lying, "ok": lying == slots}
    t0 = min((c["t"] for c in clicks), default=0)
    ready = [c["t"] - t0 + c["ready_ms"] for c in clicks if c.get("ready_ms") is not None]
    return {
        "clicks": len(clicks),
        "click_span_ms": round(max((c["t"] for c in clicks), default=0) - t0, 1),
        "windows": len(titles),
        "duplicates": dup,
        "missing": missing,
        "extra": extra,
        "count_ok": not dup and not missing and not extra,
        "order_ok": all(o["ok"] for o in orders.values()),
        "orders": orders,
        "first_ready_ms": round(min(ready), 1) if ready else None,
        "all_ready_ms": round(max(ready), 1) if len(ready) == len(clicks) and ready else None,
        "settled": info.get("settled"),
    }
