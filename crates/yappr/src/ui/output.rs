//! How a text comes out: capital letters, full stops, spaces and filler words.

use super::{
    main_window::{Main, Page},
    menu::{Item, act},
    parts::{self, Fit, Icon, Look, button, field, icon, text},
    theme::Theme,
    vocabulary::put_back,
};
use component::input::{Input, InputEvent, InputState};
use gpui_kit::{prelude::*, *};
use yappr_core::{
    languages,
    output::shape,
    settings::{FullStop, Letters, Refused, Settings},
};

const LETTERS: [Letters; 3] = [Letters::AsHeard, Letters::CapitalStart, Letters::Small];
const FULL_STOPS: [FullStop; 3] = [FullStop::AsHeard, FullStop::Always, FullStop::Never];

/// The name of a choice, and what it does.
fn about_letters(letters: Letters) -> (&'static str, &'static str) {
    match letters {
        Letters::AsHeard => ("As heard", "The way the model writes them"),
        Letters::CapitalStart => (
            "One at the start",
            "“see you in Berlin” becomes “See you in Berlin”",
        ),
        Letters::Small => (
            "Only small letters",
            "“See you in Berlin” becomes “see you in berlin”",
        ),
    }
}

fn about_full_stop(full_stop: FullStop) -> (&'static str, &'static str) {
    match full_stop {
        FullStop::AsHeard => ("As heard", "The way the model writes it"),
        FullStop::Always => ("Always", "“See you soon” becomes “See you soon.”"),
        FullStop::Never => ("Never", "“See you soon.” becomes “See you soon”"),
    }
}

fn explain(refused: Refused) -> &'static str {
    match refused {
        Refused::Odd => "Only words and short phrases can be left out",
        Refused::Known => "You already have this one",
        Refused::Full => "That’s as many words as Yappr can remember. Delete one first",
    }
}

/// Two texts in a row, so each choice changes something: the first has no
/// capital and no full stop, the second has both.
fn preview(settings: &Settings) -> String {
    let speaks = settings.language.as_ref().or(settings.languages.first());
    let german = speaks.is_some_and(|l| languages::identity(l) == "de");
    let said = if german {
        ["äh, ruf bitte Ada an", "Der, äh, Bericht ist fertig."]
    } else {
        ["uh, please call Ada", "The, uh, report is done."]
    };
    said.map(|text| shape(settings, text)).concat()
}

pub struct OutputPage {
    word: Entity<InputState>,
    problem: Option<&'static str>,
}

impl OutputPage {
    pub fn new(window: &mut Window, cx: &mut Context<Main>) -> Self {
        let word = cx.new(|cx| {
            InputState::new(window, cx).placeholder("A word or a phrase, like “you know”")
        });
        cx.subscribe_in(&word, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } => this.add_filler(window, cx),
            InputEvent::Change => {
                this.output.problem = None;
                cx.notify();
            }
            _ => {}
        })
        .detach();
        Self {
            word,
            problem: None,
        }
    }
}

impl Main {
    /// The way to this page, in Settings.
    pub fn output_row(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let hover = t.selected;
        parts::with_ring(parts::row(t).id("output"), t)
            .pl(px(18.))
            .pr(px(18.))
            .py(px(7.))
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .child(parts::two_lines(
                "How text comes out",
                "Capital letters, full stops, spaces and filler words",
                t,
            ))
            .child(icon(Icon::Forward, 22.).text_color(t.ink_3))
            .on_click(cx.listener(|this, _, _, cx| this.go(Page::Output, cx)))
            .into_any_element()
    }

    fn add_filler(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.output.word.clone();
        let word = input.read(cx).value().trim().to_owned();
        input.update(cx, |input, cx| input.focus(window, cx));
        if word.is_empty() {
            return;
        }
        // The change itself happens a moment later, on the hub's thread.
        match self.view.settings.output.clone().skip(&word) {
            Ok(()) => {
                self.change(move |s| {
                    let _ = s.output.skip(&word);
                });
                input.update(cx, |input, cx| input.set_value("", window, cx));
                self.output.problem = None;
            }
            Err(refused) => self.output.problem = Some(explain(refused)),
        }
        cx.notify();
    }

    fn delete_filler(&mut self, word: &str, cx: &mut Context<Self>) {
        let words = &self.view.settings.output.words;
        let Some(at) = words.iter().position(|w| w == word) else {
            return;
        };
        let word = word.to_owned();
        let gone = word.clone();
        self.change(move |s| s.output.words.retain(|w| *w != gone));
        let undo = act(move |this, _, _| {
            let word = word.clone();
            this.change(move |s| put_back(&mut s.output.words, at, word));
        });
        self.toast("Word deleted", Some(("Undo", undo)), cx);
    }

