//! Which computers transcribe, and which one is next if the first one can't.

use super::{
    computers::round,
    main_window::Main,
    menu::Item,
    parts::{self, Fit, Icon, Look, button},
    theme::Theme,
};
use gpui_kit::{prelude::*, *};
use yappr_core::{
    net::client::Link,
    order::{Able, Who},
    view::{Remote, View},
};

/// For the names of buttons, which stay the same when a row moves. So the
/// keyboard stays on the button.
fn key(what: &str, who: &Who) -> SharedString {
    format!("{what}-{}", String::from(who.clone())).into()
}

/// "desktop" or "This laptop", at the beginning of a sentence. A computer's
/// name stays as it is.
pub fn titled(v: &View, who: &Who) -> String {
    match who {
        Who::Here => format!("This {}", v.noun()),
        Who::Computer(_) => v.name(who),
    }
}

/// Everyone who could be in the list but isn't.
fn left_out(v: &View) -> Vec<Who> {
    let order = v.order();
    let remotes = v.remotes.iter().map(|r| Who::Computer(r.id.clone()));
    let all = remotes.chain([Who::Here]);
    all.filter(|w| !order.contains(w)).collect()
}

/// Changes places with the one before or after.
fn moved(mut order: Vec<Who>, who: &Who, up: bool) -> Vec<Who> {
    if let Some(at) = order.iter().position(|w| w == who) {
        let other = if up { at.checked_sub(1) } else { Some(at + 1) };
        if let Some(other) = other.filter(|n| *n < order.len()) {
            order.swap(at, other);
        }
    }
    order
}

/// At the end, but this computer stays the last resort if it was.
fn added(mut order: Vec<Who>, who: Who) -> Vec<Who> {
    let before_this = who != Who::Here && order.last() == Some(&Who::Here);
    order.insert(order.len() - usize::from(before_this), who);
    order
}

impl Main {
    /// Someone sorted the list as it is on the screen.
    fn change_order(&self, f: impl FnOnce(Vec<Who>) -> Vec<Who>) {
        let order = f(self.view.order());
        self.change(move |s| s.computers.order = order);
    }

    pub fn put_first(&self, who: Who) {
        self.change(move |s| s.computers.put_first(who));
    }

    pub fn transcribe_on(&self, t: &Theme, cx: &mut Context<Self>) -> Div {
        let v = &self.view;
        let order = v.order();
        let used: Vec<_> = order
            .iter()
            .enumerate()
            .map(|(at, who)| self.used_row(who, at, &order, t, cx))
            .collect();
        let others: Vec<_> = left_out(v)
            .iter()
            .map(|who| self.unused_row(who, t, cx))
            .collect();
        let note = (order.len() > 1).then(|| "If the first one can’t, the next one does it".into());
        let list = || div().flex().flex_col().gap(px(6.));
        div()
            .flex()
            .flex_col()
            .child(parts::section("Transcribe on", note, t).mt(px(12.)))
            .child(list().children(used))
            .when(!others.is_empty(), |s| {
                s.child(parts::section("Not used", None, t).mt(px(8.)))
                    .child(list().children(others))
            })
    }

    fn used_row(
        &self,
        who: &Who,
        at: usize,
        order: &[Who],
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let v = &self.view;
        let now = v.transcriber() == *who && v.able(who) > Able::Off;
        let tag = match (now, at) {
            (true, 0) => Some(parts::tag("in use", t.live, t.live_soft)),
            (true, _) => Some(parts::tag("in use for now", t.live, t.live_soft)),
            (false, _) => v.computer(who).and_then(|r| trouble(r, t)),
        };
        let below = match (explained(v, who), at) {
            (Some(words), _) => words,
            (None, 0) if *who == Who::Here => "Works by itself".into(),
            (None, 0) => "Connected".into(),
            (None, 1) => format!("Takes over when {} can’t", v.name(&order[0])),
            (None, _) => "Takes over when none of those above can".into(),
        };
        let arrow = |which, up: bool, possible: bool| {
            let direction = if up { "up" } else { "down" };
            let name = format!("Move {} {direction}", v.name(who));
            let who = who.clone();
            parts::faded(
                parts::icon_button(key(direction, &who), which, name, t),
                !possible,
            )
            .on_click(cx.listener(move |this, _, _, _| {
                this.change_order(|order| moved(order, &who, up));
            }))
        };
        let arrows = (order.len() > 1).then(|| {
            div()
                .flex()
                .flex_none()
                .child(arrow(Icon::Up, true, at > 0))
                .child(arrow(Icon::Down, false, at + 1 < order.len()))
        });
        // Someone has to do it.
        let more = (order.len() > 1 || *who != Who::Here).then(|| {
            let (who, spot) = (who.clone(), key("more", who));
            let name = format!("More about {}", v.name(&who));
            div().relative().child(self.spots.mark(spot.clone())).child(
                parts::icon_button(spot.clone(), Icon::More, name, t).on_click(
                    cx.listener(move |this, _, window, cx| this.open_more(&who, &spot, window, cx)),
                ),
            )
        });
        self.who_row(who, tag, below, t)
            .pr(px(14.))
            .children(arrows)
            .children(more)
    }

