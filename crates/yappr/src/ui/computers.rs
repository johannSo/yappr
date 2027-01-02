//! Working together with other computers.

use super::{
    main_window::Main,
    menu::{Choice, act},
    order::titled,
    parts::{self, Face, Fit, Icon, Look, button, face, field, heading, icon, text},
    qr::qr,
    theme::{CODE, DISPLAY, Theme},
};
use component::input::Input;
use gpui_kit::{prelude::*, *};
use yappr_core::{
    app::Do,
    clock,
    net::{
        client::{Link, PairError},
        protocol::Kind,
    },
    order::Who,
    view::{Client, Remote},
};

pub fn round(symbol: Icon, size: f32, background: Hsla, ink: Hsla) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(size))
        .rounded_full()
        .bg(background)
        .text_color(ink)
        .child(icon(symbol, if size < 50. { 22. } else { size * 0.44 }))
}

/// A pair of computers with the dots between them.
pub fn big_circle(symbol: Icon, colour: Hsla, t: &Theme) -> Div {
    round(symbol, 104., colour, t.on_accent())
}

impl Main {
    pub fn pair(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let code = self.code.read(cx).value().trim().to_owned();
        if code.is_empty() {
            self.code.update(cx, |code, cx| code.focus(window, cx));
            return;
        }
        if self.pairing {
            return;
        }
        self.pairing = true;
        self.code_problem = None;
        let (tx, rx) = futures::channel::oneshot::channel();
        self.core.act(Do::Pair {
            code,
            answer: Box::new(move |result| {
                let _ = tx.send(result);
            }),
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = rx.await.unwrap_or(Err(PairError::Unreachable));
            let _ = this.update_in(cx, |this, window, cx| {
                this.pairing = false;
                match result {
                    Ok(()) => {
                        this.code
                            .update(cx, |code, cx| code.set_value("", window, cx));
                        this.paired_in_setup(cx);
                    }
                    Err(e) => {
                        log::info!("pairing didn't work: {e:?}");
                        this.code_problem = Some(e.explain());
                        this.code_failed_in_setup(e, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn render_computers(
        &mut self,
        t: &Theme,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let v = self.view.clone();
        let mut body = div().flex().flex_col();
        if let Some(remote) = v.partner() {
            body = body.child(self.picture(remote, t));
        }
        let sharing_first = v.remotes.is_empty() && v.settings.computers.share;
        if sharing_first {
            body = body.child(self.sharing(t, cx));
        }
        if !v.remotes.is_empty() {
            body = body.child(self.transcribe_on(t, cx));
        }
        if !sharing_first {
            body = body
                .child(
                    parts::section(
                        "Add a computer",
                        Some("On the other one, open Computers and copy its code".into()),
                        t,
                    )
                    .mt(px(16.)),
                )
                .child(self.code_field("Pair", t, cx))
                .children(
                    self.code_problem
                        .map(|p| text(p, 13.).px(px(20.)).pt(px(8.)).text_color(t.danger)),
                )
                .child(self.sharing(t, cx).mt(px(14.)));
        }
        self.scrolling(self.title("Computers", t, cx), body)
    }

    pub fn code_field(&self, label: &'static str, t: &Theme, cx: &mut Context<Self>) -> Div {
        let wrong = self.code_problem.is_some();
        div()
            .flex()
            .gap(px(8.))
            .child(
                field(t)
                    .flex_1()
                    .when(wrong, |s| s.border_color(t.danger))
                    .child(Input::new(&self.code).appearance(false)),
            )
            .child(
                parts::faded(button("pair", Look::Soft, Fit::Large, t), self.pairing)
                    .child(parts::label(if self.pairing {
                        "Connecting"
                    } else {
                        label
                    }))
                    .on_click(cx.listener(|this, _, window, cx| this.pair(window, cx))),
            )
    }

    /// The two computers and what goes back and forth.
    fn picture(&self, remote: &Remote, t: &Theme) -> Div {
        let v = &self.view;
        let up = matches!(remote.link, Link::Connected | Link::Connecting);
        let person = |circle: Div, name: String, below: &'static str, ink: Hsla| {
            div()
                .flex()
                .flex_col()
                .flex_none()
                .items_center()
                .w(px(190.))
                .child(circle)
                .child(heading(name, 22.).mt(px(10.)).text_color(ink))
                .child(text(below, 14.).text_color(t.ink_2))
        };
        let here = big_circle(Icon::for_kind(v.about.kind), t.cream(), t);
        let there = Icon::for_kind(remote.about.kind);
        let there = if up {
            big_circle(there, t.accent, t)
        } else {
            round(there, 104., t.raised, t.ink_3).relative().child(
                div()
                    .absolute()
                    .right(px(-8.))
                    .bottom(px(-4.))
                    .p(px(3.))
                    .rounded(px(12.))
                    .bg(t.field)
                    .child(face(Face::Upset, 38.)),
            )
        };
        let does_both = v.stepping_in() == Some(Who::Here);
        let (here_does, there_does, ink) = match remote.link {
            Link::Connected if v.stepping_in().is_some() => {
                ("You speak here", "Transcribes for now", t.ink)
            }
            Link::Connected => ("You speak here", "Transcribes here", t.ink),
            Link::Connecting => ("You speak here", "Connecting", t.ink),
            Link::Off if does_both => ("Does both for now", "Off", t.ink_3),
            Link::Off => ("Keeps your recordings", "Off", t.ink_3),
            _ if does_both => ("Does both for now", "Pair it again", t.ink_3),
            _ => ("Keeps your recordings", "Pair it again", t.ink_3),
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .h(px(212.))
            .gap(px(8.))
            .rounded(px(40.))
            .bg(t.field)
            .overflow_hidden()
            .child(person(here, v.about.name.clone(), here_does, t.ink))
            .child(div().pb(px(52.)).child(self.link.clone()))
            .child(person(there, remote.about.name.clone(), there_does, ink))
    }

    pub fn ask_to_forget(
        &mut self,
        id: &str,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let v = &self.view;
        let used = v.chosen().is_some_and(|r| r.id == id);
        // Without anyone else it falls to this one.
        let next = v.order().into_iter().nth(1).unwrap_or(Who::Here);
        let first = if !used {
            String::new()
        } else if next == Who::Here && !v.works_alone() {
            let noun = v.noun();
            format!("This {noun} will do the transcribing, but it needs a model first. ")
        } else {
            format!("{} will do the transcribing. ", titled(v, &next))
        };
        let id = id.to_owned();
        let choices = vec![
            Choice {
                label: "Cancel",
                look: Look::Plain,
                act: act(|_, _, _| {}),
            },
            Choice {
                label: "Forget",
                look: Look::Danger,
                act: act(move |this, _, _| {
                    this.core.act(Do::Forget {
                        computer: id.clone(),
                    })
                }),
            },
        ];
        self.ask(
            format!("Forget {name}?"),
            format!("{first}To use {name} again, you need a new code from it."),
            440.,
            choices,
            window,
            cx,
        );
    }

    fn sharing(&self, t: &Theme, cx: &mut Context<Self>) -> Div {
        let v = &self.view;
        let on = v.settings.computers.share;
        let title = if v.is_laptop() {
            "Let my other computers use this laptop"
        } else {
            "Let my other computers use this one"
        };
        let below = match &v.sharing_problem {
            Some(_) => parts::CANT_SHARE,
            None if on => "They send their voice here and get the text back. Nothing is kept",
            None => "They send their voice here and get the text back",
        };
        let clients: Vec<_> = v
            .clients
            .iter()
            .flat_map(|c| {
                let typing = (c.about.kind == Kind::Phone).then(|| self.typing_row(c, t, cx));
                [
                    Some(self.client_row(c, t, cx).into_any_element()),
                    typing.map(IntoElement::into_any_element),
                ]
            })
            .flatten()
            .collect();
        div()
            .flex()
            .flex_col()
            .child(parts::section("Sharing", None, t))
            .child(
                parts::row(t)
                    .child(parts::two_lines(title, below, t))
                    .child(parts::toggle("share", on, title, t).on_click(cx.listener(
                        move |this, _, _, _| {
                            this.change(move |s| s.computers.share = !on);
                        },
                    ))),
            )
            .when(on, |s| {
                s.children(self.share_card(t, cx))
                    .when(!clients.is_empty(), |s| {
                        s.child(parts::section("Paired", None, t).mt(px(14.)))
                            .child(div().flex().flex_col().gap(px(6.)).children(clients))
                    })
            })
    }

    /// The code to paste on the other computer, with the time it has left.
    fn share_card(&self, t: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        // The switch says it already.
        if self.view.sharing_problem.is_some() {
            return None;
        }
        let card = || {
            div()
                .flex()
                .items_center()
                .gap(px(24.))
                .mt(px(8.))
                .p(px(28.))
                .rounded(px(32.))
                .bg(t.raised)
        };
        let Some((code, left)) = self.core.code() else {
            return Some(card().child(text(parts::NO_NETWORK, 15.).text_color(t.ink_2)));
        };
        let words = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(heading("Pair a phone or a computer", 26.).text_color(t.ink))
                    .child(self.time_left(left, t)),
            )
            .child(
                text(
                    "Scan this with Yappr on your phone, or paste it into Yappr on the other computer. It works once.",
                    15.,
                )
                .mt(px(4.))
                .text_color(t.ink_2),
            )
            .child(self.code_line("code", &code, true, t, cx).mt(px(18.)));
        Some(card().child(words).children(qr(&code, t)))
    }

    pub fn time_left(&self, left: std::time::Duration, t: &Theme) -> Div {
        div()
            .flex()
            .items_center()
            .h(px(34.))
            .px(px(15.))
            .rounded_full()
            .bg(t.ring_soft)
            .text_color(t.ring)
            .font_family(DISPLAY)
            .font_weight(FontWeight::MEDIUM)
            .text_size(px(16.))
            .line_height(relative(1.))
            .child(clock::countdown(left))
    }

    /// Something to copy into another place.
    pub fn code_line(
        &self,
        id: &'static str,
        words: &str,
        in_card: bool,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let copied = words.to_owned();
        let lines = words.lines().count();
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.))
            .min_h(px(54.))
            .pl(px(22.))
            .pr(px(8.))
            .py(px(6.))
            .when(lines == 1, |s| s.rounded_full())
            .when(lines > 1, |s| s.rounded(px(24.)).pr(px(16.)).py(px(16.)))
            .bg(if in_card { t.field_in_row() } else { t.field })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_family(CODE)
                    .font_weight(FontWeight::NORMAL)
                    .text_size(px(13.))
                    .line_height(px(21.))
                    .text_color(t.ink)
                    .children(
                        words
                            .lines()
                            .map(|l| div().truncate().child(l.to_owned()))
                            .collect::<Vec<_>>(),
                    ),
            )
            .child(
                button(
                    SharedString::from(format!("copy-{id}")),
                    Look::Main,
                    Fit::Small,
                    t,
                )
                .child(icon(Icon::Copy, 18.))
                .child(parts::label("Copy"))
                .on_click(cx.listener(move |this, _, _, cx| this.copy(copied.clone(), cx))),
            )
    }

    /// Whether what is said into a phone may appear at this computer's cursor.
    fn typing_row(
        &self,
        client: &Client,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (id, on) = (client.id.clone(), client.may_type);
        let title = format!("Let {} type here", client.about.name);
        let switch = SharedString::from(format!("type-{id}"));
        parts::row(t)
            .child(parts::two_lines(
                title.clone(),
                "What you say on it can appear where the cursor is on this computer",
                t,
            ))
            .child(parts::toggle(switch, on, title, t).on_click(cx.listener(
                move |this, _, _, _| {
                    this.core.act(Do::LetType {
                        client: id.clone(),
                        may: !on,
                    });
                },
            )))
    }

    fn client_row(
        &self,
        client: &Client,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (id, name) = (client.id.clone(), client.about.name.clone());
        let title = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(name.clone())
            .when(client.connected, |s| {
                s.child(parts::tag("connected", t.live, t.live_soft))
            });
        parts::row(t)
            .pl(px(12.))
            .child(round(
                Icon::for_kind(client.about.kind),
                38.,
                t.accent_soft,
                t.accent_ink,
            ))
            .child(parts::two_lines(
                title,
                format!("Last used {}", clock::ago(client.last_used)),
                t,
            ))
            .child(
                button(
                    SharedString::from(format!("remove-{id}")),
                    Look::Plain,
                    Fit::Small,
                    t,
                )
                .child(parts::label("Remove"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    let id = id.clone();
                    let choices = vec![
                        Choice {
                            label: "Cancel",
                            look: Look::Plain,
                            act: act(|_, _, _| {}),
                        },
                        Choice {
                            label: "Remove",
                            look: Look::Danger,
                            act: act(move |this, _, _| {
                                this.core.act(Do::Revoke { client: id.clone() })
                            }),
                        },
                    ];
                    this.ask(
                        format!("Remove {name}?"),
                        "It can’t use this computer any more until you pair it again.",
                        440.,
                        choices,
                        window,
                        cx,
                    );
                })),
            )
    }
}
