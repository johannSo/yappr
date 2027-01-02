//! The first-run questions, one per screen.

mod handy;

use super::{
    computers::big_circle,
    dot_view::Display,
    dots::Scene,
    grades::grades,
    main_window::Main,
    menu::Item,
    models::{Where, name_line},
    parts::{self, Face, Fit, Icon, Look, bold, button, face, field, heading, icon, text},
    qr::qr,
    theme::{DISPLAY, Theme},
};
use component::input::Input;
use gpui_kit::{prelude::*, *};
use std::time::{Duration, Instant};
use yappr_core::{
    app::Do,
    catalog::{catalog, size},
    insert::can_type,
    languages,
    net::{client::PairError, protocol::Manage},
    order::Who,
    recommend::{Alternative, Better, Recommendation, Runs, recommend},
    settings::Press,
    setup::{Facts, Progress, Step},
    subprocess::is_installed,
    view::{Keys, View},
};

/// Silence for this long means that something may be wrong.
const QUIET: Duration = Duration::from_secs(5);

pub struct Setup {
    progress: Progress,
    /// What he says in the languages just picked.
    greeting: Vec<&'static str>,
    /// The picked model, if it isn't the first one.
    picked: Option<String>,
    dots: Entity<Display>,
    entered: Instant,
    /// The microphone was silent, but the user went on.
    unheard: bool,
    /// The commands that had arrived when the key was asked for.
    keys: Keys,
    missing: Vec<&'static str>,
    code_error: Option<PairError>,
}

fn missing_tools(gnome: bool) -> Vec<&'static str> {
    [("wtype", "wtype"), ("wl-copy", "wl-clipboard")]
        .into_iter()
        // GNOME has no use for it.
        .filter(|(program, _)| !(gnome && *program == "wtype"))
        .filter(|(program, _)| !is_installed(program))
        // On some desktops others do its work.
        .filter(|(program, _)| *program != "wtype" || !can_type())
        .map(|(_, package)| package)
        .collect()
}

/// GNOME is often found on something else than Arch.
fn installer(gnome: bool) -> &'static str {
    let others = [
        ("apt", "apt install"),
        ("dnf", "dnf install"),
        ("zypper", "zypper install"),
    ];
    others
        .into_iter()
        .find(|(program, _)| gnome && !is_installed("pacman") && is_installed(program))
        .map_or("pacman -S", |(_, command)| command)
}

fn greeting(spoken: &[String]) -> Vec<&'static str> {
    let first = spoken.iter().take(2);
    first
        .filter_map(|c| languages::find(c))
        .map(|l| l.hello)
        .collect()
}

/// The model that came from Handy, or from an earlier answer to these
/// questions. It needs no download.
fn already_here(view: &View) -> Option<String> {
    let model = view.settings.model.clone()?;
    (!view.settings.setup_done && view.works_alone()).then_some(model)
}

/// Speech bubbles stay short.
fn short(words: String, instead: impl Into<String>) -> String {
    if words.chars().count() <= 30 {
        words
    } else {
        instead.into()
    }
}

impl Setup {
    pub fn new(view: &View, _: &mut Window, cx: &mut Context<Main>) -> Self {
        let again = view.settings.setup_done;
        let mut progress = view.settings.setup.clone().unwrap_or_default();
        if again {
            // Everything answered before is still picked.
            let share = view.settings.computers.share;
            progress.several = Some(share || !view.remotes.is_empty());
            progress.this_one = Some(share);
            progress.path.clear();
        }
        let mut spoken = view.settings.languages.clone();
        if spoken.is_empty() {
            let found = languages::from_locale(|name| std::env::var(name).ok());
            spoken.clone_from(&found);
            cx.defer(move |cx| {
                let live = cx.global::<super::Running>().live.clone();
                live.read(cx).core.change(|s| s.languages = found);
            });
        }
        let levels = cx
            .global::<super::Running>()
            .live
            .read(cx)
            .core
            .levels
            .clone();
        Self {
            progress,
            greeting: greeting(&spoken),
            picked: already_here(view),
            dots: cx.new(|cx| Display::new(Scene::Voice, 7.6, levels, cx)),
            entered: Instant::now(),
            unheard: false,
            keys: view.keys,
            missing: missing_tools(view.gnome.is_some()),
            code_error: None,
        }
    }

    pub fn wants_microphone(&self) -> bool {
        self.progress.step() == Step::Microphone
    }
}

/// Where the model is that this setup is about.
fn matching_for_other(step: Step) -> bool {
    step == Step::MatchThere
}

fn describe(a: &Alternative) -> String {
    let file = a.model.file().size;
    let words = match a.better {
        Better::Smaller if file < 300_000_000 && a.more_mistakes => {
            "Tiny, but makes more mistakes".into()
        }
        Better::Smaller if file < 300_000_000 => "Tiny".into(),
        Better::Smaller if a.more_mistakes => "Much smaller, a few more mistakes".into(),
        Better::Smaller if a.slower => "Much smaller, but slower here".into(),
        Better::Smaller => "Much smaller".into(),
        Better::FewerMistakes if a.slower => "Fewer mistakes, but slower here".into(),
        Better::FewerMistakes => "Fewer mistakes, but a bigger download".into(),
        Better::Faster => match &a.weak_in {
            Some(language) => format!(
                "Faster here, but makes more mistakes in {}",
                languages::name(language)
            ),
            None if a.more_mistakes => "Faster here, but makes more mistakes".into(),
            None => "Faster here".to_owned(),
        },
    };
    format!("{words}. {}", size(file))
}

impl Main {
    fn facts(&self) -> Facts {
        let v = &self.view;
        let lacks = v.chosen().is_some_and(|r| {
            let model = r.status.model.as_ref().and_then(|m| catalog().get(m));
            !model.is_some_and(|m| m.knows_all(&v.settings.languages))
        });
        Facts {
            tools_missing: self.setup.as_ref().is_some_and(|s| !s.missing.is_empty()),
            handy: self.handy_has_something() && !v.settings.setup_done,
            paired: v.chosen().is_some(),
            lacks_language: lacks,
        }
    }

    fn step(&self) -> Step {
        self.setup
            .as_ref()
            .map_or(Step::Done, |s| s.progress.step())
    }

    /// Changes the answers and goes to the next question.
    fn go_on(&mut self, answer: impl FnOnce(&mut Progress), cx: &mut Context<Self>) {
        let facts = self.facts();
        if let Some(setup) = &mut self.setup {
            answer(&mut setup.progress);
            setup.progress.advance(facts);
        }
        self.entered(cx);
    }

    pub fn setup_back(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(setup) = &mut self.setup {
            setup.code_error = None;
            setup.progress.back();
        }
        self.code_problem = None;
        self.entered(cx);
    }