    fn open_letters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = self.view.settings.output.letters;
        let items = LETTERS.map(|letters| {
            Item::new(about_letters(letters).0, move |this, _, _| {
                this.change(move |s| s.output.letters = letters);
            })
            .chosen(letters == chosen)
        });
        let place = self.spots.below("letters");
        self.open_menu(place, 260., None, items.into(), window, cx);
    }

    fn open_full_stops(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = self.view.settings.output.full_stop;
        let items = FULL_STOPS.map(|full_stop| {
            Item::new(about_full_stop(full_stop).0, move |this, _, _| {
                this.change(move |s| s.output.full_stop = full_stop);
            })
            .chosen(full_stop == chosen)
        });
        let place = self.spots.below("full-stop");
        self.open_menu(place, 260., None, items.into(), window, cx);
    }

    pub fn render_output(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let v = self.view.clone();
        let output = &v.settings.output;
        let choice =
            |id: &'static str, title: &'static str, about: (&'static str, &'static str)| {
                let (name, below) = about;
                let button = parts::dropdown(id, name, true, t)
                    .relative()
                    .w(px(260.))
                    .child(self.spots.mark(id));
                let row = parts::row(t)
                    .pr(px(14.))
                    .child(parts::two_lines(title, below, t));
                (row, button)
            };
        let (letters, button_letters) =
            choice("letters", "Capital letters", about_letters(output.letters));
        let letters = letters.child(
            button_letters
                .on_click(cx.listener(|this, _, window, cx| this.open_letters(window, cx))),
        );
        let (full_stop, button_full_stop) = choice(
            "full-stop",
            "Full stop at the end",
            about_full_stop(output.full_stop),
        );
        let full_stop = full_stop.child(
            button_full_stop
                .on_click(cx.listener(|this, _, window, cx| this.open_full_stops(window, cx))),
        );
        let body = div()
            .flex()
            .flex_col()
            .child(parts::section(
                "Preview",
                Some("Two dictations, one after the other".into()),
                t,
            ))
            .child(
                parts::row(t).child(
                    text(preview(&v.settings), 18.)
                        .flex_1()
                        .min_w_0()
                        .text_color(t.ink),
                ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .pt(px(20.))
                    .child(letters)
                    .child(full_stop)
                    .child(self.switch_row(
                        "space-after",
                        "Space after the text",
                        "So the next one doesn’t stick to it",
                        output.space_after,
                        t,
                        cx,
                        |this, on, _, _| this.change(move |s| s.output.space_after = on),
                    ))
                    .child(self.switch_row(
                        "leave-out",
                        "Leave out filler words",
                        "“I, um, think so” becomes “I think so”",
                        output.leave_out,
                        t,
                        cx,
                        |this, on, _, _| this.change(move |s| s.output.leave_out = on),
                    )),
            )
            .when(output.leave_out, |body| {
                body.child(self.fillers(&output.words, t, cx))
            });
        self.scrolling(self.title("How text comes out", t, cx), body)
    }

    fn fillers(&self, words: &[String], t: &Theme, cx: &mut Context<Self>) -> Div {
        let OutputPage { word, problem } = &self.output;
        // The newest is first, next to where it was typed.
        let pills: Vec<_> = words
            .iter()
            .rev()
            .map(|word| self.word_pill(word, Self::delete_filler, t, cx))
            .collect();
        let add = div()
            .flex()
            .gap(px(8.))
            .child(
                field(t)
                    .flex_1()
                    .min_w_0()
                    .when(problem.is_some(), |s| s.border_color(t.danger))
                    .child(
                        Input::new(word)
                            .aria_label("Another word to leave out")
                            .appearance(false),
                    ),
            )
            .child(
                button("add-filler", Look::Soft, Fit::Large, t)
                    .child(parts::label("Add"))
                    .on_click(cx.listener(|this, _, window, cx| this.add_filler(window, cx))),
            );
        div()
            .flex()
            .flex_col()
            .child(
                parts::section(
                    "Filler words",
                    Some("Left out wherever they are words of their own".into()),
                    t,
                )
                .mt(px(14.)),
            )
            .child(add)
            .children(problem.map(|p| text(p, 13.).px(px(20.)).pt(px(8.)).text_color(t.danger)))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .pt(px(10.))
                    .children(pills),
            )
    }
}

#[cfg(test)]
mod tests {
    // Not everything: gpui has a `test` of its own.
    use super::{FULL_STOPS, FullStop, LETTERS, Letters, Settings, preview};

    #[test]
    fn every_choice_shows_in_the_preview() {
        for language in ["en", "de"] {
            let shown = |change: fn(&mut Settings)| {
                let mut settings = Settings {
                    languages: vec![language.into()],
                    ..Settings::default()
                };
                change(&mut settings);
                preview(&settings)
            };
            let mut all = vec![
                shown(|_| {}),
                shown(|s| s.output.letters = Letters::CapitalStart),
                shown(|s| s.output.letters = Letters::Small),
                shown(|s| s.output.full_stop = FullStop::Always),
                shown(|s| s.output.full_stop = FullStop::Never),
                shown(|s| s.output.space_after = true),
                shown(|s| s.output.leave_out = true),
            ];
            assert_eq!(all.len(), LETTERS.len() + FULL_STOPS.len() + 1);
            all.sort();
            all.dedup();
            assert_eq!(all.len(), 7, "{all:?}");
        }
    }

    #[test]
    fn the_preview_is_what_gets_written() {
        let mut settings = Settings::default();
        settings.output.letters = Letters::CapitalStart;
        settings.output.full_stop = FullStop::Always;
        settings.output.space_after = true;
        settings.output.leave_out = true;
        assert_eq!(preview(&settings), "Please call Ada. The report is done. ");
        settings.language = Some("de".into());
        assert_eq!(
            preview(&settings),
            "Ruf bitte Ada an. Der Bericht ist fertig. "
        );
    }
}
