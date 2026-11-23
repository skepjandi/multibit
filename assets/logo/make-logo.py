from fontTools.ttLib import TTFont
from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.pens.transformPen import TransformPen

FONT = "ui/qml/style/fonts/IBMPlexMono-SemiBold.ttf"  # run from the repo root
AMBER = "#ffb224"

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

def tiles(x0, y0, size, gap, radius, neutral):
    out = []
    for i in range(4):
        cx = x0 + (i % 2) * (size + gap); cy = y0 + (i // 2) * (size + gap)
        fill = AMBER if i == 3 else neutral
        out.append(f'<rect x="{cx}" y="{cy}" width="{size}" height="{size}" rx="{radius}" fill="{fill}"/>')
    return "\n    ".join(out)

# ---- mark only (transparent): 2x2 tiles ----
def mark(neutral):
    return f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 120 120" width="120" height="120" role="img" aria-label="OpenWindow">
  <title>OpenWindow</title>
  {tiles(0,0,54,12,3,neutral)}
</svg>
'''
# ---- horizontal lockup: mark + OPENWINDOW ----
def lockup(neutral, ink, sub):
    d, w = text_path("OPENWINDOW", 56, 9)
    ds, ws = text_path("desktop control", 21, 2)
    W = 120 + 40 + max(w, ws) + 8
    return f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W:.0f} 120" width="{W:.0f}" height="120" role="img" aria-label="OpenWindow">
  <title>OpenWindow</title>
  {tiles(0,0,54,12,3,neutral)}
  <path transform="translate(160 66)" fill="{ink}" d="{d}"/>
  <path transform="translate(161 102)" fill="{sub}" d="{ds}"/>
</svg>
'''
# ---- app icon: dark rounded square, mark centered ----
def icon():
    return f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024" width="1024" height="1024" role="img" aria-label="OpenWindow">
  <title>OpenWindow</title>
  <defs>
    <linearGradient id="bg" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#1a1c21"/><stop offset="1" stop-color="#0a0b0d"/>
    </linearGradient>
  </defs>
  <rect x="0" y="0" width="1024" height="1024" rx="228" fill="url(#bg)"/>
  <rect x="3" y="3" width="1018" height="1018" rx="225" fill="none" stroke="#353941" stroke-width="6"/>
  {tiles(212,212,270,72,22,"#4a4f59")}
</svg>
'''
# ---- tray / small glyph: no background, bolder gap ----
def glyph():
    return f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" width="64" height="64" role="img" aria-label="OpenWindow">
  <title>OpenWindow</title>
  {tiles(4,4,26,4,2,"#9a9da5")}
</svg>
'''
w = lambda p, s: open(p, "w").write(s)
w("assets/logo/openwindow-mark.svg", mark("#4a4f59"))
w("assets/logo/openwindow-mark-light.svg", mark("#c4c7ce"))
w("assets/logo/openwindow-logo-dark.svg", lockup("#4a4f59", "#ece9e2", "#9a9da5"))
w("assets/logo/openwindow-logo-light.svg", lockup("#c4c7ce", "#0a0b0d", "#62666e"))
w("assets/logo/openwindow-icon.svg", icon())
w("assets/logo/openwindow-glyph.svg", glyph())
print("ok")