    /// A question has just appeared.
    fn entered(&mut self, cx: &mut Context<Self>) {
        let keys = self.view.keys;
        let here = already_here(&self.view);
        let Some(setup) = &mut self.setup else { return };
        setup.entered = Instant::now();
        setup.keys = keys;
        let step = setup.progress.step();
        match step {
            Step::Match if setup.picked.is_none() => setup.picked = here,
            // That one is about another computer.
            Step::MatchThere => setup.picked = None,
            _ => {}
        }
        let progress = setup.progress.clone();
        setup
            .dots
            .update(cx, |dots, cx| dots.show(Scene::Voice, cx));
        self.core.change(move |s| s.setup = Some(progress));
        // Words spoken from here on belong into this window.
        self.core
            .act(Do::TryOut(matches!(step, Step::Key | Step::Try)));
        if matches!(step, Step::Done | Step::Listening)
            && !self.view.autostart
            && !self.view.settings.setup_done
        {
            self.core.act(Do::Autostart(true));
        }
        self.listen(cx);
        cx.notify();
    }

    /// The key was changed, so presses of the old one don't count.
    pub fn wait_for_new_key(&mut self) {
        let keys = self.view.keys;
        if let Some(setup) = &mut self.setup {
            setup.keys = keys;
        }
    }

    /// Something happened outside while a question is open.
    pub fn setup_changed(&mut self, _: &View, _: &mut Window, cx: &mut Context<Self>) {
        let v = self.view.clone();
        let Some(setup) = &self.setup else { return };
        match setup.progress.step() {
            // While other keys are being chosen, the old one may be pressed.
            Step::Key if self.picker.is_none() => {
                let (now, then) = (v.keys, setup.keys);
                let pressed = match v.press() {
                    Press::Hold => now.start > then.start && now.stop > then.stop,
                    Press::Once => now.toggle > then.toggle,
                };
                if pressed {
                    self.go_on(|p| p.no_key = false, cx);
                }
            }
            Step::Share if v.clients.iter().any(|c| c.connected) => self.go_on(|_| {}, cx),
            Step::Code
                if v.chosen().is_some_and(|r| r.is_connected()) && setup.code_error.is_none() =>
            {
                self.go_on(|_| {}, cx);
            }
            _ => {}
        }
    }

    /// The code worked. The connection follows a moment later.
    pub fn paired_in_setup(&mut self, cx: &mut Context<Self>) {
        if self.step() == Step::Code {
            self.go_on(|_| {}, cx);
        }
    }

    pub fn code_failed_in_setup(&mut self, error: PairError, cx: &mut Context<Self>) {
        if let Some(setup) = &mut self.setup {
            setup.code_error = Some(error);
            cx.notify();
        }
    }

    pub fn leave_key_for_later(&mut self, cx: &mut Context<Self>) {
        self.go_on(|p| p.no_key = true, cx);
    }

