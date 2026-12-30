//! Hippocodex v2 binary.
//! Usage: hippo-ui [file.pdf]   (no arg = library; arg = open directly;
//! a second launch forwards its file to the already-running window)

use std::path::PathBuf;

use gpui::prelude::*;
use gpui::{App, WindowOptions};
use hippo_ui::single_instance::{Role, acquire};
use hippo_ui::{AppView, workspace_dir};

fn main() {
    let initial = std::env::args().nth(1).map(PathBuf::from);
    let workspace = workspace_dir();
    let _ = std::fs::create_dir_all(&workspace);

    let instance = match acquire(&workspace, initial.as_deref()) {
        Role::Primary(handle) => handle,
        Role::Secondary => {
            println!("Hippocodex is already running; forwarded to its window.");
            return;
        }
    };

    gpui_platform::application()
        .with_assets(hippo_ui::Assets)
        .run(move |cx: &mut App| {
            hippo_ui::register_fonts(cx);
            cx.open_window(WindowOptions::default(), |window, cx| {
                let window_width = f32::from(window.bounds().size.width);
                let view = cx.new(|cx| {
                    AppView::new(
                        workspace.clone(),
                        initial.clone(),
                        Some(instance),
                        Some(window_width),
                        cx,
                    )
                });
                let focus = view.read(cx).focus_handle();
                window.focus(&focus, cx);
                view.update(cx, |this, cx| this.start_instance_poller(window, cx));
                view
            })
            .expect("failed to open window");
        });
}
