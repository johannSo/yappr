//! Clean-up in the settings: the switch, and the model it needs.

use super::{
    main_window::Main,
    menu::{Choice, act},
    models::explain_download,
    parts::{self, Fit, Icon, Look, button, icon, icon_button, text},
    theme::Theme,
};
use gpui_kit::{prelude::*, *};
use yappr_core::{
    app::{Do, Get},
    catalog::size,
    clean_up::{NAME, SIZE, Trouble},
};

const ABOUT_THE_MODEL: &str = "needs about as much memory while you dictate";

fn explain(trouble: &Trouble, noun: &str) -> String {
    let why = match trouble {
        Trouble::Slow => format!("This {noun} was too slow for it"),
        Trouble::NoMemory => format!("This {noun} has too little free memory"),
        Trouble::Crashed | Trouble::Refused(_) | Trouble::Failed(_) => "It didn’t work".into(),
    };
    format!("{why}, so your words stay as you say them for now")
}

impl Main {
    pub fn clean_up_rows(&self, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let on = self.view.settings.dictation.clean_up;
        let state = &self.view.clean_up;
        let below = match &state.trouble {
            Some(trouble) if on => explain(trouble, self.view.noun()),
            _ => "Takes out “um” and repeated words and fixes the grammar, in English and German"
                .into(),
        };
        let switch = self.switch_row("clean-up", "Clean up what I say", below, on, t, cx, {
            |this, on, _, _| this.change(move |s| s.dictation.clean_up = on)
        });
        let mut rows = vec![switch.into_any_element()];
        if on || state.installed || state.download.is_some() {
            rows.push(self.clean_up_model(t, cx));
        }
        rows
    }

    fn clean_up_model(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let state = &self.view.clean_up;
        let here = format!("this {}", self.view.noun());
        let problem = state.download.as_ref().and_then(|d| d.problem);
        let running = state.download.as_ref().filter(|d| d.problem.is_none());
        let title = format!("Its model, {NAME}");
        let lines = match problem {
            Some(problem) => parts::two_lines(title, "", t).child(
                text(explain_download(problem, &here), 13.)
                    .mt(px(-18.))
                    .line_height(px(18.))
                    .text_color(t.danger),
            ),
            None => {
                let below = format!("{}, {ABOUT_THE_MODEL}", size(SIZE));
                parts::two_lines(title, below, t)
            }
        };
        let row = parts::row(t).pr(px(14.)).child(lines.min_w(px(190.)));
        if let Some(download) = running {
            return row
                .child(div().w(px(180.)).min_w(px(48.)).child(parts::progress(
                    download.percent(),
                    None,
                    12.,
                    t.field_in_row(),
                    t,
                )))
                .child(
                    text(format!("{}%", download.percent()), 13.)
                        .flex_none()
                        .w(px(36.))
                        .text_right()
                        .text_color(t.ink_2),
                )
                .child(
                    button("stop-clean-up", Look::Soft, Fit::Small, t)
                        .child(parts::label("Cancel"))
                        .on_click(
                            cx.listener(|this, _, _, _| this.core.act(Do::CleanUp(Get::Nothing))),
                        ),
                )
                .into_any_element();
        }
        if state.installed {
            return row
                .child(
                    icon_button("delete-clean-up", Icon::Delete, "Delete", t).on_click(
                        cx.listener(|this, _, window, cx| this.ask_to_delete_it(window, cx)),
                    ),
                )
                .into_any_element();
        }
        row.child(
            button("download-clean-up", Look::Soft, Fit::Small, t)
                .child(icon(Icon::Download, 18.))
                .child(parts::label(if problem.is_some() {
                    "Try again"
                } else {
                    "Download"
                }))
                .on_click(cx.listener(|this, _, _, _| this.core.act(Do::CleanUp(Get::Model)))),
        )
        .into_any_element()
    }

    fn ask_to_delete_it(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (freed, noun) = (size(SIZE), self.view.noun());
        let used = if self.view.settings.dictation.clean_up {
            "Until you download it again, your words stay as you say them."
        } else {
            "You can download it again later."
        };
        let choices = vec![
            Choice {
                label: "Cancel",
                look: Look::Plain,
                act: act(|_, _, _| {}),
            },
            Choice {
                label: "Delete",
                look: Look::Danger,
                act: act(|this, _, cx| {
                    this.core.act(Do::CleanUp(Get::RidOfIt));
                    this.toast(format!("{NAME} deleted"), None, cx);
                }),
            },
        ];
        self.ask(
            format!("Delete {NAME}?"),
            format!("This frees {freed} on this {noun}. {used}"),
            440.,
            choices,
            window,
            cx,
        );
    }
}
