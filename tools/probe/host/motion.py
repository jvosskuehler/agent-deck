"""Kennzahlen der Bewegungen des Panels (guest/motion.ps1) aus dem Video (vncrec.py).

Je Abschnitt (Marke bis zur nächsten) zählt nur, was sich in der Fläche `roi` ändert
(Notizen im Protokoll, echte Pixel). Ein Bild ist „aktiv“, wenn sich gegenüber dem
vorigen mehr als ein Zeigerpfeil geändert hat (der Zeiger und ein atmender Punkt zählen
nicht). Daraus:

- `latency_ms`: Marke bis zum ersten aktiven Bild (Reaktion).
- `duration_ms`: erstes bis letztes aktives Bild. Ein harter Wechsel hat ein Bild.
- `steps`: aktive Bilder. QEMU frischt etwa alle 33 ms auf: 200 ms sind höchstens ~7.
- `max_step`: größter Anteil der ganzen Änderung in einem Schritt (1,0 = harter Sprung).
- `path_ratio`: Summe aller Schritte durch die ganze Änderung (1,0 = geradlinig;
  darüber Hin und Her oder ein Zwischenbild, das nicht zum Ziel gehört).
- `max_gap_ms`, `stalls`: längste Pause mitten in der Bewegung; Pausen ab 66 ms.
- Nur beim Ein- und Ausklappen (Abschnitte `open*`, `close*`): Lage der Vorderkante je
  aktivem Bild (waagrecht oder senkrecht, je nachdem, wo sie wandert), `max_jump_px` (größter Sprung) und `reversals` (Richtungswechsel).

    python motion.py runs/<lauf>           schreibt runs/<lauf>/motion.json
"""
import json
import sys
from pathlib import Path

import imageio_ffmpeg
import numpy as np

from analyze_video import sync_index

FPS = 60.0
DOWN = 2  # jedes zweite Pixel: reicht für Lage und Anteil, spart Speicher
PIX = 12  # Mindestunterschied je Kanal, ab dem ein Pixel als geändert gilt
SMALL = 48  # Änderungen in einem Kasten unter 48 × 48 echten Pixeln sind Zeiger oder Punkt


def load(run):
    events = [json.loads(line) for line in (run / "events.jsonl").read_text(encoding="utf-8").splitlines() if line.strip()]
    marks = [e for e in events if e["ev"] == "mark"]
    rois = [e["data"] for e in events if e["ev"] == "note" and isinstance(e.get("data"), dict) and "roi" in e["data"]]
    return marks, rois


def union(rois, w, h):
    l = max(0, min(r["l"] for r in rois))
    t = max(0, min(r["t"] for r in rois))
    r_ = min(w, max(r["r"] for r in rois))
    b = min(h, max(r["b"] for r in rois))
    return l, t, r_, b


def read(path, roi):
    gen = imageio_ffmpeg.read_frames(str(path), pix_fmt="rgb24")
    meta = next(gen)
    w, h = meta["size"]
    l, t, r, b = roi(w, h)
    sync, crops = [], []
    for raw in gen:
        img = np.frombuffer(raw, np.uint8).reshape(h, w, 3)
        sync.append(sync_index(img))
        crops.append(img[t:b:DOWN, l:r:DOWN].copy())
    return sync, crops, (l, t)


def changed(a, b):
    return np.abs(a.astype(np.int16) - b.astype(np.int16)).max(axis=-1) > PIX


def step_info(a, b):
    m = changed(a, b)
    ys, xs = np.nonzero(m)
    if len(xs) == 0:
        return 0.0, False
    big = (xs.max() - xs.min() + 1) * DOWN >= SMALL or (ys.max() - ys.min() + 1) * DOWN >= SMALL
    amount = float(np.abs(a.astype(np.int16) - b.astype(np.int16)).sum())
    return amount, big


