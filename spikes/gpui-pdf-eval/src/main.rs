//! M0 spike host (docs/SPIKE_GPUI_PDF.md, Day 1 gate):
//! stock GPUI-pre 0.3.12 window hosting one gpui-pdf `PdfView`.
//! Usage: gpui-pdf-eval <file.pdf>
//! Day-1 pass = builds unmodified + window opens + document scrolls.

use std::path::PathBuf;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{div, App, Context, Entity, Render, Window, WindowOptions};
use gpui_pdf::{PdfEvent, PdfStyle, PdfView};

struct Root {
    pdf: Entity<PdfView>,
}

impl Root {
    fn new(pdf: Entity<PdfView>, cx: &mut Context<Self>) -> Self {
        // G4: drive the locked-state flow. A real host renders a password
        // prompt here; the spike auto-unlocks with SPIKE_PDF_PASSWORD
        // (default "spike", the corpus password) when LockChanged fires.
        let password = std::env::var("SPIKE_PDF_PASSWORD").unwrap_or_else(|_| "spike".into());
        let weak = pdf.downgrade();
        cx.subscribe(&pdf, move |_, _, event, cx| {
            if matches!(event, PdfEvent::LockChanged) {
                if let Some(pdf) = weak.upgrade() {
                    pdf.update(cx, |view, cx| {
                        if view.is_locked() {
                            view.unlock(password.clone(), cx);
                        }
                    });
                }
            }
        })
        .detach();
        Self { pdf }
    }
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
            cx.new(|cx| Root::new(pdf, cx))
        })
        .expect("failed to open spike window");
    });
}
