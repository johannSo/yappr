//! The part of Settings about how text looks and how it gets into apps.

use super::{
    main_window::Main,
    menu::Item,
    parts::{self, field},
    theme::Theme,
};
use component::input::{Input, InputEvent, InputState};
use gpui_kit::{prelude::*, *};
use yappr_core::{
    insert::{
        installed_tools,
        script::{self, Problem},
        tools::{self, Job},
    },
    settings::{Insert, Numbers, TypingTool},
    view::View,
};

const WAYS: [Insert; 7] = [
    Insert::Type,
    Insert::Paste,
    Insert::CtrlV,
    Insert::CtrlShiftV,
    Insert::ShiftInsert,
    Insert::Script,
    Insert::None,
];

fn way_name(way: Insert) -> &'static str {
    match way {
        Insert::Type => "Typing",
        Insert::Paste => "Pasting",
        Insert::CtrlV => "Pasting with Ctrl+V",
        Insert::CtrlShiftV => "Pasting with Ctrl+Shift+V",
        Insert::ShiftInsert => "Pasting with Shift+Insert",
        Insert::Script => "My own script",
        Insert::None => "Clipboard only",
    }
}

const NUMBERS: [Numbers; 3] = [Numbers::AsHeard, Numbers::Digits, Numbers::Words];

fn numbers_name(numbers: Numbers) -> &'static str {
    match numbers {
        Numbers::AsHeard => "As the model writes them",
        Numbers::Digits => "As digits, like 3",
        Numbers::Words => "As words, like three",
    }
}

fn tool_name(tool: TypingTool) -> &'static str {
    match tool {
        TypingTool::Auto => "Automatic",
        tool => tools::name(tool),
    }
}

/// What the tool has to do, if this way needs one at all.
fn job(way: Insert) -> Option<Job> {
    match way {
        Insert::Type => Some(Job::Type),
        Insert::Paste | Insert::CtrlV | Insert::CtrlShiftV | Insert::ShiftInsert => {
            Some(Job::Press)
        }
        Insert::Script | Insert::None => None,
    }
}

/// The tools to choose from, and what to say about them.
fn offered(
    installed: &[TypingTool],
    chosen: TypingTool,
    job: Job,
) -> Vec<(TypingTool, &'static str)> {
    let useful = |t: &TypingTool| installed.contains(t) && tools::can(*t, job);
    let tools = tools::ALL.into_iter();
    let tools = tools.filter(|t| useful(t) || *t == chosen).map(|t| {
        let note = if !installed.contains(&t) {
            "not installed"
        } else if !tools::can(t, job) {
            "can’t paste"
        } else {
            ""
        };
        (t, note)
    });
    std::iter::once((TypingTool::Auto, ""))
        .chain(tools)
        .collect()
}

pub struct Inserting {
    /// `None` until someone has looked.
    installed: Option<Vec<TypingTool>>,
    script: Entity<InputState>,
    problem: Option<Problem>,
    looking: Option<Task<()>>,
}

impl Inserting {
    pub fn new(view: &View, window: &mut Window, cx: &mut Context<Main>) -> Self {
        let written = view.settings.dictation.script.clone().unwrap_or_default();
        let script = cx.new(|cx| {
            let mut input = InputState::new(window, cx).placeholder("~/bin/my-script");
            input.set_value(written, window, cx);
            input
        });
        cx.subscribe(&script, |this: &mut Main, script, event, cx| {
            if matches!(event, InputEvent::Change) {
                let written = script.read(cx).value().trim().to_owned();
                this.change(move |s| {
                    s.dictation.script = (!written.is_empty()).then_some(written);
                });
                this.look_for_tools(cx);
            }
        })
        .detach();
        // Someone may come back from installing a tool or repairing a script.
        cx.observe_window_activation(window, |this, _, cx| this.look_for_tools(cx))
            .detach();
        Self {
            installed: None,
            script,
            problem: None,
            looking: None,
        }
    }
}

impl Main {
    /// Finds out what is installed and whether the script can run.
    pub fn look_for_tools(&mut self, cx: &mut Context<Self>) {
        let written = self.inserting.script.read(cx).value().trim().to_owned();
        self.inserting.looking = Some(cx.spawn(async move |this, cx| {
            let looking = cx.background_executor().spawn(async move {
                let problem = (!written.is_empty()).then(|| script::check(&written));
                (installed_tools(), problem.flatten())
            });
            let (installed, problem) = looking.await;
            let _ = this.update(cx, |this, cx| {
                this.inserting.installed = Some(installed);
                this.inserting.problem = problem;
                cx.notify();
            });
        }));
    }

    fn open_ways(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = self.view.settings.dictation.insert;
        let items = WAYS.map(|way| {
            Item::new(way_name(way), move |this, _, _| {
                this.change(move |s| s.dictation.insert = way);
            })
            .chosen(way == chosen)
        });
        let place = self.spots.below("insert");
        self.open_menu(place, 300., None, items.into(), window, cx);
    }

    fn open_tools(&mut self, job: Job, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = self.view.settings.dictation.typing_tool;
        let installed = self.inserting.installed.as_deref().unwrap_or_default();
        let items = offered(installed, chosen, job)
            .into_iter()
            .map(|(tool, note)| {
                Item::new(tool_name(tool), move |this, _, _| {
                    this.change(move |s| s.dictation.typing_tool = tool);
                })
                .note(note)
                .chosen(tool == chosen)
            });
        let items = items.collect();
        let place = self.spots.below("typing-tool");
        self.open_menu(place, 260., None, items, window, cx);
    }

