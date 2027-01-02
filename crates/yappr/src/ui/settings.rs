//! Settings and the pages below it.

use super::{
    live_text,
    main_window::{Main, Page},
    menu::{Choice, Item, act},
    parts::{self, Face, Fit, Icon, Look, button, face, heading, icon, text},
    setup::Setup,
    theme::{CODE, Theme},
    updates::short_version,
};
use gpui_kit::{prelude::*, *};
use yappr_core::{
    app::Do,
    languages::{self, Language},
    recorder, report,
    settings::ThemeChoice,
    shortcuts::Shortcuts,
};

const LICENCES: &str = include_str!("../../../../THIRD_PARTY_NOTICES.md");

fn theme_name(theme: ThemeChoice) -> &'static str {
    match theme {
        ThemeChoice::System => "Same as the system",
        ThemeChoice::Light => "Light",
        ThemeChoice::Dark => "Dark",
        ThemeChoice::Cream => "Cream",
        ThemeChoice::Rose => "Rose",
        ThemeChoice::Ocean => "Ocean",
        ThemeChoice::Plum => "Plum",
    }
}

impl Main {
    pub fn load_microphones(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let looking = cx
                .background_executor()
                .spawn(async { recorder::devices() });
            let found = looking.await;
            let _ = this.update(cx, |this, cx| {
                this.microphones = found;
                cx.notify();
            });
        })
        .detach();
    }

    /// The name of the chosen microphone.
    pub fn microphone_name(&self) -> String {
        let s = &self.view.settings.dictation;
        let Some(id) = &s.microphone else {
            return "Same as the system".into();
        };
        let plugged = self
            .microphones
            .iter()
            .find(|m| m.id == *id)
            .map(|m| m.name.clone());
        plugged
            .or_else(|| s.microphone_name.clone())
            .unwrap_or_else(|| "Another microphone".into())
    }

    pub fn open_microphones(&mut self, spot: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.load_microphones(cx);
        let chosen = self.view.settings.dictation.microphone.clone();
        let mut items = vec![
            Item::new("Same as the system", |this, _, _| {
                this.change(|s| {
                    s.dictation.microphone = None;
                    s.dictation.microphone_name = None;
                });
            })
            .chosen(chosen.is_none()),
        ];
        for m in &self.microphones {
            let (id, name) = (m.id.clone(), m.name.clone());
            items.push(
                Item::new(m.name.clone(), move |this, _, _| {
                    let (id, name) = (id.clone(), name.clone());
                    this.change(move |s| {
                        s.dictation.microphone = Some(id);
                        s.dictation.microphone_name = Some(name);
                    });
                })
                .chosen(chosen.as_ref() == Some(&m.id)),
            );
        }
        if chosen.is_some_and(|id| !self.microphones.iter().any(|m| m.id == id)) {
            items.push(
                Item::new(self.microphone_name(), |_, _, _| {})
                    .note("not plugged in")
                    .off(true),
            );
        }
        let place = self.spots.below(spot);
        self.open_menu(place, 340., None, items, window, cx);
    }

    fn open_languages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let s = &self.view.settings;
        let chosen = s.language.clone();
        let mut items = vec![
            Item::new("Detect", |this, _, _| this.change(|s| s.language = None))
                .chosen(chosen.is_none()),
        ];
        let mine = |l: &&Language| s.languages.iter().any(|c| languages::identity(c) == l.code);
        let all = languages::all();
        for language in all
            .iter()
            .filter(mine)
            .chain(all.iter().filter(|l| !mine(l)))
        {
            let code = language.code;
            items.push(
                Item::new(language.name, move |this, _, _| {
                    this.change(move |s| s.language = Some(code.to_owned()));
                })
                .note(if language.native == language.name {
                    ""
                } else {
                    language.native
                })
                .chosen(chosen.as_deref() == Some(code)),
            );
        }
        let place = self.spots.below("language");
        self.open_menu(place, 300., None, items, window, cx);
        self.make_searchable("Find a language", window, cx);
    }

    fn open_themes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = self.view.settings.theme;
        let items = ThemeChoice::ALL.map(|theme| {
            Item::new(theme_name(theme), move |this, _, _| {
                this.change(move |s| s.theme = theme);
            })
            .chosen(theme == chosen)
        });
        let place = self.spots.below("theme");
        self.open_menu(place, 260., None, items.into(), window, cx);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn switch_row(
        &self,
        id: &'static str,
        title: &'static str,
        below: impl Into<SharedString>,
        on: bool,
        t: &Theme,
        cx: &mut Context<Self>,
        flip: impl Fn(&mut Self, bool, &mut Window, &mut Context<Self>) + 'static,
    ) -> Div {
        parts::row(t)
            .child(parts::two_lines(title, below, t))
            .child(
                parts::toggle(id, on, title, t)
                    .on_click(cx.listener(move |this, _, window, cx| flip(this, !on, window, cx))),
            )
    }

    pub fn render_settings(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let v = self.view.clone();
        let s = &v.settings;
        let key = self.key();
        let hover = t.selected;
        let shortcut = parts::with_ring(parts::row(t).id("shortcut"), t)
            .pl(px(18.))
            .pr(px(18.))
            .py(px(7.))
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .child(parts::two_lines(
                "Shortcut",
                format!("{} to talk", self.key_words()),
                t,
            ))
            .child(icon(Icon::Forward, 22.).text_color(t.ink_3))
            .on_click(cx.listener(|this, _, _, cx| this.go(Page::Shortcuts, cx)));
        let microphone = parts::row(t)
            .pr(px(14.))
            .child(parts::two_lines(
                "Microphone",
                "The dots jump when it hears you",
                t,
            ))
            .child(self.meter.clone())
            .child(
                parts::dropdown("microphone", self.microphone_name(), true, t)
                    .relative()
                    .w(px(260.))
                    .child(self.spots.mark("microphone"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_microphones("microphone", window, cx)
                    })),
            );
        let language = s
            .language
            .as_deref()
            .map_or_else(|| "Detect".into(), languages::name);
        let language = parts::row(t)
            .pr(px(14.))
            .child(parts::two_lines(
                "Language",
                "Pick one if Yappr guesses wrong",
                t,
            ))
            .child(
                parts::dropdown("language", language, true, t)
                    .relative()
                    .w(px(260.))
                    .child(self.spots.mark("language"))
                    .on_click(cx.listener(|this, _, window, cx| this.open_languages(window, cx))),
            );
        let theme = parts::row(t)
            .pr(px(14.))
            .child(parts::two_lines("Theme", "The colours of this window", t))
            .child(
                parts::dropdown("theme", theme_name(s.theme), true, t)
                    .relative()
                    .w(px(260.))
                    .child(self.spots.mark("theme"))
                    .on_click(cx.listener(|this, _, window, cx| this.open_themes(window, cx))),
            );
        let mut text_rows = self.insert_rows(t, cx);
        text_rows.extend(self.gnome_rows(t, cx));
        text_rows.extend(self.clean_up_rows(t, cx));
        text_rows.extend(self.spoken_rows(t, cx));
        text_rows.push(self.output_row(t, cx));
        text_rows.push(self.plugins_row(t, cx));
        text_rows.push(
            self.switch_row(
                "keep-history",
                "Keep history",
                "Only on this computer",
                s.dictation.keep_history,
                t,
                cx,
                |this, on, window, cx| {
                    if on {
                        this.change(|s| s.dictation.keep_history = true);
                    } else {
                        this.ask_to_stop_history(window, cx);
                    }
                },
            )
            .into_any_element(),
        );
        let (overlay, about_overlay) = if v.gnome.is_some() {
            ("Show messages", "When something goes wrong")
        } else {
            (
                "Show the overlay",
                "The bubble at the bottom of the screen while you speak",
            )
        };
        let group = |rows: Vec<AnyElement>| {
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .pb(px(14.))
                .children(rows)
        };
        let body = div()
            .flex()
            .flex_col()
            .child(parts::section("Speaking", None, t))
            .child(group(vec![
                shortcut.into_any_element(),
                microphone.into_any_element(),
                language.into_any_element(),
                self.switch_row(
                    "pause-media",
                    "Pause music and videos",
                    "While you speak",
                    s.dictation.pause_media,
                    t,
                    cx,
                    |this, on, _, _| this.change(move |s| s.dictation.pause_media = on),
                )
                .into_any_element(),
            ]))
            .child(parts::section("Text", None, t))
            .child(group(text_rows))
            .child(parts::section("App", None, t))
            .child(group(
                [
                    Some(theme),
                    Some(self.switch_row(
                        "overlay",
                        overlay,
                        about_overlay,
                        s.dictation.overlay,
                        t,
                        cx,
                        |this, on, _, _| this.change(move |s| s.dictation.overlay = on),
                    )),
                    // Without the bubble there is no place for it.
                    (v.gnome.is_none() && s.dictation.overlay).then(|| {
                        self.switch_row(
                            "live-text",
                            "Live text",
                            live_text::about(&v),
                            s.dictation.live_text,
                            t,
                            cx,
                            |this, on, _, _| this.change(move |s| s.dictation.live_text = on),
                        )
                    }),
                    Some(self.switch_row(
                        "autostart",
                        "Start when I log in",
                        format!("So {key} always works"),
                        v.autostart,
                        t,
                        cx,
                        |this, on, _, _| this.core.act(Do::Autostart(on)),
                    )),
                ]
                .into_iter()
                .flatten()
                .map(IntoElement::into_any_element)
                .collect(),
            ));
        let handy = self.handy_rows(t, cx);
        let body = body.when(!handy.is_empty(), |body| {
            body.child(parts::section("Handy", None, t))
                .child(group(handy))
        });
        let bar = self
            .title("Settings", t, cx)
            .child(
                button("about", Look::Plain, Fit::Small, t)
                    .child(parts::label("About"))
                    .on_click(cx.listener(|this, _, _, cx| this.go(Page::About, cx))),
            )
            .child(
                button("quit", Look::Plain, Fit::Small, t)
                    .child(icon(Icon::Power, 20.))
                    .child(parts::label("Quit Yappr"))
                    .on_click(cx.listener(|this, _, window, cx| this.ask_to_quit(window, cx))),
            );
        self.scrolling(bar, body)
    }

    fn ask_to_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.key();
        let choices = vec![
            Choice {
                label: "Cancel",
                look: Look::Plain,
                act: act(|_, _, _| {}),
            },
            Choice {
                label: "Quit",
                look: Look::Main,
                act: act(|this, _, _| this.core.act(Do::Quit)),
            },
        ];
        self.ask(
            "Quit Yappr?",
            format!("{key} won’t work until you open Yappr again. To keep it running, just close the window."),
            440.,
            choices,
            window,
            cx,
        );
    }

    fn ask_to_stop_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let core = self.core.clone();
        cx.spawn_in(window, async move |this, cx| {
            let counting = cx.background_executor().spawn(async move { core.history(|h| h.count()) });
            let count = counting.await.unwrap_or(0);
            let _ = this.update_in(cx, |this, window, cx| {
                let stop = |this: &mut Self| this.change(|s| s.dictation.keep_history = false);
                if count == 0 {
                    stop(this);
                    return;
                }
                let choices = vec![
                    Choice { label: "Cancel", look: Look::Plain, act: act(|_, _, _| {}) },
                    Choice {
                        label: "Delete them",
                        look: Look::Danger,
                        act: act(move |this, _, cx| {
                            stop(this);
                            this.forget_history(false, cx);
                        }),
                    },
                    Choice { label: "Keep them", look: Look::Main, act: act(move |this, _, _| stop(this)) },
                ];
                let body = match count {
                    1 => "New dictations won’t be saved. Do you want to keep the one you already have?".into(),
                    n => format!("New dictations won’t be saved. Do you want to keep the {n} you already have?"),
                };
                this.ask("Turn off history?", body, 480., choices, window, cx);
            });
        })
        .detach();
    }

    pub fn shortcuts(&self) -> Shortcuts {
        Shortcuts::new(&self.view.settings.dictation, &self.omarchy)
    }

    pub fn render_shortcuts(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let v = self.view.clone();
        if let Some(gnome) = &v.gnome {
            return self.render_gnome_shortcuts(gnome, t, cx);
        }
        let lines = self.shortcuts();
        let works = |on: bool| {
            on.then(|| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(parts::dot(t.live))
                    .child(text("It works", 13.).text_color(t.ink))
            })
        };
        let k = v.keys;
        let part = |title: &'static str, note: &'static str, on: bool| {
            parts::section(title, Some(note.into()), t)
                .mt(px(14.))
                .child(div().flex_1())
                .children(works(on))
        };
        let key = parts::row(t)
            .pr(px(14.))
            .child(parts::two_lines(
                "Key",
                "Changes the lines below. Pick one no other app uses",
                t,
            ))
            .child(
                parts::dropdown("key", self.key(), true, t)
                    .relative()
                    .w(px(280.))
                    .child(self.spots.mark("key"))
                    .on_click(cx.listener(|this, _, window, cx| this.open_keys("key", window, cx))),
            );
        let cancel = parts::row(t)
            .pr(px(14.))
            .child(parts::two_lines(
                "Key to cancel",
                "For when you said something wrong",
                t,
            ))
            .child(
                parts::dropdown("cancel-key", self.cancel_key(), true, t)
                    .relative()
                    .w(px(280.))
                    .child(self.spots.mark("cancel-key"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_cancel_keys("cancel-key", window, cx);
                    })),
            );
        let body = div()
            .flex()
            .flex_col()
            .child(key)
            .child(cancel.mt(px(6.)))
            .child(part("Hold to talk", "You speak while you hold the key", k.start > 0 && k.stop > 0))
            .child(self.code_line("hold", &lines.hold, false, t, cx))
            .child(part("Press to start, press to stop", "Instead of holding. Good for long texts", k.toggle > 0))
            .child(self.code_line("once", &lines.once, false, t, cx))
            .child(part("Cancel", "Throws the recording away", k.cancel > 0))
            .child(self.code_line("cancel", &lines.cancel, false, t, cx))
            .child(
                div()
                    .mt(px(26.))
                    .p(px(24.))
                    .rounded(px(32.))
                    .bg(t.raised)
                    .child(heading("Where the lines go", 17.).font_weight(FontWeight::MEDIUM))
                    .child(
                        text(
                            "At the end of ~/.config/hypr/bindings.lua. Save it and the key works right away. Yappr never changes that file itself.",
                            15.,
                        )
                        .mt(px(6.))
                        .max_w(px(640.))
                        .text_color(t.ink_2),
                    ),
            );
        self.scrolling(self.title("Shortcuts", t, cx), body)
    }

    pub fn render_about(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let hover = t.selected;
        let link = |id: &'static str, title: &'static str, below: &'static str| {
            parts::with_ring(parts::row(t).id(id), t)
                .pl(px(18.))
                .pr(px(18.))
                .py(px(7.))
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .child(parts::two_lines(title, below, t))
                .child(icon(Icon::Forward, 22.).text_color(t.ink_3))
        };
        let version = short_version(yappr_core::version());
        let body = div()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(22.))
                    .p(px(30.))
                    .mb(px(12.))
                    .rounded(px(40.))
                    .bg(t.field)
                    .child(face(Face::Logo, 84.))
                    .child(
                        div()
                            .child(heading(format!("Yappr {version}"), 28.))
                            .child(
                                text("Your voice only goes to computers you paired. No account, no tracking.", 15.)
                                    .mt(px(4.))
                                    .text_color(t.ink_2),
                            ),
                    ),
            )
            .child(parts::section("Help", None, t))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .pb(px(14.))
                    .child(
                        parts::row(t)
                            .pr(px(14.))
                            .child(parts::two_lines(
                                "Problem report",
                                "For when something breaks. Never includes what you said",
                                t,
                            ))
                            .child(
                                button("report", Look::Soft, Fit::Small, t)
                                    .child(icon(Icon::Copy, 18.))
                                    .child(parts::label("Copy"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let view = this.view.clone();
                                        cx.spawn(async move |this, cx| {
                                            let writing = cx.background_executor().spawn(async move { report::write(&view) });
                                            let words = writing.await;
                                            let _ = this.update(cx, |this, cx| this.copy(words, cx));
                                        })
                                        .detach();
                                    })),
                            ),
                    )
                    .child(link("setup-again", "Run the setup again", "Keeps your models and history").on_click(
                        cx.listener(|this, _, window, cx| {
                            let view = this.view.clone();
                            this.setup = Some(Setup::new(&view, window, cx));
                            this.listen(cx);
                            cx.notify();
                        }),
                    )),
            )
            .child(parts::section("Thanks to", None, t))
            .child(
                link("licences", "transcribe.cpp, GPUI, Handy and many more", "All licences in one list")
                    .on_click(cx.listener(|this, _, _, cx| this.go(Page::Licences, cx))),
            );
        self.scrolling(self.title("About", t, cx), body)
    }

    pub fn render_licences(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let bar = self.title("Licences", t, cx);
        let lines = LICENCES.lines().count();
        let (ink, soft) = (t.ink, t.ink_2);
        // Only what is visible is drawn; there are thousands of lines.
        let body = uniform_list("licences", lines, move |range, _, _| {
            let shown = LICENCES.lines().skip(range.start).take(range.len());
            shown
                .map(|line| {
                    let title = line.starts_with('#');
                    div()
                        .h(px(21.))
                        .px(px(20.))
                        .font_family(CODE)
                        .text_size(px(13.))
                        .line_height(px(21.))
                        .text_color(if title { ink } else { soft })
                        .child(SharedString::from(
                            line.trim_start_matches(['#', ' ']).to_owned(),
                        ))
                })
                .collect()
        })
        .flex_1()
        .min_h_0();
        div()
            .size_full()
            .flex()
            .flex_col()
            .pb(px(14.))
            .child(bar)
            .child(body)
            .into_any_element()
    }
}
