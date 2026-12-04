"""Run with uv after replacing the bundled Codicon TTF with an upstream copy."""
# /// script
# dependencies = ["fonttools==4.69.1"]
# ///

from pathlib import Path

from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib import TTFont

# Standard GPUI on macOS rejects families without an 'm' for measuring text.
# Supply a simple lowercase m at the icon advance width. Append it to preserve
# all existing glyph indices, including those referenced by ligatures.
path = Path(__file__).resolve().parents[1] / "crates/dotdir/assets/codicons/codicon.ttf"
font = TTFont(path, recalcTimestamp=False)
if ord("m") in font.getBestCmap():
    raise SystemExit("Font already contains m")
if font["head"].unitsPerEm != 300:
    raise SystemExit("Update the outline for the new units per em")

pen = TTGlyphPen(None)
pen.moveTo((36, 0))
pen.lineTo((36, 162))
pen.lineTo((62, 162))
pen.lineTo((62, 142))
pen.qCurveTo((104, 190), (150, 139))
pen.qCurveTo((184, 179), (229, 160))
pen.qCurveTo((264, 148), (264, 94))
pen.lineTo((264, 0))
pen.lineTo((236, 0))
pen.lineTo((236, 94))
pen.qCurveTo((236, 141), (201, 141))
pen.qCurveTo((164, 141), (164, 91))
pen.lineTo((164, 0))
pen.lineTo((136, 0))
pen.lineTo((136, 94))
pen.qCurveTo((136, 141), (101, 141))
pen.qCurveTo((64, 141), (64, 91))
pen.lineTo((64, 0))
pen.closePath()
font["glyf"]["m"] = pen.glyph()
font["hmtx"]["m"] = (300, 36)
for table in font["cmap"].tables:
    if table.isUnicode():
        table.cmap[ord("m")] = "m"
font["OS/2"].usFirstCharIndex = ord("m")
font.save(path)
