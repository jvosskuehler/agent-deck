# /// script
# requires-python = ">=3.11"
# dependencies = ["fonttools==4.60.1", "shapely==2.1.2"]
# ///
"""Baut resources/papier/fonts/AgentDeckSymbols2-Regular.ttf: die Wolke der Statuszeile (U+E753).

Die Symbolschriften von Windows setzen sie zu hoch, ein Terminal kann ein Zeichen nicht
verschieben. Hier steht sie einen Pixel über der Grundlinie von IBM Plex Mono und ist so hoch wie ein
Großbuchstabe. Aufruf: uv run tools/symbols_font.py
"""

from pathlib import Path

from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen
from shapely.geometry import Point, box
from shapely.geometry.polygon import orient
from shapely.ops import unary_union

# Bei jeder Änderung am Zeichen hochzählen (auch look.rs): Ein offenes Terminal behält eine geladene Schrift.
FAMILY = "Agent Deck Symbols 2"
OUT = Path(__file__).parent.parent / "resources/papier/fonts/AgentDeckSymbols2-Regular.ttf"
WIDTH, HEIGHT, STROKE, LEFT = 980, 690, 75, 40
LIFT = 64  # rund ein Pixel bei 10,5 pt
CELL = 600  # Zeichenbreite von IBM Plex Mono


def outline():
    left, top, right = 0.31 * HEIGHT, 0.40 * HEIGHT, 0.35 * HEIGHT
    shape = unary_union([
        Point(left, left).buffer(left),
        Point(WIDTH * 0.46, HEIGHT - top).buffer(top),
        Point(WIDTH - right, right).buffer(right),
        box(left, 0, WIDTH - right, right * 1.15),
    ])
    return shape.buffer(25).buffer(-50).buffer(25)


def glyph():
    pen = TTGlyphPen(None)
    outer = outline()
    for ring in (orient(outer, -1).exterior, orient(outer.buffer(-STROKE), 1).exterior):
        points = [(round(x + LEFT), round(y + LIFT)) for x, y in ring.coords[:-1]]
        pen.moveTo(points[0])
        for p in points[1:]:
            pen.lineTo(p)
        pen.closePath()
    return pen.glyph()


fb = FontBuilder(1000, isTTF=True)
fb.setupGlyphOrder([".notdef", "cloud"])
fb.setupCharacterMap({0xE753: "cloud"})
fb.setupGlyf({".notdef": TTGlyphPen(None).glyph(), "cloud": glyph()})
fb.setupHorizontalMetrics({".notdef": (CELL, 0), "cloud": (CELL, LEFT)})
fb.setupHorizontalHeader(ascent=1025, descent=-275)
fb.setupNameTable({"familyName": FAMILY, "styleName": "Regular", "uniqueFontIdentifier": FAMILY, "fullName": FAMILY,
                   "psName": "AgentDeckSymbols2-Regular", "version": "Version 1.000"})
fb.setupOS2(sTypoAscender=780, sTypoDescender=-220, usWinAscent=1025, usWinDescent=275, sCapHeight=698, sxHeight=516)
fb.setupPost(isFixedPitch=1)
fb.font["head"].created = fb.font["head"].modified = 0
fb.font.recalcTimestamp = False
fb.save(OUT)