    fn finish_setup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.core.act(Do::TryOut(false));
        self.core.change(|s| {
            s.setup_done = true;
            s.setup = None;
        });
        self.setup = None;
        window.resize(size_of(1280., 800.));
        self.go(super::main_window::Page::Dictation, cx);
    }

    fn advice(&self) -> Option<Recommendation> {
        let v = &self.view;
        let machine = if matching_for_other(self.step()) {
            &v.chosen()?.status.machine
        } else {
            v.machine.as_ref()?
        };
        recommend(catalog(), machine, &v.settings.languages)
    }

    /// Downloads a model if it isn't there and uses it.
    fn get_model(&self, place: &Where, id: &str) {
        let there = match place {
            None => self.view.installed.iter().any(|m| m == id),
            Some(_) => self
                .view
                .chosen()
                .is_some_and(|r| r.status.models.iter().any(|m| m == id)),
        };
        let model = id.to_owned();
        match (there, place) {
            (true, _) => self.manage(place, Manage::Use { model }),
            (false, None) => self.core.act(Do::Download { model, take: true }),
            (false, Some(_)) => self.manage(place, Manage::Download { model }),
        }
    }

    /// The download that has to finish before anything can be tried, in
    /// percent. `None`: everything is ready.
    fn waiting_for_model(&self) -> Option<u32> {
        let v = &self.view;
        if v.works_alone() {
            return None;
        }
        match v.chosen() {
            Some(remote) if remote.status.model.is_some() => None,
            Some(remote) => Some(remote.status.downloads.first().map_or(0, |d| d.percent())),
            None => Some(v.downloads.first().map_or(0, |d| d.percent())),
        }
    }

    // --- What it looks like ---

    /// The face and what he says.
    fn speaker(&self, which: Face, words: String, t: &Theme, cx: &App) -> AnyElement {
        let tail = canvas(|_, _, _| {}, {
            let colour = t.raised;
            move |b, (), window, _| {
                let mut path = PathBuilder::fill();
                path.move_to(b.origin + point(px(0.), b.size.height));
                path.curve_to(
                    b.origin + point(b.size.width, px(0.)),
                    b.origin + point(px(12.), b.size.height * 0.8),
                );
                path.line_to(b.bottom_right());
                path.close();
                if let Ok(path) = path.build() {
                    window.paint_path(path, colour);
                }
            }
        })
        .absolute()
        .left(px(-9.))
        .bottom(px(8.))
        .w(px(34.))
        .h(px(20.));
        let id = SharedString::from(words.clone());
        let bubble = div()
            .relative()
            .flex()
            .items_center()
            .h(px(52.))
            .px(px(20.))
            .rounded(px(24.))
            .bg(t.raised)
            .font_family(DISPLAY)
            .font_weight(FontWeight::MEDIUM)
            .text_size(px(18.))
            .line_height(relative(1.))
            .child(tail)
            .child(div().relative().child(words));
        let bubble = if cx.reduce_motion() {
            bubble.into_any_element()
        } else {
            bubble
                .with_animation(
                    id,
                    Animation::new(Duration::from_millis(280)).with_easing(ease_out_quint()),
                    |b, d| b.opacity(d).left(px((1. - d) * -10.)),
                )
                .into_any_element()
        };
        div()
            .flex()
            .items_center()
            .gap(px(18.))
            .child(face(which, 72.))
            .child(bubble)
            .into_any_element()
    }

    pub fn title_and_line(
        &self,
        title: impl Into<SharedString>,
        line: Option<String>,
        t: &Theme,
    ) -> Div {
        div()
            .flex()
            .flex_col()
            .items_center()
            .mt(px(26.))
            .child(
                heading(title, 36.)
                    .text_center()
                    .whitespace_nowrap()
                    .text_color(t.ink),
            )
            .children(line.map(|l| {
                text(l, 16.)
                    .mt(px(10.))
                    .max_w(px(520.))
                    .text_center()
                    .text_color(t.ink_2)
            }))
    }

    #[allow(clippy::too_many_arguments)]
    fn choice(
        &self,
        id: &'static str,
        symbol: Icon,
        blue: bool,
        title: String,
        below: String,
        picked: bool,
        t: &Theme,
        cx: &mut Context<Self>,
        answer: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        let hover = t.selected;
        parts::with_ring(div().id(id), t)
            .role(Role::Button)
            .when(picked, |s| s.border_color(t.ink))
            .flex()
            .flex_col()
            .items_center()
            .w(px(244.))
            .h(px(244.))
            .pt(px(28.))
            .px(px(16.))
            .rounded(px(40.))
            .bg(t.raised)
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .active(|s| s.w(px(240.)).h(px(240.)).m(px(2.)))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(96.))
                    .rounded_full()
                    .bg(if blue { t.accent } else { t.cream() })
                    .text_color(t.on_accent())
                    .child(icon(symbol, 42.)),
            )
            .child(heading(title, 19.).mt(px(22.)).text_color(t.ink))
            .child(
                text(below, 14.)
                    .mt(px(4.))
                    .text_center()
                    .text_color(t.ink_2),
            )
            .on_click(cx.listener(move |this, _, _, cx| answer(this, cx)))
    }

    pub fn next_button(
        &self,
        label: impl Into<SharedString>,
        look: Look,
        t: &Theme,
    ) -> Stateful<Div> {
        button("next", look, Fit::Large, t).child(parts::label(label))
    }

    pub fn render_setup(
        &mut self,
        t: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let step = self.step();
        let (body, right) = self.question(step, t, window, cx);
        let chapter = step.chapter();
        let back = chapter.is_some() && !(step == Step::Try && self.view.tried.is_some());
        let footer = div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(42.))
            .mb(px(28.))
            .px(px(30.))
            .child(div().flex().flex_1().child(if back {
                button("back", Look::Plain, Fit::Large, t)
                    .child(parts::label("Back"))
                    .on_click(cx.listener(|this, _, window, cx| this.setup_back(window, cx)))
                    .into_any_element()
            } else if chapter.is_some() {
                button("again", Look::Plain, Fit::Large, t)
                    .child(parts::label("Try again"))
                    .on_click(cx.listener(|this, _, _, _| this.core.act(Do::TryOut(true))))
                    .into_any_element()
            } else {
                div().into_any_element()
            }))
            .children(chapter.map(|chapter| {
                div().flex().gap(px(8.)).children((0..5).map(|n| {
                    let here = n == chapter;
                    div()
                        .w(px(if here { 28. } else { 8. }))
                        .h(px(8.))
                        .rounded_full()
                        .bg(if here { t.ink } else { t.line_strong })
                }))
            }))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .justify_end()
                    .gap(px(8.))
                    .children(right),
            );
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("question")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .min_h_full()
                            .py(px(24.))
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .child(body),
                    ),
            )
            .child(footer)
            .into_any_element()
    }

    fn question(
        &mut self,
        step: Step,
        t: &Theme,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> (AnyElement, Vec<AnyElement>) {
        let v = self.view.clone();
        let s = &v.settings;
        let noun = v.noun();
        let Some(setup) = &self.setup else {
            return (div().into_any_element(), Vec::new());
        };
        let progress = setup.progress.clone();
        let several = progress.several;
        let column = || div().flex().flex_col().items_center();
        let pair = || div().flex().gap(px(12.)).mt(px(32.));
        let other = v
            .chosen()
            .map_or_else(|| "the other computer".into(), |r| r.about.name.clone());
        match step {
            Step::Tools => {
                let packages = setup.missing.join(" ");
                let (title, line) = match setup.missing.as_slice() {
                    ["wl-clipboard"] => (
                        "One thing to install first",
                        "Yappr copies text with a small tool called wl-clipboard. Run this in a terminal.",
                    ),
                    [_, _] => (
                        "Two things to install first",
                        "Yappr types and copies with two small tools. Run this in a terminal.",
                    ),
                    _ => (
                        "One thing to install first",
                        "Yappr types into other apps with a small tool called wtype. Run this in a terminal.",
                    ),
                };
                let body = column()
                    .child(face(Face::Calm, 96.))
                    .child(self.title_and_line(title, Some(line.into()), t).w(px(360.)))
                    .child(
                        self.code_line(
                            "tools",
                            &format!("sudo {} {packages}", installer(v.gnome.is_some())),
                            false,
                            t,
                            cx,
                        )
                        .mt(px(32.))
                        .w(px(500.)),
                    );
                let check = self
                    .next_button("Check again", Look::Main, t)
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(setup) = &mut this.setup {
                            setup.missing = missing_tools(this.view.gnome.is_some());
                        }
                        if this.facts().tools_missing {
                            this.toast("Still missing", None, cx);
                        } else {
                            this.go_on(|_| {}, cx);
                        }
                    }));
                (body.into_any_element(), vec![check.into_any_element()])
            }
            Step::Welcome => {
                let body = column()
                    .child(face(Face::Logo, 112.))
                    .child(self.title_and_line(
                        "Speak. It’s typed.",
                        Some(
                            "A few quick questions, then Yappr fits you and your computer.".into(),
                        ),
                        t,
                    ))
                    .child(
                        div().mt(px(32.)).child(
                            self.big_button("Let’s go", t)
                                .on_click(cx.listener(|this, _, _, cx| this.go_on(|_| {}, cx))),
                        ),
                    );
                (body.into_any_element(), Vec::new())
            }
            Step::Handy => self.handy_question(t, cx),
            Step::Languages => {
                let words = &setup.greeting;
                let words = words
                    .iter()
                    .map(|w| format!("{w}!"))
                    .collect::<Vec<_>>()
                    .join(" ");
                let words = if words.is_empty() {
                    "Hello!".into()
                } else {
                    short(words, "Hello!")
                };
                let tiles: Vec<_> = languages::COMMON
                    .iter()
                    .filter_map(|c| languages::find(c))
                    .collect();
                let picked =
                    |code: &str| s.languages.iter().any(|c| languages::identity(c) == code);
                let more = s
                    .languages
                    .iter()
                    .filter(|c| !languages::COMMON.contains(&languages::identity(c).as_str()))
                    .count();
                let mut grid: Vec<AnyElement> = tiles
                    .into_iter()
                    .map(|l| {
                        self.language_tile(
                            l.code,
                            l.hello.into(),
                            l.name.into(),
                            picked(l.code),
                            t,
                            cx,
                        )
                    })
                    .collect();
                let all = if more == 0 {
                    "…".into()
                } else {
                    format!("+{more}")
                };
                grid.push(self.language_tile("", all, "All languages".into(), more > 0, t, cx));
                let body = column()
                    .child(self.speaker(Face::Logo, words, t, cx))
                    .child(self.title_and_line(
                        "Which languages do you speak?",
                        Some("Pick every language you want to dictate in.".into()),
                        t,
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .justify_center()
                            .gap(px(10.))
                            .mt(px(28.))
                            .w(px(640.))
                            .children(grid),
                    );
                let none = s.languages.is_empty();
                let next = parts::faded(self.next_button("Continue", Look::Main, t), none)
                    .when(!none, |b| {
                        b.on_click(cx.listener(|this, _, _, cx| this.go_on(|_| {}, cx)))
                    });
                (body.into_any_element(), vec![next.into_any_element()])
            }
            Step::Where => {
                let words = short(
                    format!("{}, got it.", languages::list(&s.languages)),
                    format!("{} languages, got it.", s.languages.len()),
                );
                let body = column()
                    .child(self.speaker(Face::Logo, words, t, cx))
                    .child(self.title_and_line("Where do you want to use Yappr?", None, t))
                    .child(
                        pair()
                            .child(self.choice(
                                "just-this",
                                Icon::for_kind(v.about.kind),
                                false,
                                "Just this computer".into(),
                                "Everything happens right here".into(),
                                several == Some(false),
                                t,
                                cx,
                                |this, cx| {
                                    this.change(|s| {
                                        s.computers.share = false;
                                        s.computers.put_first(Who::Here);
                                    });
                                    this.go_on(|p| p.several = Some(false), cx);
                                },
                            ))
                            .child(self.choice(
                                "several",
                                Icon::Devices,
                                true,
                                "Several computers".into(),
                                "One does the work\nfor all of them".into(),
                                several == Some(true),
                                t,
                                cx,
                                |this, cx| this.go_on(|p| p.several = Some(true), cx),
                            )),
                    );
                (body.into_any_element(), Vec::new())
            }
            Step::Which => {
                let body = column()
                    .child(self.speaker(Face::Logo, "Teamwork, nice!".into(), t, cx))
                    .child(self.title_and_line(
                        "Which one does the work?",
                        Some("It turns the voice of all the others into text. Pick the strongest.".into()),
                        t,
                    ))
                    .child(
                        pair()
                            .child(self.choice(
                                "this-one",
                                Icon::for_kind(v.about.kind),
                                false,
                                "This one".into(),
                                "The others send\ntheir voice here".into(),
                                progress.this_one == Some(true),
                                t,
                                cx,
                                |this, cx| {
                                    this.change(|s| {
                                        s.computers.share = true;
                                        s.computers.put_first(Who::Here);
                                    });
                                    this.go_on(|p| p.this_one = Some(true), cx);
                                },
                            ))
                            .child(self.choice(
                                "another-one",
                                if v.is_laptop() { Icon::Computer } else { Icon::Devices },
                                true,
                                "Another one".into(),
                                "This one sends\nyour voice there".into(),
                                progress.this_one == Some(false),
                                t,
                                cx,
                                |this, cx| {
                                    let v = &this.view;
                                    let another = v.chosen().or(v.remotes.first());
                                    let another = another.map(|r| Who::Computer(r.id.clone()));
                                    this.change(move |s| {
                                        s.computers.share = false;
                                        if let Some(another) = another {
                                            s.computers.put_first(another);
                                        }
                                    });
                                    this.go_on(|p| p.this_one = Some(false), cx);
                                },
                            )),
                    );
                (body.into_any_element(), Vec::new())
            }
            Step::Match | Step::MatchThere => self.match_question(step, t, cx),
            Step::Code => self.code_question(t, cx),
            Step::Connected => {
                let remote = v.chosen();
                let kind = remote.map_or(v.about.kind, |r| r.about.kind);
                let model = remote
                    .and_then(|r| r.status.model.as_ref())
                    .and_then(|m| catalog().get(m));
                let line = match model {
                    Some(m) if m.knows_all(&s.languages) => {
                        format!("Its model knows {}.", known(&s.languages))
                    }
                    Some(_) => {
                        "Its model doesn’t know all your languages. Let’s fix that next.".into()
                    }
                    None if remote.is_some_and(|r| r.is_connected()) => {
                        "It needs a model. That’s next.".into()
                    }
                    None => "Just a moment.".to_owned(),
                };
                let fast = remote.is_some_and(|r| {
                    let wait = model.and_then(|m| r.status.machine.wait(catalog(), m));
                    wait.is_some_and(|(seconds, _)| seconds < 5.)
                        && model.is_some_and(|m| m.knows_all(&s.languages))
                });
                let line = if fast {
                    format!("It’s fast, and its model knows {}.", known(&s.languages))
                } else {
                    line
                };
                let body = column()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(22.))
                            .child(big_circle(Icon::for_kind(v.about.kind), t.cream(), t))
                            .child(self.link.clone())
                            .child(big_circle(Icon::for_kind(kind), t.accent, t)),
                    )
                    .child(self.title_and_line(format!("Connected to {other}"), Some(line), t));
                let ready = remote.is_some_and(|r| r.is_connected());
                let next = parts::faded(self.next_button("Continue", Look::Main, t), !ready)
                    .when(ready, |b| {
                        b.on_click(cx.listener(|this, _, _, cx| this.go_on(|_| {}, cx)))
                    });
                (body.into_any_element(), vec![next.into_any_element()])
            }
            Step::WhenOff => {
                let advice = self.advice();
                let steps_in = s.computers.order.contains(&Who::Here);
                let here = if v.works_alone() {
                    "It already has a\nmodel for that".into()
                } else {
                    advice.as_ref().map_or_else(
                        || "It needs a model for that".into(),
                        |r| {
                            let size = size(r.model.file().size);
                            if r.model.file().size < 1_000_000_000 {
                                format!("Downloads a small\nmodel for that, {size}")
                            } else {
                                format!("Downloads a model\nfor that, {size}")
                            }
                        },
                    )
                };
                let model = advice.map(|r| r.model.id.clone());
                let body = column()
                    .child(self.speaker(Face::Calm, "Every computer needs a nap.".into(), t, cx))
                    .child(self.title_and_line(format!("And when {other} is off?"), None, t))
                    .child(
                        pair()
                            .child(self.choice(
                                "step-in",
                                Icon::for_kind(v.about.kind),
                                false,
                                format!("This {noun} steps in"),
                                here,
                                steps_in && v.works_alone(),
                                t,
                                cx,
                                move |this, cx| {
                                    this.change(|s| {
                                        s.computers.leave_out(&Who::Here);
                                        s.computers.order.push(Who::Here);
                                    });
                                    if let Some(model) =
                                        model.as_ref().filter(|_| !this.view.works_alone())
                                    {
                                        this.get_model(&None, model);
                                    }
                                    this.go_on(|_| {}, cx);
                                },
                            ))
                            .child(self.choice(
                                "wait",
                                Icon::Clock,
                                true,
                                format!("Wait for {other}"),
                                format!("Your recording is kept\nuntil {other} is back"),
                                !steps_in,
                                t,
                                cx,
                                |this, cx| {
                                    this.change(|s| s.computers.leave_out(&Who::Here));
                                    this.go_on(|_| {}, cx);
                                },
                            )),
                    );
                (body.into_any_element(), Vec::new())
            }
            Step::Microphone => self.microphone_question(t, cx),
            Step::Share => {
                let code = self.core.code().map(|(code, _)| code);
                let body = column()
                    .child(self.speaker(Face::Calm, "Who else is joining?".into(), t, cx))
                    .child(self.title_and_line("Now connect the others", None, t))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .child(steps(
                                [
                                    "Open Yappr on your phone or the other computer",
                                    "On a computer, pick “Several computers”, then “Another one”",
                                    "Scan or paste this code. It works for 10 minutes",
                                ],
                                if code.is_some() { 424. } else { 616. },
                                t,
                            ))
                            .children(code.as_ref().and_then(|c| qr(c, t)).map(|q| q.mt(px(30.)))),
                    )
                    .children(code.as_ref().map(|code| {
                        let line = self.code_line("share", code, false, t, cx);
                        line.mt(px(12.)).w(px(616.))
                    }))
                    .child(
                        text(
                            if v.sharing_problem.is_some() {
                                parts::CANT_SHARE
                            } else if code.is_none() {
                                parts::NO_NETWORK
                            } else {
                                "Waiting for the first one"
                            },
                            14.,
                        )
                        .mt(px(16.))
                        .text_color(if v.sharing_problem.is_some() {
                            t.danger
                        } else {
                            t.ink_3
                        }),
                    );
                let later = self
                    .next_button("Do it later", Look::Soft, t)
                    .on_click(cx.listener(|this, _, _, cx| this.go_on(|_| {}, cx)));
                (body.into_any_element(), vec![later.into_any_element()])
            }
            Step::TalkHere => {
                let words = match v.clients.iter().find(|c| c.connected) {
                    Some(c) => short(format!("Hi there, {}!", c.about.name), "Hi there!"),
                    None => "They can join any time.".into(),
                };
                let body = column()
                    .child(self.speaker(Face::Logo, words, t, cx))
                    .child(self.title_and_line("Will you talk on this one too?", None, t))
                    .child(
                        pair()
                            .child(self.choice(
                                "talk-yes",
                                Icon::Mic,
                                false,
                                "Yes, here too".into(),
                                "Next up: your\nmicrophone and your key".into(),
                                progress.talk_here == Some(true),
                                t,
                                cx,
                                |this, cx| this.go_on(|p| p.talk_here = Some(true), cx),
                            ))
                            .child(self.choice(
                                "talk-no",
                                Icon::MicOff,
                                true,
                                "No, just the others".into(),
                                "Then you’re done here".into(),
                                progress.talk_here == Some(false),
                                t,
                                cx,
                                |this, cx| this.go_on(|p| p.talk_here = Some(false), cx),
                            )),
                    );
                (body.into_any_element(), Vec::new())
            }
            Step::Press => {
                let words = if setup.unheard {
                    "We’ll fix the sound later."
                } else {
                    "Loud and clear!"
                };
                let answer = |press: Press| {
                    move |this: &mut Self, cx: &mut Context<Self>| {
                        this.change(move |s| s.dictation.press = press);
                        this.go_on(|_| {}, cx);
                    }
                };
                let again = s.setup_done || v.handy.has_settings();
                let body = column()
                    .child(self.speaker(Face::Logo, words.into(), t, cx))
                    .child(self.title_and_line("How do you want to talk?", None, t))
                    .child(
                        pair()
                            .child(self.choice(
                                "hold",
                                Icon::Hold,
                                false,
                                "Hold a key".into(),
                                "Let go and it’s typed.\nGood for quick messages".into(),
                                again && s.dictation.press == Press::Hold,
                                t,
                                cx,
                                answer(Press::Hold),
                            ))
                            .child(self.choice(
                                "once",
                                Icon::Touch,
                                true,
                                "Press once".into(),
                                "Press again to stop.\nGood for long texts".into(),
                                again && s.dictation.press == Press::Once,
                                t,
                                cx,
                                answer(Press::Once),
                            )),
                    );
                (body.into_any_element(), Vec::new())
            }
            Step::Key if v.gnome.is_some() => {
                let gnome = v.gnome.clone().unwrap_or_default();
                self.gnome_key_question(&gnome, t, cx)
            }
            Step::Key => {
                let key = self.key();
                let lines = wrapped(self.shortcuts().for_press(s.dictation.press));
                let body = column()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .h(px(112.))
                            .min_w(px(112.))
                            .px(px(24.))
                            .rounded(px(32.))
                            .bg(t.raised)
                            // Long combinations have to fit as well.
                            .child(heading(
                                key.clone(),
                                if key.chars().count() > 20 { 26. } else { 36. },
                            )),
                    )
                    .child(self.title_and_line(
                        "Add your key, then press it",
                        Some(
                            "Paste this at the end of ~/.config/hypr/bindings.lua and save.".into(),
                        ),
                        t,
                    ))
                    .child(
                        self.code_line("key", &lines, false, t, cx)
                            .mt(px(28.))
                            .w(px(if widest(&lines) > 44 { 640. } else { 500. })),
                    )
                    .child(
                        text(format!("Waiting for {key}"), 14.)
                            .mt(px(20.))
                            .text_color(t.ink_3),
                    );
                let other = button("other-key", Look::Plain, Fit::Large, t)
                    .relative()
                    .child(self.spots.mark("other-key"))
                    .child(parts::label("Other keys"))
                    .on_click(
                        cx.listener(|this, _, window, cx| this.open_keys("other-key", window, cx)),
                    );
                let later = self
                    .next_button("Do it later", Look::Soft, t)
                    .on_click(cx.listener(|this, _, _, cx| this.go_on(|p| p.no_key = true, cx)));
                (
                    body.into_any_element(),
                    vec![other.into_any_element(), later.into_any_element()],
                )
            }
            Step::Try => self.try_question(t, cx),
            Step::History => {
                let again = s.setup_done || v.handy.has_settings();
                let body = column()
                    .child(self.speaker(Face::Logo, "Last question!".into(), t, cx))
                    .child(self.title_and_line("Should Yappr remember what you say?", None, t))
                    .child(
                        pair()
                            .child(self.choice(
                                "keep",
                                Icon::History,
                                false,
                                "Yes, keep it".into(),
                                "Find and copy it later. It\nstays on this computer".into(),
                                again && s.dictation.keep_history,
                                t,
                                cx,
                                |this, cx| {
                                    this.change(|s| s.dictation.keep_history = true);
                                    this.go_on(|_| {}, cx);
                                },
                            ))
                            .child(self.choice(
                                "forget",
                                Icon::Delete,
                                true,
                                "No, forget it".into(),
                                "It gets typed, and then it’s gone".into(),
                                again && !s.dictation.keep_history,
                                t,
                                cx,
                                |this, cx| {
                                    this.change(|s| s.dictation.keep_history = false);
                                    this.go_on(|_| {}, cx);
                                },
                            )),
                    );
                (body.into_any_element(), Vec::new())
            }
            Step::Done | Step::Listening => {
                let (title, line) = if step == Step::Listening {
                    (
                        "Ready to listen",
                        "Leave this computer on, and the others can talk.".into(),
                    )
                } else if progress.no_key {
                    (
                        "You’re ready to yap",
                        "Yappr stays in the background. Your key is in Settings.".into(),
                    )
                } else {
                    (
                        "You’re ready to yap",
                        format!(
                            "Yappr stays in the background. {} in any app.",
                            self.key_words()
                        ),
                    )
                };
                let on = v.autostart;
                let body = column()
                    .child(face(Face::Logo, 112.))
                    .child(self.title_and_line(title, Some(line), t))
                    .child(
                        parts::row(t)
                            .mt(px(28.))
                            .w(px(500.))
                            .child(bold("Start when I log in", 15.).flex_1())
                            .child(
                                parts::toggle("start-at-login", on, "Start when I log in", t)
                                    .on_click(cx.listener(move |this, _, _, _| {
                                        this.core.act(Do::Autostart(!on))
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .mt(px(32.))
                            .child(self.big_button("Open Yappr", t).on_click(
                                cx.listener(|this, _, window, cx| this.finish_setup(window, cx)),
                            )),
                    );
                (body.into_any_element(), Vec::new())
            }
        }
    }

    fn big_button(&self, label: &'static str, t: &Theme) -> Stateful<Div> {
        button("start", Look::Main, Fit::Huge, t).child(parts::label(label))
    }

    fn language_tile(
        &self,
        code: &'static str,
        hello: String,
        name: SharedString,
        picked: bool,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let hover = t.selected;
        parts::with_ring(div().id(SharedString::from(format!("language-{code}"))), t)
            .role(Role::CheckBox)
            .aria_selected(picked)
            .relative()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .w(px(152.))
            .h(px(84.))
            .rounded(px(32.))
            .bg(if picked { t.ink } else { t.raised })
            .cursor_pointer()
            .when(!picked, |s| s.hover(move |s| s.bg(hover)))
            .when(code.is_empty(), |s| {
                s.child(self.spots.mark("all-languages"))
            })
            .child(heading(hello, 22.).text_color(if picked { t.canvas } else { t.ink }))
            .child(bold(name, 13.).text_color(if picked { t.canvas } else { t.ink_2 }))
            .on_click(cx.listener(move |this, _, window, cx| {
                if code.is_empty() {
                    this.open_all_languages(window, cx);
                } else {
                    this.pick_language(code, cx);
                }
            }))
            .into_any_element()
    }

    fn pick_language(&mut self, code: &'static str, cx: &mut Context<Self>) {
        let was = self
            .view
            .settings
            .languages
            .iter()
            .any(|c| languages::identity(c) == code);
        self.change(move |s| {
            if was {
                s.languages.retain(|c| languages::identity(c) != code);
            } else {
                s.languages.push(code.to_owned());
            }
            s.language = None;
        });
        if let (Some(setup), Some(language)) = (&mut self.setup, languages::find(code)) {
            setup.greeting.retain(|g| *g != language.hello);
            if !was {
                setup.greeting.insert(0, language.hello);
                setup.greeting.truncate(2);
            }
            setup.picked = None;
        }
        cx.notify();
    }

    fn open_all_languages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mine = &self.view.settings.languages;
        let items = languages::all()
            .iter()
            .map(|l| {
                Item::new(l.name, move |this, _, cx| this.pick_language(l.code, cx))
                    .note(if l.native == l.name { "" } else { l.native })
                    .chosen(mine.iter().any(|c| languages::identity(c) == l.code))
            })
            .collect();
        let place = self.spots.below("all-languages");
        self.open_menu(place, 320., None, items, window, cx);
        if let Some(menu) = &mut self.menu {
            menu.stays = true;
            menu.at = None;
        }
        self.make_searchable("Find a language", window, cx);
    }

    fn match_question(
        &mut self,
        step: Step,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> (AnyElement, Vec<AnyElement>) {
        let v = self.view.clone();
        let there = matching_for_other(step);
        let place: Where = v.chosen().filter(|_| there).map(|r| r.id.clone());
        let column = || div().flex().flex_col().items_center();
        let looking = !there && v.machine.is_none();
        let Some(advice) = self.advice() else {
            let (which, title, line) = if looking {
                (
                    Face::Calm,
                    "One moment",
                    "Yappr is having a look at this computer.",
                )
            } else {
                (
                    Face::Upset,
                    "No model knows them all",
                    "Go back and pick fewer languages, or choose a model yourself later, in Models.",
                )
            };
            let body = column()
                .child(face(which, 96.))
                .child(self.title_and_line(title, Some(line.into()), t).w(px(360.)));
            let next = (!looking).then(|| {
                self.next_button("Continue", Look::Soft, t)
                    .on_click(cx.listener(|this, _, _, cx| this.go_on(|_| {}, cx)))
                    .into_any_element()
            });
            return (body.into_any_element(), next.into_iter().collect());
        };
        let Some(setup) = &self.setup else {
            return (div().into_any_element(), Vec::new());
        };
        let spoken = &v.settings.languages;
        let on = v
            .chosen()
            .filter(|_| there)
            .map_or_else(|| "this computer".into(), |r| r.about.name.clone());
        let last = spoken
            .last()
            .map(|c| languages::name(c))
            .unwrap_or_default();
        let (which, words) = if there {
            (
                Face::Calm,
                short(format!("Let’s teach it {last}."), "Let’s teach it more."),
            )
        } else if advice.slow {
            (
                Face::Calm,
                short(
                    format!("{last} too? Few models do."),
                    "Few models know all that.",
                ),
            )
        } else if advice.by_gpu {
            (Face::Logo, "Ooh, a graphics card!".into())
        } else {
            (Face::Logo, "Easy, I know just the one.".into())
        };
        let title = if there {
            format!("This one fits {on}")
        } else {
            "This one fits you best".into()
        };
        let first = advice.model;
        let here = already_here(&v)
            .filter(|_| !there)
            .and_then(|id| catalog().get(&id))
            .filter(|m| m.id != first.id && m.knows_all(spoken))
            .filter(|m| advice.alternatives.iter().all(|a| a.model.id != m.id));
        let picked = setup.picked.clone().filter(|p| {
            advice.alternatives.iter().any(|a| a.model.id == *p) || here.is_some_and(|m| m.id == *p)
        });
        let radio = |on: bool| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(24.))
                .rounded_full()
                .when(on, |s| {
                    s.bg(t.ink)
                        .child(div().size(px(10.)).rounded_full().bg(t.raised))
                })
                .when(!on, |s| s.border_2().border_color(t.line_strong))
        };
        let fact = |symbol: Icon, warn: bool, words: String| {
            let (ink, soft) = if warn {
                (t.ring, t.ring_soft)
            } else {
                (t.live, t.live_soft)
            };
            div()
                .flex()
                .items_center()
                .gap(px(11.))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(px(22.))
                        .rounded_full()
                        .bg(soft)
                        .text_color(ink)
                        .child(icon(symbol, 16.)),
                )
                .child(bold(words, 15.).min_w_0().text_color(t.ink))
        };
        let speed = if advice.slow {
            fact(
                Icon::Clock,
                true,
                format!(
                    "Takes a few seconds per sentence {}",
                    if there { "there" } else { "here" }
                ),
            )
        } else if advice.by_gpu {
            fact(
                Icon::Check,
                false,
                format!(
                    "Fast, thanks to {} graphics card",
                    if there { "its" } else { "your" }
                ),
            )
        } else {
            fact(Icon::Check, false, format!("Fast on {on}"))
        };
        let best = picked.is_none();
        let card = parts::with_ring(div().id("best"), t)
            .when(best, |s| s.border_color(t.ink))
            .flex()
            .flex_col()
            .gap(px(9.))
            .w(px(500.))
            .p(px(24.))
            .rounded(px(40.))
            .bg(t.raised)
            .cursor_pointer()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(heading(first.name.clone(), 24.).text_color(t.ink))
                    .child(radio(best)),
            )
            .child(
                // The grades end where they do in the rows below.
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .pr(px(30.))
                    .child(
                        fact(Icon::Check, false, format!("Knows {}", known(spoken)))
                            .flex_1()
                            .min_w_0(),
                    )
                    .children(
                        // Higher than the line, which stays as far from the next one
                        // as the others are.
                        grades(&first.id, Some(first), spoken, t).map(|g| g.my(px(-7.))),
                    ),
            )
            .child(speed)
            .child(fact(
                Icon::Check,
                false,
                format!("Works offline, {}", size(first.file().size)),
            ))
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(setup) = &mut this.setup {
                    setup.picked = None;
                }
                cx.notify();
            }));
        let others = advice.alternatives.iter().map(|a| (a.model, describe(a)));
        let rows: Vec<_> = here
            .map(|m| (m, "Already here, nothing to download".to_owned()))
            .into_iter()
            .chain(others)
            .map(|(offered, words)| {
                let id = offered.id.clone();
                let on = picked.as_ref() == Some(&id);
                parts::with_ring(parts::row(t).id(SharedString::from(id.clone())), t)
                    .when(on, |s| s.border_color(t.ink))
                    .w(px(500.))
                    .min_h(px(70.))
                    .cursor_pointer()
                    .child(parts::two_lines(name_line(offered.name.clone()), words, t))
                    .children(grades(&offered.id, Some(offered), spoken, t))
                    .child(radio(on))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(setup) = &mut this.setup {
                            setup.picked = Some(id.clone());
                        }
                        cx.notify();
                    }))
            })
            .collect();
        let model = picked.unwrap_or_else(|| first.id.clone());
        let have = match &place {
            None => v.installed.contains(&model),
            Some(_) => v.chosen().is_some_and(|r| r.status.models.contains(&model)),
        };
        let body = column()
            .child(self.speaker(which, words, t, cx))
            .child(self.title_and_line(title, None, t))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .mt(px(30.))
                    .child(card)
                    .children(rows),
            );
        let next = self
            .next_button(if have { "Continue" } else { "Download" }, Look::Main, t)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.get_model(&place, &model);
                this.go_on(|_| {}, cx);
            }));
        let explain = self.grades_button(Fit::Large, t, cx);
        (
            body.into_any_element(),
            vec![explain.into_any_element(), next.into_any_element()],
        )
    }

    fn code_question(
        &mut self,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> (AnyElement, Vec<AnyElement>) {
        let error = self
            .setup
            .as_ref()
            .and_then(|s| s.code_error)
            .filter(|_| self.code_problem.is_some());
        let wrong = error.is_some();
        let input = field(t)
            .w(px(500.))
            .mt(px(12.))
            .border_color(if wrong { t.danger } else { t.accent_ink })
            .child(Input::new(&self.code).appearance(false));
        let column = div().flex().flex_col().items_center();
        let body = if let Some(error) = error {
            let (title, line) = code_words(error);
            column
                .child(face(Face::Upset, 96.))
                .child(self.title_and_line(title, Some(line.into()), t).w(px(360.)))
                .child(input.mt(px(32.)))
        } else {
            column
                .child(self.speaker(Face::Calm, "I need a secret code.".into(), t, cx))
                .child(self.title_and_line(
                    "Get a code from the other computer",
                    Some("Yappr is already set up there? The code is in Computers.".into()),
                    t,
                ))
                .child(steps(
                    [
                        "Open Yappr there",
                        "Pick “Several computers”, then “This one”",
                        "Copy the code and paste it here",
                    ],
                    500.,
                    t,
                ))
                .child(input)
        };
        let idle = self.pairing || self.code.read(cx).value().trim().is_empty();
        let next = parts::faded(
            self.next_button(
                if self.pairing {
                    "Connecting"
                } else {
                    "Connect"
                },
                Look::Main,
                t,
            ),
            idle,
        )
        .on_click(cx.listener(|this, _, window, cx| this.pair(window, cx)));
        (body.into_any_element(), vec![next.into_any_element()])
    }

    fn microphone_question(
        &mut self,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> (AnyElement, Vec<AnyElement>) {
        let Some(setup) = &self.setup else {
            return (div().into_any_element(), Vec::new());
        };
        let heard = self.core.levels.heard_something();
        let silent = !heard && setup.entered.elapsed() > QUIET;
        let dots = setup.dots.clone();
        dots.update(cx, |dots, cx| {
            dots.show(if silent { Scene::Failed } else { Scene::Voice }, cx)
        });
        let busy = self.waiting_for_model().is_some();
        let column = div().flex().flex_col().items_center();
        let top = if silent {
            column
                .child(face(Face::Upset, 96.))
                .child(self.title_and_line(
                    "No sound yet",
                    Some("Check that the microphone isn’t muted, or pick another one.".into()),
                    t,
                ))
        } else {
            let words = if busy {
                "It’s downloading. Let’s talk!"
            } else {
                "Now let’s hear you!"
            };
            column
                .child(self.speaker(Face::Calm, words.into(), t, cx))
                .child(self.title_and_line(
                    "Say something",
                    Some("The dots should move with your voice. Nothing is saved.".into()),
                    t,
                ))
        };
        let body = top
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(500.))
                    .h(px(156.))
                    .mt(px(28.))
                    .rounded(px(40.))
                    .bg(t.field)
                    .overflow_hidden()
                    .child(dots),
            )
            .child(
                parts::dropdown("setup-microphone", self.microphone_name(), false, t)
                    .relative()
                    .w(px(500.))
                    .mt(px(10.))
                    .child(self.spots.mark("setup-microphone"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        if let Some(setup) = &mut this.setup {
                            setup.entered = Instant::now();
                        }
                        this.open_microphones("setup-microphone", window, cx);
                    })),
            );
        let (label, look) = if silent {
            ("Continue anyway", Look::Soft)
        } else {
            ("Sounds good", Look::Main)
        };
        let next = self
            .next_button(label, look, t)
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(setup) = &mut this.setup {
                    setup.unheard = silent;
                }
                this.go_on(|_| {}, cx);
            }));
        (body.into_any_element(), vec![next.into_any_element()])
    }

    fn try_question(&mut self, t: &Theme, cx: &mut Context<Self>) -> (AnyElement, Vec<AnyElement>) {
        let v = self.view.clone();
        let hold = v.press() == Press::Hold;
        let column = div().flex().flex_col().items_center();
        let skip = |this: &Self, cx: &mut Context<Self>| {
            let _ = this;
            button("skip", Look::Plain, Fit::Large, t)
                .child(parts::label("Skip"))
                .on_click(cx.listener(|this, _, _, cx| this.go_on(|_| {}, cx)))
                .into_any_element()
        };
        if let Some(percent) = self.waiting_for_model() {
            let stopped = v
                .downloads
                .iter()
                .find_map(|d| d.problem.map(|p| (d.model.clone(), p)));
            let mut buttons = vec![skip(self, cx)];
            let body = if let Some((model, problem)) = stopped {
                let line = super::models::explain_download(problem, &format!("this {}", v.noun()));
                buttons.push(
                    self.next_button("Try again", Look::Main, t)
                        .on_click(cx.listener(move |this, _, _, _| this.get_model(&None, &model)))
                        .into_any_element(),
                );
                column
                    .child(face(Face::Upset, 96.))
                    .child(self.title_and_line("The download stopped", Some(format!("{line}.")), t))
            } else {
                column
                    .child(self.speaker(Face::Logo, "You’re faster than me!".into(), t, cx))
                    .child(self.title_and_line(
                        "Almost there",
                        Some("Your model is still downloading. Then you can try it.".into()),
                        t,
                    ))
                    .child(parts::progress(percent, Some(500.), 28., t.field, t).mt(px(28.)))
                    .child(
                        text(format!("{percent}%"), 14.)
                            .mt(px(10.))
                            .text_color(t.ink_2),
                    )
            };
            return (body.into_any_element(), buttons);
        }
        let screen = |words: AnyElement| {
            div()
                .w(px(500.))
                .min_h(px(150.))
                .mt(px(28.))
                .p(px(28.))
                .rounded(px(40.))
                .bg(t.field)
                .font_weight(FontWeight::BOLD)
                .text_size(px(22.))
                .line_height(px(32.))
                .child(words)
        };
        if let Some(tried) = &v.tried {
            let body = column
                .child(self.speaker(Face::Logo, "Look, no hands!".into(), t, cx))
                .child(self.title_and_line("That’s you, typed", None, t))
                .child(screen(
                    div()
                        .text_color(t.ink)
                        .child(tried.clone())
                        .into_any_element(),
                ));
            let next = self
                .next_button("Continue", Look::Main, t)
                .on_click(cx.listener(|this, _, _, cx| this.go_on(|_| {}, cx)));
            return (body.into_any_element(), vec![next.into_any_element()]);
        }
        let line = if hold {
            "Let go when you’re done."
        } else {
            "Press it again when you’re done."
        };
        // A long combination would run out of the window as a title.
        let words = self.key_words();
        let (title, line) = if words.chars().count() <= 20 {
            (format!("{words} and say a sentence"), line.to_owned())
        } else {
            ("Say a sentence".into(), format!("{words} to talk. {line}"))
        };
        let caret = div()
            .flex()
            .items_center()
            .gap(px(3.))
            .text_color(t.ink_3)
            .child(div().w(px(3.)).h(px(26.)).rounded_full().bg(t.accent_ink))
            .child(match v.phase {
                yappr_core::view::Phase::Transcribing | yappr_core::view::Phase::Inserting => {
                    "Writing"
                }
                _ => "Your words appear here",
            });
        let body = column
            .child(self.speaker(Face::Logo, "Your key works!".into(), t, cx))
            .child(self.title_and_line(title, Some(line), t))
            .child(screen(caret.into_any_element()));
        (body.into_any_element(), vec![skip(self, cx)])
    }
}

