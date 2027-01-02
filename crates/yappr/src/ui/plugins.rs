//! The page about the user's own programs that change every text.

use super::{
    main_window::{Main, Page},
    parts::{self, Fit, Icon, Look, button, icon, text},
    theme::Theme,
};
use gpui_kit::{prelude::*, *};
use yappr_core::{
    app::Do,
    plugins::{Problem, Shown},
};

#[derive(Debug, Clone, PartialEq, Eq)]
struct Row {
    name: String,
    on: bool,
    state: State,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum State {
    Fine,
    /// It's on, but the file isn't there anymore.
    Gone,
    NotExecutable,
    /// It was given up the last time.
    Failed(Problem),
}

/// Those that are on in the order they run, then the others by name.
fn rows(shown: &Shown, on: &[String]) -> Vec<Row> {
    let found = shown.found.as_deref().unwrap_or_default();
    let on_first = on.iter().map(|name| {
        let file = found.iter().find(|f| f.name == *name);
        let trouble = shown.troubles.iter().find(|t| t.name == *name);
        let state = match (file, trouble.map(|t| t.problem)) {
            (None, _) if shown.found.is_some() => State::Gone,
            (Some(file), _) if !file.executable => State::NotExecutable,
            // It's back, or was made executable since.
            (_, None | Some(Problem::Missing | Problem::NotExecutable)) => State::Fine,
            (_, Some(problem)) => State::Failed(problem),
        };
        Row {
            name: name.clone(),
            on: true,
            state,
        }
    });
    let off = found.iter().filter(|f| !on.contains(&f.name));
    let off = off.map(|f| Row {
        name: f.name.clone(),
        on: false,
        state: if f.executable {
            State::Fine
        } else {
            State::NotExecutable
        },
    });
    on_first.chain(off).collect()
}

/// The line below a plugin's name. `before` is the one that runs before it.
fn describe(row: &Row, before: Option<&str>, alone: bool) -> String {
    match row.state {
        State::Gone => "The file isn’t in the folder anymore".into(),
        State::NotExecutable => "This file isn’t executable yet".into(),
        State::Failed(Problem::CantStart) => {
            "It couldn’t start. A script needs a first line like #!/bin/sh".into()
        }
        State::Failed(problem) => {
            format!(
                "It {} the last time, so your text went on without it",
                problem.explain()
            )
        }
        State::Fine if !row.on => "Off".into(),
        State::Fine => match before {
            Some(before) => format!("Gets your text after {before}"),
            None if alone => "Gets every text you dictate".into(),
            None => "Gets your text first".into(),
        },
    }
}

impl Main {
    /// Files come and go while the page is open.
    pub fn watch_plugins(&self) {
        if self.setup.is_none() && self.page == Page::Plugins {
            self.core.act(Do::LookAtPlugins);
        }
    }

    /// The row in Settings that leads to the page.
    pub fn plugins_row(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let v = &self.view;
        let below = match (v.plugins.troubles.first(), v.settings.plugins.on.len()) {
            (Some(trouble), _) => trouble.tell(v.plugins.troubles.len() - 1),
            (None, 0) => "Programs of your own that change your texts".into(),
            (None, on) => format!("{on} on"),
        };
        let hover = t.selected;
        parts::with_ring(parts::row(t).id("plugins"), t)
            .pl(px(18.))
            .pr(px(18.))
            .py(px(7.))
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .child(parts::two_lines("Plugins", below, t))
            .child(icon(Icon::Forward, 22.).text_color(t.ink_3))
            .on_click(cx.listener(|this, _, _, cx| this.go(Page::Plugins, cx)))
            .into_any_element()
    }