    fn unused_row(&self, who: &Who, t: &Theme, cx: &mut Context<Self>) -> Div {
        let v = &self.view;
        let remote = v.computer(who);
        let tag = remote.and_then(|r| trouble(r, t));
        let below = explained(v, who).unwrap_or_else(|| match who {
            Who::Here => "Keeps your recordings when nobody else can".into(),
            Who::Computer(_) => "Connected".into(),
        });
        let forget = remote.map(|r| {
            let (id, name) = (r.id.clone(), r.about.name.clone());
            button(key("forget", who), Look::Plain, Fit::Small, t)
                .child(parts::label("Forget"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.ask_to_forget(&id, &name, window, cx);
                }))
        });
        let use_it = {
            let who = who.clone();
            button(key("use", &who), Look::Soft, Fit::Small, t)
                .child(parts::label("Use"))
                .on_click(cx.listener(move |this, _, _, _| {
                    let who = who.clone();
                    this.change_order(|order| added(order, who));
                }))
        };
        self.who_row(who, tag, below, t)
            .child(use_it)
            .children(forget)
    }

    fn who_row(&self, who: &Who, tag: Option<Div>, below: String, t: &Theme) -> Div {
        let v = &self.view;
        let kind = v.computer(who).map_or(v.about.kind, |r| r.about.kind);
        let title = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(titled(v, who))
            .children(tag);
        parts::row(t)
            .pl(px(12.))
            .child(round(
                Icon::for_kind(kind),
                38.,
                t.accent_soft,
                t.accent_ink,
            ))
            .child(parts::two_lines(title, below, t))
    }

    fn open_more(&mut self, who: &Who, spot: &str, window: &mut Window, cx: &mut Context<Self>) {
        let v = self.view.clone();
        let mut items = Vec::new();
        if v.order().len() > 1 {
            let who = who.clone();
            let leave_out = move |this: &mut Self, _: &mut Window, _: &mut Context<Self>| {
                this.change_order(|mut order| {
                    order.retain(|w| *w != who);
                    order
                });
            };
            items.push(Item::new("Don’t use it", leave_out).icon(Icon::Close));
        }
        if let Some(remote) = v.computer(who) {
            let (id, name) = (remote.id.clone(), remote.about.name.clone());
            let forget = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                this.ask_to_forget(&id, &name, window, cx);
            };
            items.push(Item::new("Forget", forget).icon(Icon::Delete).danger());
        }
        let place = self.spots.below(spot);
        self.open_menu(place, 220., None, items, window, cx);
    }
}

/// Why it can't transcribe right now, in a few words.
fn trouble(remote: &Remote, t: &Theme) -> Option<Div> {
    match remote.link {
        Link::Connected | Link::Connecting => None,
        Link::Off => Some(parts::tag("off", t.ring, t.ring_soft)),
        Link::Refused(_) | Link::WrongCertificate => {
            Some(parts::tag("not connected", t.danger, t.danger_soft))
        }
    }
}

/// The same in a sentence that helps, or `None` if everything is fine.
fn explained(v: &View, who: &Who) -> Option<String> {
    let words = match v.computer(who).map(|r| r.link) {
        Some(Link::Connecting) => "Connecting",
        Some(Link::Off) => "Turn it on, or check the network. Yappr reconnects by itself",
        Some(Link::Refused(refusal)) => refusal.explain(),
        Some(Link::WrongCertificate) => {
            "It isn’t the computer you paired, or it was set up anew. If that was you, forget it and pair it again"
        }
        Some(Link::Connected) | None if v.able(who) == Able::No => "Needs a model first",
        Some(Link::Connected) | None => return None,
    };
    Some(words.to_owned())
}

#[cfg(test)]
mod tests {
    use super::{Who, added, moved};

    fn list(ids: &[&str]) -> Vec<Who> {
        ids.iter().map(|id| Who::from((*id).to_owned())).collect()
    }

    #[test]
    fn one_step_up_or_down() {
        let row = || list(&["a", "b", "here"]);
        let b = Who::Computer("b".into());
        assert_eq!(moved(row(), &b, true), list(&["b", "a", "here"]));
        assert_eq!(moved(row(), &b, false), list(&["a", "here", "b"]));
        assert_eq!(moved(row(), &Who::Here, false), row());
        assert_eq!(moved(row(), &Who::Computer("a".into()), true), row());
        assert_eq!(moved(row(), &Who::Computer("gone".into()), true), row());
    }

    #[test]
    fn this_computer_stays_the_last_resort() {
        let c = || Who::Computer("c".into());
        assert_eq!(added(list(&["a", "here"]), c()), list(&["a", "c", "here"]));
        assert_eq!(added(list(&["here", "a"]), c()), list(&["here", "a", "c"]));
        assert_eq!(added(list(&["here"]), c()), list(&["c", "here"]));
        assert_eq!(added(list(&["a"]), Who::Here), list(&["a", "here"]));
    }
}
