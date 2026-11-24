from fontTools.ttLib import TTFont
from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen

FONT = "ui/qml/style/fonts/IBMPlexMono-SemiBold.ttf"  # run from the repo root
INDIGO, MINT, AMBER, WHITE = "#2b2a6f", "#7cf0c8", "#ffb547", "#ffffff"

def text_path(text, size, tracking):
    f = TTFont(FONT); gs = f.getGlyphSet(); cmap = f.getBestCmap(); upm = f["head"].unitsPerEm
    s = size / upm; x = 0.0; parts = []
    for ch in text:
        g = cmap[ord(ch)]
        pen = SVGPathPen(gs)
        # flip y: font units are y-up
        gs[g].draw(TransformPen(pen, (s, 0, 0, -s, x, 0)))
        parts.append(pen.getCommands())
        x += gs[g].width * s + tracking
    return " ".join(parts), x - tracking

# The mark: an indigo rounded tile holding a tiled window layout (one tall pane, a mint pane,
# an amber and a white bar). Coordinates are on a 256 grid; the tile spans 16..240.
TILE = f"""<rect x="16" y="16" width="224" height="224" rx="56" fill="{INDIGO}"/>
  <rect x="48" y="48" width="64" height="160" rx="20" fill="{WHITE}"/>
  <rect x="128" y="48" width="80" height="72" rx="20" fill="{MINT}"/>
  <rect x="128" y="136" width="32" height="72" rx="16" fill="{AMBER}"/>
  <rect x="176" y="136" width="32" height="72" rx="16" fill="{WHITE}"/>"""

def svg(box, w, h, body):
    return f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="{box}" width="{w}" height="{h}" role="img" aria-label="MultiBit">
  <title>MultiBit</title>
  {body}
</svg>
'''

# ---- mark / app icon / tray: the tile alone (same artwork, rasterised at different sizes) ----
def mark(size):
    return svg("16 16 224 224", size, size, TILE)

# ---- horizontal lockup: tile + MULTIBIT ----
def lockup(ink, sub):
    d, w = text_path("MULTIBIT", 56, 9)
    ds, ws = text_path("desktop control", 21, 2)
    W = 120 + 40 + max(w, ws) + 8
    body = f'''<g transform="scale(0.5357) translate(-16 -16)">
  {TILE}
  </g>
  <path transform="translate(160 66)" fill="{ink}" d="{d}"/>
  <path transform="translate(161 102)" fill="{sub}" d="{ds}"/>'''
    return svg(f"0 0 {W:.0f} 120", f"{W:.0f}", 120, body)

w = lambda p, s: open(p, "w").write(s)
w("assets/logo/multibit-mark.svg", mark(120))
w("assets/logo/multibit-icon.svg", mark(1024))
w("assets/logo/multibit-logo-dark.svg", lockup("#ece9e2", "#9a9da5"))
w("assets/logo/multibit-logo-light.svg", lockup("#0a0b0d", "#62666e"))
print("ok")
