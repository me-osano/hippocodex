//! M0 spike host (docs/SPIKE_GPUI_PDF.md, Day 1 gate):
//! stock GPUI-pre 0.3.12 window hosting one gpui-pdf `PdfView`.
//! Usage: gpui-pdf-eval <file.pdf>
//! Day-1 pass = builds unmodified + window opens + document scrolls.

use std::path::PathBuf;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{div, App, Context, Entity, Render, Window, WindowOptions};
use gpui_pdf::{PdfStyle, PdfView};

struct Root {
    pdf: Entity<PdfView>,
}

impl Render for Root {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.pdf.clone())
    }
}

fn main() {
    let Some(path) = std::env::args().nth(1).map(PathBuf::from) else {
        eprintln!("usage: gpui-pdf-eval <file.pdf>");
        std::process::exit(2);
    };

    gpui_platform::application().run(move |cx: &mut App| {
        let pdf = cx.new(|cx| {
            PdfView::new(
                path.clone(),
                Rc::new(PdfStyle::default),
                Rc::new(|| 1.0),
                cx,
            )
        });

        cx.open_window(WindowOptions::default(), |_window, cx| {
            cx.new(|_cx| Root { pdf })
        })
        .expect("failed to open spike window");
    });
}