    fn open_numbers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = self.view.settings.dictation.numbers;
        let items = NUMBERS.map(|numbers| {
            Item::new(numbers_name(numbers), move |this, _, _| {
                this.change(move |s| s.dictation.numbers = numbers);
            })
            .chosen(numbers == chosen)
        });
        let place = self.spots.below("numbers");
        self.open_menu(place, 280., None, items.into(), window, cx);
    }

    /// What Yappr changes in the words of a model.
    pub fn spoken_rows(&self, t: &Theme, cx: &mut Context<Self>) -> [AnyElement; 2] {
        let s = &self.view.settings.dictation;
        let symbols = self.switch_row(
            "spoken-symbols",
            "Spoken symbols",
            "Say “new line”, “at sign” or “underscore”, in English or German",
            s.spoken_symbols,
            t,
            cx,
            |this, on, _, _| this.change(move |s| s.dictation.spoken_symbols = on),
        );
        let numbers = parts::row(t)
            .pr(px(14.))
            .child(parts::two_lines("Numbers", "In English and German", t))
            .child(
                parts::dropdown("numbers", numbers_name(s.numbers), true, t)
                    .relative()
                    .w(px(260.))
                    .child(self.spots.mark("numbers"))
                    .on_click(cx.listener(|this, _, window, cx| this.open_numbers(window, cx))),
            );
        [symbols.into_any_element(), numbers.into_any_element()]
    }

    /// How text gets into apps, and below it only what matters for that.
    pub fn insert_rows(&self, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let s = &self.view.settings.dictation;
        let below = match s.insert {
            Insert::Script => "Yappr hands the text to it and waits until it’s done",
            Insert::None => "You paste the text yourself, wherever you want it",
            _ => "If text goes missing in an app, try another one",
        };
        let way = parts::row(t)
            .pr(px(14.))
            .child(parts::two_lines("Put text into apps by", below, t))
            .child(
                parts::dropdown("insert", way_name(s.insert), true, t)
                    .relative()
                    .w(px(260.))
                    .child(self.spots.mark("insert"))
                    .on_click(cx.listener(|this, _, window, cx| this.open_ways(window, cx))),
            );
        let mut rows = vec![way.into_any_element()];
        if let Some(job) = job(s.insert) {
            rows.push(self.tool_row(s.typing_tool, job, t, cx));
        }
        if s.insert == Insert::Script {
            rows.push(self.script_row(t, cx));
        }
        rows
    }

    fn tool_row(
        &self,
        chosen: TypingTool,
        job: Job,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let installed = self.inserting.installed.as_ref();
        let gone = chosen != TypingTool::Auto && installed.is_some_and(|i| !i.contains(&chosen));
        let below = if gone {
            "This one isn’t installed, so Yappr uses another"
        } else {
            "The small program that presses the keys for Yappr"
        };
        parts::row(t)
            .pr(px(14.))
            .child(parts::two_lines("Tool", below, t))
            .child(
                parts::dropdown("typing-tool", tool_name(chosen), true, t)
                    .relative()
                    .w(px(260.))
                    .child(self.spots.mark("typing-tool"))
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.open_tools(job, window, cx)),
                    ),
            )
            .into_any_element()
    }

    fn script_row(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Inserting {
            script, problem, ..
        } = &self.inserting;
        let below = match problem {
            Some(Problem::Missing) => "There is no such file",
            Some(Problem::NotExecutable) => "This file isn’t executable yet",
            None if script.read(cx).value().trim().is_empty() => "Where is it?",
            None => "It reads the text from its standard input",
        };
        parts::row(t)
            .pr(px(14.))
            .child(parts::two_lines("Script", below, t))
            .child(
                field(t)
                    .flex_none()
                    .w(px(340.))
                    .bg(t.field_in_row())
                    .when(problem.is_some(), |s| s.border_color(t.danger))
                    .child(Input::new(script).appearance(false)),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    // Not everything: gpui has a `test` of its own.
    use super::{Job, TypingTool, WAYS, job, offered};
    use TypingTool::*;

    #[test]
    fn only_installed_tools_are_offered() {
        let names = |installed: &[TypingTool], chosen, job| {
            let offered = offered(installed, chosen, job);
            offered.into_iter().map(|(t, _)| t).collect::<Vec<_>>()
        };
        assert_eq!(names(&[], Auto, Job::Type), [Auto]);
        assert_eq!(names(&[Wtype], Auto, Job::Type), [Auto, Wtype]);
        assert_eq!(
            names(&[Kwtype, Ydotool], Auto, Job::Press),
            [Auto, Ydotool],
            "kwtype can't paste"
        );
    }

    #[test]
    fn the_chosen_tool_is_always_offered() {
        assert_eq!(
            offered(&[Wtype], Dotool, Job::Type),
            [(Auto, ""), (Wtype, ""), (Dotool, "not installed")]
        );
        assert_eq!(
            offered(&[Kwtype], Kwtype, Job::Press),
            [(Auto, ""), (Kwtype, "can’t paste")]
        );
    }

    #[test]
    fn a_tool_only_matters_for_keys() {
        let with_tool: Vec<_> = WAYS.into_iter().filter(|w| job(*w).is_some()).collect();
        assert_eq!(with_tool, WAYS[..5]);
    }
}
