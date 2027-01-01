# hippo-theme

Colour tokens and bundled fonts for the GPUI shell: the only crate
allowed colour literals (enforced by `scripts/check_source.py`,
Kitab-style), and home of `fonts` (subset TTF registration + the
UI/note font option lists: Inter, Geist, Google Sans, Comic Relief,
Handwriting).


`Theme::dark()` is the built-in palette (extracted verbatim from the
shell's original hard-coded colours). Views read tokens at paint time via
`crate::theme()` in `hippo-ui` (alpha overlays: `theme().overlay(a)`;
scrims: `theme().scrim(a)`), so a light theme later is a value swap, not a
call-site sweep. JSON/user-overridable themes and density tokens are owed
when a second theme lands.
