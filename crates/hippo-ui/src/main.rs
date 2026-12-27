//! Hippocodex v2 binary (M1): single-window host for `ReaderView`.
//! Usage: hippo-ui <file.pdf>

use std::path::PathBuf;

use gpui::prelude::*;
use gpui::{App, WindowOptions};
use hippo_ui::ReaderView;

fn main() {
    let Some(path) = std::env::args().nth(1).map(PathBuf::from) else {
        eprintln!("usage: hippo-ui <file.pdf>");
        std::process::exit(2);
    };

    gpui_platform::application().run(move |cx: &mut App| {
        cx.open_window(WindowOptions::default(), |_window, cx| {
            cx.new(|cx| ReaderView::new(path.clone(), cx))
        })
        .expect("failed to open window");
    });
}
