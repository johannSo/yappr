//! An audio file and its text. Files get here by dropping them anywhere on the
//! window, or with the button on the first page.

use super::{
    main_window::{Main, Page},
    parts::{self, Face, Fit, Icon, Look, button, face, heading, icon, text},
    theme::{TEXT, Theme},
};
use gpui_kit::{prelude::*, *};
use std::path::PathBuf;
use yappr_core::{
    app::Do,
    view::{File, FileStage},
};

impl Main {
    /// The button on the first page. It leads back to the file, if there is
    /// one.
    pub fn file_button(&self, t: &Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        let words = match self.view.file.as_ref().map(|f| &f.stage) {
            None => "Transcribe a file".to_owned(),
            Some(FileStage::Reading) => "Reading a file".to_owned(),
            Some(FileStage::Transcribing { percent }) => format!("Transcribing, {percent} %"),
            Some(FileStage::Done { .. } | FileStage::Failed { .. }) => "Show the file".to_owned(),
        };
        let open = self.view.file.is_some();
        button("file", Look::Soft, Fit::Large, t)
            .child(icon(Icon::File, 20.))
            .child(parts::label(words))
            .on_click(cx.listener(move |this, _, window, cx| {
                if open {
                    this.go(Page::File, cx);
                } else {
                    this.choose_file(window, cx);
                }
            }))
    }

    fn choose_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Transcribe".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let chosen = chosen.await;
            let _ = this.update(cx, |this, cx| match chosen {
                Ok(Ok(Some(paths))) => this.open_files(&paths, cx),
                // Closed without choosing.
                Ok(Ok(None)) => {}
                Ok(Err(e)) => {
                    log::warn!("there is no window for choosing files: {e:#}");
                    this.toast("Drop the file onto this window instead", None, cx);
                }
                Err(_) => {}
            });
        })
        .detach();
    }

    pub fn open_files(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        let busy = self.view.file.as_ref().is_some_and(File::is_busy);
        match paths {
            [] => {}
            [path] if !busy => self.core.act(Do::OpenFile(path.clone())),
            _ => self.toast("One file at a time, please", None, cx),
        }
    }

    /// Shows a file as soon as it's there, and leaves when it's closed.
    pub fn file_changed(&mut self, before: Option<&File>, cx: &mut Context<Self>) {
        match &self.view.file {
            Some(file) if before.is_none_or(|b| b.id != file.id) => self.go(Page::File, cx),
            None if self.page == Page::File => self.go(Page::Dictation, cx),
            _ => {}
        }
    }

    pub fn render_file(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(file) = self.view.file.clone() else {
            return self.render_dictation(t, cx);
        };
        let body = match file.stage {
            FileStage::Reading => self.file_on_its_way("Reading the file", 0, t, cx),
            FileStage::Transcribing { percent } => {
                self.file_on_its_way("Writing down what’s said", percent, t, cx)
            }
            FileStage::Done { text, damaged } => {
                let note = if damaged {
                    "Part of this file is damaged, so some of the text may be missing"
                } else {
                    "This text isn’t in your history. It’s here until you close it"
                };
                self.file_result(None, Some(text.into()), note, false, t, cx)
            }
            FileStage::Failed {
                reason,
                more,
                again,
                text,
            } => self.file_result(Some(reason), text.map(Into::into), more, again, t, cx),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(self.title(file.name, t, cx))
            // As high as its text, up to the end of the window.
            .child(body.min_h_0().mb(px(14.)))
            .into_any_element()
    }

    fn file_on_its_way(
        &self,
        title: &'static str,
        percent: u32,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .h(px(260.))
                    .rounded(px(40.))
                    .bg(t.field)
                    .overflow_hidden()
                    .child(self.writing.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(18.))
                    .p(px(20.))
                    .pt(px(26.))
                    .child(
                        div().child(heading(title, 26.).text_color(t.ink)).child(
                            text("You can dictate meanwhile. That always goes first.", 15.)
                                .text_color(t.ink_2)
                                .mt(px(4.)),
                        ),
                    )
                    .child(parts::progress(percent, None, 14., t.field, t))
                    .child(
                        div().flex().child(
                            button("cancel", Look::Soft, Fit::Large, t)
                                .child(parts::label("Cancel"))
                                .on_click(
                                    cx.listener(|this, _, _, _| this.core.act(Do::CloseFile)),
                                ),
                        ),
                    ),
            )
    }

    fn file_result(
        &self,
        problem: Option<String>,
        words: Option<SharedString>,
        note: &'static str,
        again: bool,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        // Only one button stands out: what most people want next.
        let copy = words.clone().map(|words| {
            let look = if again { Look::Soft } else { Look::Main };
            button("copy", look, Fit::Large, t)
                .child(icon(Icon::Copy, 20.))
                .child(parts::label("Copy"))
                .on_click(cx.listener(move |this, _, _, cx| this.copy(words.to_string(), cx)))
        });
        let another = if copy.is_none() && !again {
            Look::Main
        } else {
            Look::Soft
        };
        let again = again.then(|| {
            button("again", Look::Main, Fit::Large, t)
                .child(icon(Icon::Retry, 20.))
                .child(parts::label("Try again"))
                .on_click(cx.listener(|this, _, _, _| this.core.act(Do::TryFileAgain)))
        });
        let buttons = div()
            .flex()
            .flex_none()
            .flex_wrap()
            .gap(px(8.))
            .children(again)
            .children(copy)
            .child(
                button("another", another, Fit::Large, t)
                    .child(icon(Icon::File, 20.))
                    .child(parts::label("Another file"))
                    .on_click(cx.listener(|this, _, window, cx| this.choose_file(window, cx))),
            )
            .child(
                button("close", Look::Plain, Fit::Large, t)
                    .child(parts::label("Close"))
                    .on_click(cx.listener(|this, _, _, _| this.core.act(Do::CloseFile))),
            );
        let small = |words: &'static str| text(words, 15.).text_color(t.ink_2);
        let failed = problem.is_some();
        let top = problem.map(|problem| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(16.))
                .child(face(Face::Upset, 56.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(heading(problem, 26.))
                        .child(small(note)),
                )
        });
        div()
            .flex()
            .flex_col()
            .gap(px(22.))
            .p(px(30.))
            .rounded(px(32.))
            .bg(t.raised)
            .children(top)
            .children(words.map(|words| {
                div()
                    .id("words")
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .font_family(TEXT)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(24.))
                    .line_height(px(33.))
                    .text_color(t.ink)
                    .child(words)
            }))
            .child(buttons)
            .when(!failed, |s| s.child(small(note).flex_none()))
    }
}

/// Covers the window while a file hovers above it.
pub fn drop_here(t: &Theme) -> impl IntoElement + use<> {
    deferred(
        div()
            .id("drop-here")
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .bg(t.panel)
            .opacity(0.)
            .drag_over::<ExternalPaths>(|s, _, _, _| s.opacity(0.97))
            .child(face(Face::Calm, 96.))
            .child(heading("Drop it here", 36.).mt(px(24.)).text_color(t.ink))
            .child(
                text("Yappr writes down what’s said in it", 15.)
                    .mt(px(6.))
                    .text_color(t.ink_2),
            ),
    )
    .with_priority(4)
}
