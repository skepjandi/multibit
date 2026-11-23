# OpenWindow logo

Mark: a 2x2 grid of tiles, bottom-right tile in the amber accent (`#ffb224`).

- `make-logo.py` regenerates every SVG (needs `pip install fonttools`; run from the repo root: `python3 assets/logo/make-logo.py`). The wordmark text is converted to paths from IBM Plex Mono SemiBold (SIL OFL 1.1, `ui/qml/style/fonts/`).
- Rasters were produced from `openwindow-icon.svg` with `rsvg-convert`; `openwindow.icns` with `iconutil`; `openwindow.ico` with ImageMagick.
