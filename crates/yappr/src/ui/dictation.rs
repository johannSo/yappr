//! The first page: how to talk, the dots, and what was said today.

use super::{
    history::{describe_problem, nothing},
    main_window::{Main, Page},
    menu::Place,
    order::titled,
    parts::{self, Face, Icon, face, heading, icon_button, text},
    theme::Theme,
};
use gpui_kit::{prelude::*, *};
use yappr_core::{clock, history::Entry, net::client::Link, settings::Press, view::Phase};

impl Main {
    pub fn render_dictation(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let key = self.key();
        let hold = self.view.press() == Press::Hold;
        let (title, below) = match self.view.phase {
            Phase::Recording if hold => (
                "Listening".into(),
                format!("Let go of {key} when you’re done"),
            ),
            Phase::Recording => (
                "Listening".into(),
                format!("Press {key} again when you’re done"),
            ),
            Phase::Transcribing | Phase::Inserting => {
                ("Writing".into(), "Your text is on its way".into())
            }
            Phase::Idle => (
                format!("{} and speak", self.key_words()),
                "The text appears where your cursor is".to_owned(),
            ),
        };
        let today: Vec<Entry> = self
            .history
            .latest
            .iter()
            .filter(|e| clock::day(e.created) == "Today")
            .take(20)
            .cloned()
            .collect();
        let rows: Vec<_> = today.iter().map(|e| self.today_row(e, t, cx)).collect();
        let first_day = self.history.loaded && self.history.latest.is_empty();
        let body = div()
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
                    .child(self.big.clone()),
            )
            .children(self.stepping_in_card(t))
            .when(first_day, |s| {
                s.child(
                    nothing(
                        "Works in every app",
                        24.,
                        "Try it in a chat, an email or a terminal. What you say shows up here too."
                            .into(),
                        t,
                    )
                    .pt(px(96.)),
                )
            })
            .when(!rows.is_empty(), |s| {
                s.child(parts::section("Today", None, t).mt(px(24.)).pb(px(14.)))
                    .child(div().flex().flex_col().gap(px(6.)).children(rows))
            });
        let bar = div()
            .flex_none()
            .flex()
            // The button goes below in a narrow window.
            .flex_wrap()
            .items_center()
            .gap_x(px(20.))
            .gap_y(px(16.))
            .pt(px(24.))
            .pb(px(19.))
            .pl(px(20.))
            .pr(px(6.))
            .child(
                div()
                    .flex_1()
                    .min_w(px(300.))
                    .child(heading(title, 36.).text_color(t.ink))
                    .child(text(below, 15.).text_color(t.ink_2).mt(px(6.))),
            )
            .child(self.file_button(t, cx));
        self.scrolling(bar, body)
    }

    fn stepping_in_card(&self, t: &Theme) -> Option<Div> {
        let v = &self.view;
        if v.old_app {
            return Some(card(
                Face::Upset,
                "The old Yappr is still running",
                "Quit it from its tray icon, or both will react to the same key.".into(),
                t,
            ));
        }
        let other = v.name(&v.stepping_in()?);
        let first = v.order().into_iter().next()?;
        let name = titled(v, &first);
        let (why, when) = match v.computer(&first).map(|r| r.link) {
            Some(Link::Connected) | None => ("has no model", "has one"),
            _ => ("is off", "answers"),
        };
        Some(card(
            Face::Upset,
            &format!("{name} {why}, so {other} takes over"),
            format!("Yappr goes back to {} as soon as it {when}", v.name(&first)),
            t,
        ))
    }

    fn today_row(
        &self,
        entry: &Entry,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = entry.id;
        let words = match &entry.text {
            Some(words) => text(words.replace('\n', " "), 15.).text_color(t.ink),
            None => text(
                format!(
                    "Not transcribed, {}. The recording is safe.",
                    describe_problem(entry)
                ),
                15.,
            )
            .text_color(t.danger),
        };
        let spot = SharedString::from(format!("more-{id}"));
        let row = parts::with_ring(div().id(("today", id as u64)), t)
            .flex()
            .flex_none()
            .items_center()
            .h(px(46.))
            .pl(px(18.))
            .pr(px(6.))
            .rounded_full()
            .bg(t.raised)
            .cursor_pointer()
            .child(
                text(clock::time(entry.created), 14.)
                    .flex_none()
                    .w(px(62.))
                    .text_color(t.ink_3),
            )
            .child(words.flex_1().min_w_0().truncate())
            .child(
                icon_button(("more", id as u64), Icon::More, "More", t)
                    .relative()
                    .child(self.spots.mark(spot.clone()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        let place = this.spots.below(&spot);
                        this.open_entry_menu(id, place, window, cx);
                    })),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.history.selected = Some(id);
                this.go(Page::History, cx);
            }));
        self.with_entry_keys(row, id, cx)
    }

    /// The menu of the right mouse button, and the keys it mentions.
    pub fn with_entry_keys(
        &self,
        row: Stateful<Div>,
        id: i64,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        row.on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                this.open_entry_menu(id, Place::Pointer(event.position), window, cx);
            }),
        )
        .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
            let key = &event.keystroke;
            match key.key.as_str() {
                "c" if key.modifiers.control => this.copy_entry(id, cx),
                "space" if !key.modifiers.modified() => this.play(id, cx),
                "delete" => this.delete_entry(id, window, cx),
                _ => return,
            }
            cx.stop_propagation();
        }))
    }
}

/// Something to know right now.
fn card(which: Face, title: &str, below: String, t: &Theme) -> Div {
    parts::row(t)
        .gap(px(14.))
        .mt(px(6.))
        .pl(px(12.))
        .child(face(which, 38.))
        .child(parts::two_lines(title.to_owned(), below, t))
}
