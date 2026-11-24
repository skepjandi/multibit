# MultiBit logo

Mark: an indigo (`#2b2a6f`) rounded tile holding a tiled window layout in white, mint (`#7cf0c8`) and amber (`#ffb547`).

- `make-logo.py` regenerates every SVG (needs `pip install fonttools`; run from the repo root: `python3 assets/logo/make-logo.py`). The wordmark text is converted to paths from IBM Plex Mono SemiBold (SIL OFL 1.1, `ui/qml/style/fonts/`).
- Rasters were produced from `multibit-icon.svg` with `rsvg-convert`; `multibit.icns` with `iconutil`; `multibit.ico` with ImageMagick.