    pub fn render_plugins(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let v = self.view.clone();
        let rows = rows(&v.plugins, &v.settings.plugins.on);
        let on = rows.iter().filter(|r| r.on).count();
        let list: Vec<_> = rows
            .iter()
            .enumerate()
            .map(|(n, row)| {
                let before = (row.on && n > 0).then(|| rows[n - 1].name.as_str());
                self.plugin_row(n, row, before, on == 1, t, cx)
            })
            .collect();
        let words = |words: &'static str| text(words, 14.).px(px(20.)).text_color(t.ink_2);
        let nothing = (list.is_empty() && v.plugins.found.is_some()).then(|| {
            parts::row(t).child(parts::two_lines(
                "No plugins yet",
                "Put a program or a script into the plugins folder, and it shows up here",
                t,
            ))
        });
        let body = div()
            .flex()
            .flex_col()
            .child(words(
                "A plugin is a small program that gets every text you dictate and gives back a changed one.",
            ))
            .child(
                words(
                    "It isn’t checked by anyone. It can read all you say and do whatever you can do on this computer, so only switch on what you trust.",
                )
                .pt(px(6.))
                .pb(px(18.)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .children(list)
                    .children(nothing),
            );
        let folder = v.plugins.folder.clone();
        let bar = self.title("Plugins", t, cx).child(
            button("plugins-folder", Look::Plain, Fit::Small, t)
                .child(parts::label("Open the folder"))
                .on_click(cx.listener(move |_, _, _, cx| cx.open_with_system(&folder))),
        );
        self.scrolling(bar, body)
    }

    fn plugin_row(
        &self,
        n: usize,
        row: &Row,
        before: Option<&str>,
        alone: bool,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = row.name.clone();
        let tag = match row.state {
            State::Failed(_) => Some("Failed"),
            State::Gone => Some("Gone"),
            State::NotExecutable if row.on => Some("Failed"),
            State::Fine | State::NotExecutable => None,
        };
        let title = div()
            .flex()
            .min_w_0()
            .items_center()
            .gap(px(8.))
            .child(div().min_w_0().truncate().child(name.clone()))
            .children(tag.map(|words| parts::tag(words, t.danger, t.danger_soft)));
        let earlier = before.is_some().then(|| {
            let name = name.clone();
            button(("plugin-earlier", n), Look::Plain, Fit::Small, t)
                .aria_label(format!("Run {name} earlier"))
                .child(parts::label("Move up"))
                .on_click(cx.listener(move |this, _, _, _| {
                    let name = name.clone();
                    this.change(move |s| s.plugins.move_up(&name));
                }))
        });
        let on = row.on;
        let useless = !on && row.state == State::NotExecutable;
        let switch = parts::toggle(("plugin", n), on, name.clone(), t);
        let switch = parts::faded(switch, useless).when(!useless, |s| {
            s.on_click(cx.listener(move |this, _, _, _| {
                let name = name.clone();
                this.change(move |s| s.plugins.switch(&name, !on));
            }))
        });
        parts::row(t)
            .child(parts::two_lines(title, describe(row, before, alone), t))
            .children(earlier)
            .child(switch)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    // Not everything: gpui has a `test` of its own.
    use super::{Problem, Shown, State, describe, rows};
    use yappr_core::plugins::{Found, Trouble};

    fn shown(files: &[(&str, bool)], troubles: &[(&str, Problem)]) -> Shown {
        let found = files.iter().map(|(name, executable)| Found {
            name: (*name).into(),
            executable: *executable,
        });
        let troubles = troubles.iter().map(|(name, problem)| Trouble {
            name: (*name).into(),
            problem: *problem,
        });
        Shown {
            found: Some(found.collect()),
            troubles: troubles.collect(),
            ..Shown::default()
        }
    }

    fn on(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| (*n).into()).collect()
    }

    #[test]
    fn those_that_are_on_come_first_in_their_order() {
        let shown = shown(&[("a", true), ("b", true), ("c", true), ("d", false)], &[]);
        let rows = rows(&shown, &on(&["c", "a"]));
        let names: Vec<_> = rows.iter().map(|r| (r.name.as_str(), r.on)).collect();
        assert_eq!(
            names,
            [("c", true), ("a", true), ("b", false), ("d", false)]
        );
        assert_eq!(rows[3].state, State::NotExecutable);
        assert_eq!(describe(&rows[0], None, false), "Gets your text first");
        assert_eq!(
            describe(&rows[1], Some("c"), false),
            "Gets your text after c"
        );
        assert_eq!(describe(&rows[2], None, false), "Off");
    }

    #[test]
    fn a_plugin_shows_what_is_wrong_with_it() {
        let files = [("a", true), ("b", true), ("c", false)];
        let troubles = [("a", Problem::Slow), ("b", Problem::Missing)];
        let shown = shown(&files, &troubles);
        let states: Vec<_> = rows(&shown, &on(&["a", "b", "c", "gone"]))
            .into_iter()
            .map(|r| r.state)
            .collect();
        assert_eq!(
            states,
            [
                State::Failed(Problem::Slow),
                State::Fine,
                State::NotExecutable,
                State::Gone
            ]
        );
    }

    #[test]
    fn nothing_is_called_gone_before_anyone_has_looked() {
        let rows = rows(&Shown::default(), &on(&["a"]));
        assert_eq!(rows[0].state, State::Fine);
    }
}
