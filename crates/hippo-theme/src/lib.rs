//! Hippocodex paint tokens: colours ([`theme`]) and bundled fonts
//! ([`fonts`]) for the GPUI shell — the single source of paint colours.
//! Colour literals anywhere else are rejected by
//! `scripts/check_source.py`.
//!
//! Only the built-in dark theme exists today (the app's original
//! hard-coded palette); a light theme would swap these values with no
//! call-site change.

pub mod fonts;
pub mod theme;

pub use theme::Theme;
