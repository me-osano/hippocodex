# hippo-theme

> Placeholder — crate lands in M1/M2.

Colour tokens, theme definitions (JSON, user-overridable), accent/contrast
maths, density. **The only crate allowed colour literals** — enforced by the
source-hygiene CI script (TESTING.md), Kitab-style.

Consumers read tokens at paint time (gpui-pdf's theme-closure pattern) so
theme switching is live and per-window, with no push notifications.
