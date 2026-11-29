# MultiBit UI design brief

**Tone — instrument panel.** A dark rack-unit control surface: indigo-tinted graphite ground, hairline borders,
square-ish corners (2 px), data first. Nothing decorative that is not also information.

**Color.** `Theme.bg0..bg3` graphite surfaces with the logo's indigo cast (`Theme.brand` `#2b2a6f` marks the selected rail row), `Theme.line/line2` hairlines. Warm-white text
(`Theme.text`), `Theme.dim`, `Theme.faint`. One accent, a light indigo `#8d8cff` (the logo tile's hue) (selection, the primary
action, the live series). Status only: `ok` the logo's mint `#7cf0c8`, `warn` orange, `bad` red. Never use the
accent for status and never use status colors for decoration.

**Type.** IBM Plex Mono (SIL OFL 1.1, bundled) for every label, number, path and state word,
uppercase + letter-spaced for captions; IBM Plex Sans for names and prose. Numbers that matter are
big mono (`Readout`). No other fonts.

**Spatial.** Fixed 236 px rail, 28 px page margins, 14 px gutters. Panels are `Card` (caption strip
+ body); page titles are `PageHeader`. Align to the grid; rows of tiles use `fillHeight` so tops and
bottoms line up.

**Motion.** Functional only: the rail marker slides, pages fade-and-rise once (240 ms), meters ease,
the daemon dot breathes. No bounce, no per-item stagger.

**Signature.** Segmented tick meters (`ProgressBar` is 40 ticks) and big mono readouts.

**Rules.** All colors from `Theme`; no hard-coded hex in pages. Everything that looks clickable is
a real control (`Button`, `ItemDelegate`, ...). `Button.highlighted` = the one primary action per
view. All strings through `qsTr`. Only LGPL Qt modules.

**Components.** `Card`, `Readout`, `PageHeader`, `Badge`, `LineChart`, `DirectionPad`, `ErrorNote`
(app module) and the controls style in `qml/style/` (module `OWStyle`, which also holds `Theme`).