fn size_of(width: f32, height: f32) -> Size<Pixels> {
    gpui_kit::size(px(width), px(height))
}

/// "English and German", or a number if there are too many to list.
fn known(spoken: &[String]) -> String {
    if spoken.len() <= 3 {
        languages::list(spoken)
    } else {
        format!("all {} of your languages", spoken.len())
    }
}

/// The same for a screen that has room for a title and a line.
fn code_words(error: PairError) -> (&'static str, &'static str) {
    use yappr_core::net::protocol::Refusal;
    match error {
        PairError::NotACode => (
            "That isn’t a code",
            "Copy all of it on the other computer. It starts with yappr://",
        ),
        PairError::Unreachable => (
            "Nobody answers",
            "Is Yappr running on the other computer, and are both on the same network?",
        ),
        PairError::Refused(Refusal::BadCode) => (
            "That code has expired",
            "Codes work once, for 10 minutes. Copy a new one on the other computer.",
        ),
        other => ("That didn’t work", other.explain()),
    }
}

/// Breaks long lines where Lua doesn't mind.
fn wrapped(lines: &str) -> String {
    let lines: Vec<_> = lines.lines().map(wrapped_line).collect();
    lines.join("\n")
}

fn wrapped_line(line: &str) -> String {
    let line = match line.strip_prefix("o.bind_hold(") {
        Some(rest) => match rest.splitn(5, ", ").collect::<Vec<_>>().as_slice() {
            [key, a, b, c, d] => format!("o.bind_hold({key},\n  {a}, {b},\n  {c}, {d}"),
            _ => line.to_owned(),
        },
        None if widest(line) > 44 => line
            .replace("\", hl.dsp", "\",\n  hl.dsp")
            .replace("\", \"yappr ", "\",\n  \"yappr "),
        None => line.to_owned(),
    };
    line.replace("), { release", "),\n  { release")
        .replace(", long_press", ",\n    long_press")
        .replace("\", { ", "\",\n  { ")
        .replace(
            ", ignore_mods = true, non_consuming",
            ",\n    ignore_mods = true, non_consuming",
        )
}

