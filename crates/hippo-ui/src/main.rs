//! Hippocodex v2 binary.
//! Usage: hippo-ui [file.pdf]   (no arg = library; arg = open directly)

use std::path::PathBuf;

use gpui::prelude::*;
use gpui::{App, WindowOptions};
use hippo_ui::{AppView, workspace_dir};

fn main() {
    let initial = std::env::args().nth(1).map(PathBuf::from);
    let workspace = workspace_dir();

    gpui_platform::application().run(move |cx: &mut App| {
        cx.open_window(WindowOptions::default(), |window, cx| {
            let view = cx.new(|cx| AppView::new(workspace.clone(), initial.clone(), cx));
            let focus = view.read(cx).focus_handle();
            window.focus(&focus, cx);
            view
        })
        .expect("failed to open window");
    });
}
