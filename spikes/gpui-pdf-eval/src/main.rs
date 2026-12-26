//! M0 spike host (docs/SPIKE_GPUI_PDF.md):
//! stock GPUI-pre 0.3.12 window hosting gpui-pdf `PdfView`(s).
//! Usage: gpui-pdf-eval <file.pdf>
//!
//! G9 harness: toolbar buttons open extra PdfView tabs (same file) and
//! close the top one via `PdfView::release(window, cx)` before drop.
//! Manual protocol: open/close tabs repeatedly while watching RSS —
//! textures must be freed on close, not leaked per cycle.

use std::path::PathBuf;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{div, App, Context, Entity, Render, Window, WindowOptions};
use gpui_pdf::{PdfEvent, PdfStyle, PdfView};

struct Root {
    tabs: Vec<Entity<PdfView>>,
    path: PathBuf,
}

impl Root {
    fn new(path: PathBuf, window: &Window, cx: &mut Context<Self>) -> Self {
        let mut root = Self { tabs: Vec::new(), path };
        root.add_tab(cx);
        // G9 automation: SPIKE_AUTO_CYCLES=N repeatedly opens then closes a
        // tab (release() before drop) so an external RSS sampler can watch
        // for texture leaks without manual clicks.
        if let Ok(n) = std::env::var("SPIKE_AUTO_CYCLES") {
            if let Ok(cycles) = n.parse::<usize>() {
                cx.spawn_in(window, async move |this, cx| {
                    for _ in 0..cycles {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(700))
                            .await;
                        let _ = this.update_in(cx, |this, _window, cx| {
                            this.add_tab(cx);
                            cx.notify();
                        });
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(700))
                            .await;
                        let _ = this.update_in(cx, |this, window, cx| {
                            this.close_tab(window, cx);
                        });
                    }
                })
                .detach();
            }
        }
        root
    }

    fn add_tab(&mut self, cx: &mut Context<Self>) {
        let pdf = cx.new(|cx| {
            PdfView::new(
                self.path.clone(),
                Rc::new(PdfStyle::default),
                Rc::new(|| 1.0),
                cx,
            )
        });
        // G4: auto-unlock on LockChanged (spike password; real hosts prompt).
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
        self.tabs.push(pdf);
    }

    fn close_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.len() > 1 {
            let view = self.tabs.pop().expect("len checked");
            view.update(cx, |view, cx| view.release(window, cx));
            cx.notify();
        }
    }
}

impl Render for Root {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Diagnostic: SPIKE_RAW_LAYOUT=1 skips toolbar/flex wrapper (Day-1 layout).
        if std::env::var_os("SPIKE_RAW_LAYOUT").is_some() {
            if let Some(pdf) = self.tabs.first() {
                return div().size_full().child(pdf.clone());
            }
        }
        let mut col = div()
            .flex()
            .flex_col()
            .size_full()
            .child(
                div()
                    .flex()
                    .gap_2()
                    .p_2()
                    .child(div().id("open-tab").cursor_pointer().on_click(cx.listener(|this, _, _, cx| {
                        this.add_tab(cx);
                        cx.notify();
                    })).child("Open tab"))
                    .child(div().id("close-tab").cursor_pointer().on_click(cx.listener(|this, _, window, cx| {
                        this.close_tab(window, cx);
                    })).child("Close tab")),
            );
        col = match self.tabs.last() {
            Some(pdf) => col.child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(pdf.clone()),
            ),
            None => col.child(div().child("no tabs")),
        };
        col
    }
}

fn main() {
    let Some(path) = std::env::args().nth(1).map(PathBuf::from) else {
        eprintln!("usage: gpui-pdf-eval <file.pdf>");
        std::process::exit(2);
    };

    gpui_platform::application().run(move |cx: &mut App| {
        cx.open_window(WindowOptions::default(), |window, cx| {
            cx.new(|cx| Root::new(path.clone(), window, cx))
        })
        .expect("failed to open spike window");
    });
}
