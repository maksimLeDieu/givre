# givre-widgets

Widgets on the Givre desktop: clock, calendar, weather, performance, music, note, photo.
Rust, libcosmic at the revision of COSMIC 1.12, software renderer (no video memory used, games keep it all).

## Build
    cargo build --release          # needs: rust, pkgconf, libxkbcommon, wayland, mold not required
    cargo test --release

## How it works
- One transparent surface per screen, layer `bottom`, above the desktop icons. Only the cards catch the
  mouse (input region) and only the cards are blurred by the compositor (ext-background-effect).
- Nothing is redrawn when nothing changes: the clock wakes once a minute (once a second for the dial or
  while music plays), performance every 2 s, weather every 30 min.
- `givre-widgets --galerie [SCREEN]` opens the gallery. One instance: the second call talks to the first.
- Files: `~/.config/givre/widgets.json` (cards, notes), `$XDG_RUNTIME_DIR/givre-bureau/widgets.json`
  (places taken, read by our cosmic-files-applet so that icons move out of the way).
- `~/.local/state/givre/ecran-widgets`: the first screen ever seen. The cards that nobody has moved to another screen
  live there, even after it was turned off and on again (0.4.3: before, they stayed on the other one).
- Weather: Open-Meteo, through `curl`, only once the person has chosen a city. Only the coordinates are sent.
- Music: MPRIS (Spotify, browsers, VLC...). GPU: NVML opened at run time, or sysfs for AMD.

## Sources
main (command line), app (state, surfaces, gestures), modele (cards, grid, saving), toile (moves the cards),
vues (what cards show), dessins (dial, rings, curves), images (photos, covers), systeme, meteo, musique.

## Traps
- A drawing on a `canvas` must be cached (`dessins::Memoire`): otherwise the engine repaints it at each
  frame and forgets the width of the strokes at the edges.
- Do not use `border_radius` of images: it leaves a light fringe. `images.rs` rounds them once.
- At start the loop may sleep with the arrival of the screen still in its queue: see the reminder in
  `App::subscription`. Without it the desktop stayed empty about 3 times out of 4 when no card ticks each second.
- The blur region must be sent with each move of the card, not at the next frame: otherwise it trails behind.
- What is sent to a surface before it has drawn once can be lost (`Ecran::images`): without this the mouse goes
  through the cards. After that, zones are sent only when they change.
- Do not look an icon up by name in a view: libcosmic searches the disk each time. Use `vues::signe`.
- libcosmic programs may crash in the C libraries at exit: we leave with `_exit`.
