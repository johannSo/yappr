//! The small widget below the sidebar. It is only there when there is
//! something to say about a new version.

use super::{
    main_window::Main,
    menu::{Item, Place},
    parts::{self, Fit, Icon, Look, button},
    theme::{DISPLAY, Theme},
};
use gpui_kit::{prelude::*, *};
use yappr_core::{
    app::Do,
    net::protocol::UpdateProblem,
    view::{Stage, Step},
};

/// "1.1.0" is "1.1" to people.
pub fn short_version(version: &str) -> &str {
    version
        .strip_suffix(".0")
        .filter(|v: &&str| v.contains('.'))
        .unwrap_or(version)
}

fn describe(step: Step) -> String {
    match step {
        Step::Next => "Next".into(),
        Step::Working(percent) => format!("{percent}%"),
        Step::Restarting => "Restarting".into(),
        Step::Updated => "Updated".into(),
        Step::Off => "When it’s back".into(),
        Step::Failed(problem) => match problem {
            UpdateProblem::DiskFull => "Disk is full",
            UpdateProblem::Connection => "No internet",
            UpdateProblem::NotGenuine => "Damaged file",
            UpdateProblem::DidntStart => "Didn’t start",
            UpdateProblem::NotPossible => "Update it there",
            UpdateProblem::Failed => "Didn’t work",
        }
        .into(),
    }
}

impl Main {
    pub fn update_widget(
        &self,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let updates = &self.view.updates;
        let version = short_version(&updates.version);
        let small = |id: &'static str,
                     label: &'static str,
                     look: Look,
                     what: fn() -> Do,
                     cx: &mut Context<Self>| {
            button(id, look, Fit::Small, t)
                .child(parts::label(label))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.core.act(what());
                }))
        };
        let (words, ink, soft) = match &updates.stage {
            Stage::None => return None,
            Stage::Ready => (format!("Yappr {version}"), t.ink, t.raised),
            Stage::Running { name, .. } => (format!("Updating {name}"), t.ink, t.raised),
            Stage::Restarting { seconds } => (format!("Restart in {seconds} s"), t.ink, t.raised),
            Stage::Finished => {
                // One that is off gets it later.
                let done = updates.computers.iter();
                let done = done.filter(|c| c.step == Step::Updated).count();
                let who = match done {
                    2 if updates.computers.len() == 2 => "Both",
                    3.. if updates.computers.len() == done => "All",
                    _ => "Now",
                };
                (format!("{who} on Yappr {version}"), t.live, t.live_soft)
            }
            Stage::Failed => ("Update failed".into(), t.danger, t.raised),
        };
        let right = match &updates.stage {
            Stage::Ready => {
                Some(small("update", "Update", Look::Main, || Do::Update, cx).into_any_element())
            }
            Stage::Restarting { .. } => {
                Some(small("later", "Later", Look::Soft, || Do::UpdateLater, cx).into_any_element())
            }
            Stage::Failed => Some(
                small("retry-update", "Retry", Look::Soft, || Do::Update, cx).into_any_element(),
            ),
            Stage::Running { percent, .. } => Some(
                div()
                    .pr(px(10.))
                    .text_color(t.accent_ink)
                    .child(format!("{percent}%"))
                    .into_any_element(),
            ),
            _ => None,
        };
        let filled = match &updates.stage {
            Stage::Running { percent, .. } => Some(*percent),
            _ => None,
        };
        let explains = matches!(updates.stage, Stage::Running { .. } | Stage::Failed);
        let ring = t.accent_ink;
        Some(
            div()
                .id("update-widget")
                .role(Role::Status)
                .relative()
                .flex()
                .flex_none()
                .items_center()
                .justify_between()
                .h(px(46.))
                .mx(px(14.))
                .mt(px(4.))
                .pl(px(16.))
                .pr(px(4.))
                .rounded_full()
                .overflow_hidden()
                .bg(soft)
                .border_2()
                .border_color(transparent_black())
                .text_color(ink)
                .font_family(DISPLAY)
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(15.))
                .line_height(relative(1.))
                .children(filled.map(|percent| {
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .bottom_0()
                        .w(relative(percent.min(100) as f32 / 100.))
                        .rounded_l_full()
                        .bg(t.accent_soft)
                }))
                .child(self.spots.mark("update"))
                .child(div().min_w_0().truncate().child(words))
                .children(right)
                .when(explains, |s| {
                    s.tab_index(0)
                        .cursor_pointer()
                        .focus_visible(move |s| s.border_color(ring))
                        .on_click(cx.listener(|this, _, window, cx| {
                            let place = this.spots.above("update");
                            this.open_update_bubble(place, window, cx);
                        }))
                }),
        )
    }

    fn open_update_bubble(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        let title = format!("Yappr {}", short_version(&self.view.updates.version));
        let items = self.update_items();
        self.open_menu(place, 250., Some(title.into()), items, window, cx);
        if let Some(menu) = &mut self.menu {
            menu.only_shows = true;
        }
    }

    fn update_items(&self) -> Vec<Item> {
        let noun = self.view.noun();
        self.view
            .updates
            .computers
            .iter()
            .map(|c| {
                let name = if c.id.is_some() {
                    c.name.clone()
                } else {
                    format!("This {noun}")
                };
                let item = Item::new(name, |_, _, _| {})
                    .icon(Icon::for_kind(c.kind))
                    .note(describe(c.step));
                if matches!(c.step, Step::Failed(_)) {
                    item.danger()
                } else {
                    item
                }
            })
            .collect()
    }

    /// Keeps an open bubble up to date.
    pub fn refresh_update_bubble(&mut self) {
        if self.menu.as_ref().is_some_and(|m| m.only_shows) {
            let items = self.update_items();
            if let Some(menu) = &mut self.menu {
                menu.items = items;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::short_version;

    #[test]
    fn versions_are_short() {
        assert_eq!(short_version("1.0.0"), "1.0");
        assert_eq!(short_version("1.1.2"), "1.1.2");
        assert_eq!(short_version("2.0"), "2.0");
    }
}