fn widest(lines: &str) -> usize {
    lines.lines().map(|l| l.chars().count()).max().unwrap_or(0)
}

/// Three numbered lines.
pub fn steps(lines: [&'static str; 3], width: f32, t: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(14.))
        .w(px(width))
        .mt(px(30.))
        .px(px(26.))
        .py(px(24.))
        .rounded(px(32.))
        .bg(t.raised)
        .children(lines.into_iter().enumerate().map(|(n, line)| {
            div()
                .flex()
                .items_center()
                .gap(px(14.))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(px(30.))
                        .rounded_full()
                        .bg(t.accent_soft)
                        .text_color(t.accent_ink)
                        .font_family(DISPLAY)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(15.))
                        .line_height(relative(1.))
                        .child((n + 1).to_string()),
                )
                .child(bold(line, 15.).flex_1().min_w_0().text_color(t.ink))
        }))
}

#[cfg(test)]
mod tests {
    use super::{widest, wrapped};
    use yappr_core::{
        settings::Dictation,
        shortcuts::{Omarchy, Shortcuts},
    };

    #[test]
    fn long_lines_are_wrapped_without_changing_them() {
        let keys = [
            ("F8", 47),
            ("SUPER + CTRL + space", 47),
            ("Control_R", 62),
            ("ISO_Level3_Shift", 62),
            ("SUPER + CTRL + ALT + SHIFT + space", 62),
        ];
        for (key, limit) in keys {
            for helpers in [true, false] {
                let dictation = Dictation {
                    key: key.into(),
                    ..Dictation::default()
                };
                let mut omarchy = Omarchy::default();
                omarchy.helpers = helpers;
                let lines = Shortcuts::new(&dictation, &omarchy);
                for line in [&lines.hold, &lines.once] {
                    let wrapped = wrapped(line);
                    assert!(widest(&wrapped) <= limit, "{wrapped}");
                    let squash = |s: &str| s.split_whitespace().collect::<String>();
                    assert_eq!(squash(&wrapped), squash(line));
                }
            }
        }
    }
}