def edges(frame, ref, origin):
    """Vorderkante gegenüber dem eingeklappten Bild: linkeste geänderte Spalte (rechts
    angedockt) und unterste geänderte Zeile (oben angedockt)."""
    m = changed(frame, ref)
    cols = np.nonzero(m.sum(axis=0) > 3)[0]
    rows = np.nonzero(m.sum(axis=1) > 3)[0]
    x = None if len(cols) == 0 else int(origin[0] + cols.min() * DOWN)
    y = None if len(rows) == 0 else int(origin[1] + rows.max() * DOWN)
    return x, y


def segment(name, crops, f0, f1, mark_frame, origin):
    steps = []
    for k in range(f0 + 1, f1):
        amount, big = step_info(crops[k - 1], crops[k])
        if big:
            steps.append((k, amount))
    out = {"segment": name, "frames": f1 - f0}
    if not steps:
        out.update(steps=0)
        return out
    first, last = steps[0][0], steps[-1][0]
    total = float(np.abs(crops[last].astype(np.int16) - crops[first - 1].astype(np.int16)).sum()) or 1.0
    path = sum(a for _, a in steps)
    gaps = [b[0] - a[0] for a, b in zip(steps, steps[1:])]
    out.update(
        latency_ms=round((first - mark_frame) / FPS * 1000),
        duration_ms=round((last - first + 1) / FPS * 1000),
        steps=len(steps),
        max_step=round(max(a for _, a in steps) / total, 2),
        path_ratio=round(path / total, 2),
        max_gap_ms=round((max(gaps) - 1) / FPS * 1000) if gaps else 0,
        stalls=sum(1 for g in gaps if g >= 4),
    )
    if name.startswith(("open", "close")):
        ref = crops[first - 1] if name.startswith("open") else crops[last]
        both = [edges(crops[k], ref, origin) for k, _ in steps]
        xs = [e[0] for e in both if e[0] is not None]
        ys = [e[1] for e in both if e[1] is not None]
        # Die Achse, auf der die Kante wandert: dort nimmt sie die meisten Lagen an (auf
        # der anderen steht sie nach dem ersten Bild still).
        if len(set(ys)) > len(set(xs)):
            xs = ys
        jumps = [b - a for a, b in zip(xs, xs[1:])]
        signs = [1 if j > 0 else -1 for j in jumps if abs(j) > 2]
        out.update(
            edge=xs,
            max_jump_px=max((abs(j) for j in jumps), default=0),
            reversals=sum(1 for a, b in zip(signs, signs[1:]) if a != b),
        )
    return out


def analyze(run):
    marks, rois = load(run)
    if not rois:
        return {"error": "keine roi-Notiz im Protokoll"}
    sync, crops, origin = read(run / "video.mkv", lambda w, h: union(rois, w, h))
    mark_frame = {}
    k = 0
    for i, m in enumerate(marks):
        while k < len(sync) and sync[k] != m.get("color"):
            k += 1
        if k < len(sync):
            mark_frame[i] = k
    if not mark_frame:
        return {"error": "keine Sync-Marke im Video gefunden"}
    off = float(np.median([mark_frame[i] / FPS * 1000 - marks[i]["t"] for i in mark_frame]))
    segs = []
    for i, m in enumerate(marks):
        if m["name"] in ("start", "end"):
            continue
        f0 = int(round((m["t"] + off) / 1000 * FPS))
        nxt = marks[i + 1]["t"] if i + 1 < len(marks) else None
        f1 = int(round((nxt + off) / 1000 * FPS)) if nxt else len(crops)
        f0, f1 = max(1, f0), min(len(crops), f1)
        if f1 > f0:
            segs.append(segment(m["name"], crops, f0, f1, f0, origin))
    return {"offset_ms": round(off, 1), "marks_found": len(mark_frame), "roi": union(rois, 10**5, 10**5), "segments": segs}


if __name__ == "__main__":
    run = Path(sys.argv[1])
    result = analyze(run)
    (run / "motion.json").write_text(json.dumps(result, indent=1), encoding="utf-8")
    print(json.dumps(result, indent=1))
