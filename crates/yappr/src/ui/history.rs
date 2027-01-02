//! Everything that was said, with search on the left and one entry on the
//! right.

use super::{
    main_window::Main,
    menu::{Choice, Item, Place, act},
    parts::{self, Face, Fit, Icon, Look, bold, button, face, field, heading, icon, text},
    theme::{TEXT, Theme, theme},
};
use component::input::{Input, InputEvent, InputState};
use gpui_kit::{prelude::*, *};
use std::sync::Arc;
use yappr_core::{app::Do, clock, history::Entry};

enum Row {
    Day(SharedString),
    /// Its place in the list of entries.
    Entry(usize),
}

pub struct HistoryPage {
    /// The newest ones, whatever is being searched for.
    pub latest: Vec<Entry>,
    pub loaded: bool,
    pub selected: Option<i64>,
    search: Entity<InputState>,
    found: Arc<Vec<Entry>>,
    rows: Vec<Row>,
    list: ListState,
    loading: Option<Task<()>>,
    focused: bool,
}

/// More than anyone scrolls through; searching looks at everything.
const LIMIT: usize = 2000;

impl HistoryPage {
    pub fn new(window: &mut Window, cx: &mut Context<Main>) -> Self {
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder("Find something you said"));
        cx.subscribe(&search, |this: &mut Main, _, event, cx| match event {
            InputEvent::Change => this.load_history(cx),
            InputEvent::Focus | InputEvent::Blur => {
                this.history.focused = matches!(event, InputEvent::Focus);
                cx.notify();
            }
            _ => {}
        })
        .detach();
        Self {
            latest: Vec::new(),
            loaded: false,
            selected: None,
            search,
            found: Arc::default(),
            rows: Vec::new(),
            list: ListState::new(0, ListAlignment::Top, px(300.)),
            loading: None,
            focused: false,
        }
    }

    fn words(&self, cx: &App) -> String {
        self.search.read(cx).value().trim().to_owned()
    }

    fn entry(&self, id: i64) -> Option<&Entry> {
        self.found.iter().chain(&self.latest).find(|e| e.id == id)
    }
}

/// "desktop didn’t answer"
pub fn describe_problem(entry: &Entry) -> String {
    entry
        .problem
        .clone()
        .unwrap_or_else(|| "something went wrong".into())
}

fn capital(words: &str) -> String {
    let mut letters = words.chars();
    letters
        .next()
        .map_or_else(String::new, |c| c.to_uppercase().chain(letters).collect())
}

impl Main {
    pub fn load_history(&mut self, cx: &mut Context<Self>) {
        let core = self.core.clone();
        let words = self.history.words(cx);
        self.history.loading = Some(cx.spawn(async move |this, cx| {
            let search = words.clone();
            let found = cx.background_executor().spawn(async move {
                core.history(|h| {
                    let latest = h.list("", 50)?;
                    let found = h.list(&search, LIMIT)?;
                    anyhow::Ok((latest, found))
                })
            });
            let found = found.await;
            let _ = this.update(cx, |this, cx| {
                match found {
                    Ok((latest, found)) => this.show_entries(latest, found, !words.is_empty()),
                    Err(e) => log::error!("the history can't be read: {e:#}"),
                }
                cx.notify();
            });
        }));
    }

    fn show_entries(&mut self, latest: Vec<Entry>, found: Vec<Entry>, searching: bool) {
        let page = &mut self.history;
        page.loaded = true;
        page.latest = latest;
        page.rows.clear();
        if searching {
            page.rows
                .push(Row::Day(format!("{} found", found.len()).into()));
        }
        let mut day = String::new();
        for (n, entry) in found.iter().enumerate() {
            let this_day = clock::day(entry.created);
            if !searching && this_day != day {
                page.rows.push(Row::Day(this_day.clone().into()));
                day = this_day;
            }
            page.rows.push(Row::Entry(n));
        }
        if !page
            .selected
            .is_some_and(|id| found.iter().any(|e| e.id == id))
        {
            page.selected = found.first().map(|e| e.id);
        }
        page.found = Arc::new(found);
        page.list.splice(0..page.list.item_count(), page.rows.len());
    }

    pub fn copy_entry(&mut self, id: i64, cx: &mut Context<Self>) {
        if let Some(words) = self.history.entry(id).and_then(|e| e.text.clone()) {
            self.copy(words, cx);
        }
    }

    fn copy_original(&mut self, id: i64, cx: &mut Context<Self>) {
        if let Some(words) = self.history.entry(id).and_then(|e| e.original.clone()) {
            self.copy(words, cx);
        }
    }

    pub fn play(&mut self, id: i64, cx: &mut Context<Self>) {
        if self.playing.take() == Some(id) {
            self.player.stop();
            cx.notify();
            return;
        }
        if !self.history.entry(id).is_some_and(|e| e.has_recording) {
            return;
        }
        self.playing = Some(id);
        let (core, player) = (self.core.clone(), self.player.clone());
        cx.spawn(async move |this, cx| {
            let playing = cx.background_executor().spawn(async move {
                let file = core.history(|h| h.recording_file(id));
                file.map_or(Ok(()), |file| player.play(&file))
            });
            let result = playing.await;
            let _ = this.update(cx, |this, cx| {
                if this.playing == Some(id) {
                    this.playing = None;
                }
                if let Err(e) = result {
                    log::error!("the recording can't be played: {e:#}");
                    this.toast("It can’t be played. Check the sound output", None, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn delete_entry(&mut self, id: i64, _: &mut Window, cx: &mut Context<Self>) {
        if self.playing == Some(id) {
            self.playing = None;
            self.player.stop();
        }
        // The one after it is next.
        if self.history.selected == Some(id) {
            let at = self.history.found.iter().position(|e| e.id == id);
            let next = at.and_then(|at| {
                self.history
                    .found
                    .get(at + 1)
                    .or(self.history.found.get(at.wrapping_sub(1)))
            });
            self.history.selected = next.map(|e| e.id);
        }
        let core = self.core.clone();
        cx.spawn(async move |this, cx| {
            let deleting = cx.background_executor().spawn({
                let core = core.clone();
                async move { core.history(|h| h.delete(id)) }
            });
            let deleted = deleting.await;
            core.act(Do::HistoryChanged);
            let _ = this.update(cx, |this, cx| match deleted {
                Ok(Some(deleted)) => {
                    let deleted = Arc::new(deleted);
                    let undo = act(move |this, _, cx| {
                        let (core, deleted) = (this.core.clone(), deleted.clone());
                        this.history.selected = Some(id);
                        cx.background_executor()
                            .spawn(async move {
                                if let Err(e) = core.history(|h| h.restore(&deleted)) {
                                    log::error!("the dictation can't be restored: {e:#}");
                                }
                                core.act(Do::HistoryChanged);
                            })
                            .detach();
                    });
                    this.toast("Dictation deleted", Some(("Undo", undo)), cx);
                }
                Ok(None) => {}
                Err(e) => {
                    log::error!("{e:#}");
                    this.toast("It couldn’t be deleted", None, cx);
                }
            });
        })
        .detach();
    }

    pub fn open_entry_menu(
        &mut self,
        id: i64,
        place: Place,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.history.entry(id).cloned() else {
            return;
        };
        let mut items = Vec::new();
        if entry.text.is_some() {
            items.push(
                Item::new("Copy", move |this, _, cx| this.copy_entry(id, cx))
                    .icon(Icon::Copy)
                    .note("Ctrl C"),
            );
            if entry.original.is_some() {
                items.push(
                    Item::new("Copy as spoken", move |this, _, cx| {
                        this.copy_original(id, cx)
                    })
                    .icon(Icon::Copy),
                );
            }
        } else if entry.has_recording {
            items.push(
                Item::new("Try again", move |this, _, cx| this.retry(id, false, cx))
                    .icon(Icon::Retry),
            );
        }
        if entry.has_recording {
            items.push(
                Item::new("Play", move |this, _, cx| this.play(id, cx))
                    .icon(Icon::Play)
                    .note("Space"),
            );
        }
        items.push(
            Item::new("Delete", move |this, window, cx| {
                this.delete_entry(id, window, cx)
            })
            .icon(Icon::Delete)
            .note("Del")
            .danger(),
        );
        self.open_menu(place, 240., None, items, window, cx);
    }

    fn retry(&mut self, entry: i64, here: bool, cx: &mut Context<Self>) {
        self.core.act(Do::Retry { entry, here });
        cx.notify();
    }

    fn clear_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let core = self.core.clone();
        cx.spawn_in(window, async move |this, cx| {
            let counting = cx
                .background_executor()
                .spawn(async move { core.history(|h| h.count()) });
            let count = counting.await.unwrap_or(0);
            let _ = this.update_in(cx, |this, window, cx| {
                let (what, noun) = (counted(count), this.view.noun());
                let choices = vec![
                    Choice {
                        label: "Cancel",
                        look: Look::Plain,
                        act: act(|_, _, _| {}),
                    },
                    Choice {
                        label: "Clear all",
                        look: Look::Danger,
                        act: act(|this, _, cx| {
                            this.player.stop();
                            this.forget_history(true, cx);
                        }),
                    },
                ];
                this.ask(
                    "Clear all history?",
                    format!("This deletes {what} from this {noun}. It can’t be undone."),
                    440.,
                    choices,
                    window,
                    cx,
                );
            });
        })
        .detach();
    }

    /// Deletes everything, or everything that has a text.
    pub fn forget_history(&mut self, all: bool, cx: &mut Context<Self>) {
        let core = self.core.clone();
        cx.background_executor()
            .spawn(async move {
                let result = core.history(|h| {
                    if all {
                        h.clear()
                    } else {
                        h.clear_transcribed()
                    }
                });
                if let Err(e) = result {
                    log::error!("the history can't be cleared: {e:#}");
                }
                core.act(Do::HistoryChanged);
            })
            .detach();
    }

    pub fn render_history(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let searching = !self.history.words(cx).is_empty();
        let empty = self.history.loaded && self.history.latest.is_empty();
        let right = if searching {
            Some(
                button("clear-search", Look::Plain, Fit::Small, t)
                    .child(parts::label("Clear search"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.history
                            .search
                            .update(cx, |s, cx| s.set_value("", window, cx));
                        this.load_history(cx);
                    })),
            )
        } else if empty {
            None
        } else {
            Some(
                button("clear-all", Look::Plain, Fit::Small, t)
                    .child(parts::label("Clear all"))
                    .on_click(cx.listener(|this, _, window, cx| this.clear_all(window, cx))),
            )
        };
        let bar = self.title("History", t, cx).children(right);
        if empty {
            let below = format!(
                "{} and speak. What you say shows up here, and only on this {}.",
                self.key_words(),
                self.view.noun()
            );
            return div()
                .size_full()
                .flex()
                .flex_col()
                .child(bar)
                .child(nothing("Nothing here yet", 30., below, t))
                .into_any_element();
        }
        let main = cx.entity();
        let rows = list(self.history.list.clone(), move |n, window, cx| {
            main.update(cx, |main, cx| main.history_row(n, window, cx))
        });
        let selected = self
            .history
            .selected
            .and_then(|id| self.history.entry(id))
            .cloned();
        let focused = self.history.focused;
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(bar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .gap(px(14.))
                    .pb(px(14.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_none()
                            .w(relative(0.438))
                            .child(
                                field(t)
                                    .flex_none()
                                    .when(focused, |s| s.border_color(t.accent_ink))
                                    .child(Input::new(&self.history.search).appearance(false)),
                            )
                            .child(rows.flex_1().min_h_0()),
                    )
                    .children(selected.map(|entry| self.entry_details(&entry, t, cx))),
            )
            .into_any_element()
    }

    fn history_row(&mut self, n: usize, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = theme(cx);
        let Some(row) = self.history.rows.get(n) else {
            return div().into_any_element();
        };
        let entry = match row {
            Row::Day(day) => {
                let above = if n == 0 { 14. } else { 12. };
                return div()
                    .pt(px(above))
                    .child(parts::section(day.clone(), None, &t).pb(px(11.)))
                    .into_any_element();
            }
            Row::Entry(n) => &self.history.found[*n],
        };
        let id = entry.id;
        let searching = !self.history.words(cx).is_empty();
        let when = if searching {
            clock::short(entry.created)
        } else {
            clock::time(entry.created)
        };
        let words = match &entry.text {
            Some(words) => text(self.near_match(words, cx), 15.),
            None => text(format!("Not transcribed, {}", describe_problem(entry)), 15.)
                .text_color(t.danger),
        };
        let open = self.history.selected == Some(id);
        let hover = t.hover;
        let row = parts::with_ring(div().id(("entry", id as u64)), &t)
            .flex()
            .items_center()
            .h(px(46.))
            .pl(px(16.))
            .pr(px(20.))
            .rounded_full()
            .cursor_pointer()
            .when(open, |s| s.bg(t.raised))
            .when(!open, |s| s.hover(move |s| s.bg(hover)))
            .child(text(when, 14.).flex_none().w(px(54.)).text_color(t.ink_3))
            .child(words.flex_1().min_w_0().truncate())
            .on_click(cx.listener(move |this, _, _, cx| {
                this.history.selected = Some(id);
                cx.notify();
            }));
        div()
            .pb(px(2.))
            .child(self.with_entry_keys(row, id, cx))
            .into_any_element()
    }

    /// In a long text, starts a little before what was searched for.
    fn near_match(&self, words: &str, cx: &App) -> String {
        let line = words.replace('\n', " ");
        let search = self.history.words(cx);
        match matches(&line, &search).first() {
            Some(range) if range.start > 40 => {
                let start = line[..range.start]
                    .char_indices()
                    .rev()
                    .nth(20)
                    .map_or(0, |(i, _)| i);
                format!("…{}", line[start..].trim_start())
            }
            _ => line,
        }
    }

    fn entry_details(
        &self,
        entry: &Entry,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = entry.id;
        let v = &self.view;
        let retrying = v.retrying.contains(&id);
        let playing = self.playing == Some(id);
        let play = entry.has_recording.then(|| {
            button("play", Look::Soft, Fit::Large, t)
                .child(icon(if playing { Icon::Stop } else { Icon::Play }, 20.))
                .child(parts::label(if playing { "Stop" } else { "Play" }))
                .on_click(cx.listener(move |this, _, _, cx| this.play(id, cx)))
        });
        let buttons = div().flex().flex_wrap().gap(px(8.));
        let body = match &entry.text {
            Some(words) => {
                let style = HighlightStyle {
                    color: Some(t.ring),
                    background_color: Some(t.ring_soft),
                    ..Default::default()
                };
                let marked = matches(words, &self.history.words(cx))
                    .into_iter()
                    .map(|r| (r, style));
                div()
                    .flex()
                    .flex_col()
                    .gap(px(22.))
                    .child(
                        div()
                            .font_family(TEXT)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(24.))
                            .line_height(px(33.))
                            .text_color(t.ink)
                            .child(StyledText::new(words.clone()).with_highlights(marked)),
                    )
                    .child(
                        buttons
                            .child(
                                button("copy", Look::Main, Fit::Large, t)
                                    .child(icon(Icon::Copy, 20.))
                                    .child(parts::label("Copy"))
                                    .on_click(
                                        cx.listener(move |this, _, _, cx| this.copy_entry(id, cx)),
                                    ),
                            )
                            .children(play),
                    )
                    .children(
                        entry
                            .original
                            .as_ref()
                            .map(|original| self.as_spoken(id, original, t, cx)),
                    )
            }
            None => {
                let again = parts::faded(button("retry", Look::Main, Fit::Large, t), retrying)
                    .child(icon(Icon::Retry, 20.))
                    .child(parts::label(if retrying {
                        "Trying again"
                    } else {
                        "Try again"
                    }))
                    .when(!retrying, |b| {
                        b.on_click(cx.listener(move |this, _, _, cx| this.retry(id, false, cx)))
                    });
                let here = (v.chosen().is_some() && v.works_alone() && !retrying).then(|| {
                    button("here", Look::Soft, Fit::Large, t)
                        .child(icon(Icon::for_kind(v.about.kind), 20.))
                        .child(parts::label(format!("Use this {}", v.noun())))
                        .on_click(cx.listener(move |this, _, _, cx| this.retry(id, true, cx)))
                });
                div()
                    .flex()
                    .flex_col()
                    .gap(px(22.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(16.))
                            .child(face(Face::Upset, 56.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(heading(capital_name(&describe_problem(entry), v), 26.))
                                    .child(
                                        text(
                                            "Your recording is safe. It stays here until it’s transcribed or you delete it.",
                                            15.,
                                        )
                                        .text_color(t.ink_2),
                                    ),
                            ),
                    )
                    .child(buttons.child(again).children(here).children(play))
            }
        };
        let failed = entry.text.is_none().then(|| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .h(px(138.))
                .mt(px(-16.))
                .mx(px(-16.))
                .mb(px(26.))
                .rounded(px(24.))
                .bg(t.field)
                .overflow_hidden()
                .child(self.failed.clone())
        });
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .p(px(30.))
            .pb(px(22.))
            .rounded(px(32.))
            .bg(t.raised)
            .children(failed)
            .child(
                div()
                    .id("details")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(body),
            )
            .child(
                div().flex().flex_none().justify_end().pt(px(14.)).child(
                    button("delete", Look::Danger, Fit::Small, t)
                        .child(parts::label("Delete"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.delete_entry(id, window, cx)
                        })),
                ),
            )
    }

    /// What a text was before clean-up and plugins.
    fn as_spoken(&self, id: i64, original: &str, t: &Theme, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(12.))
            .p(px(20.))
            .rounded(px(24.))
            .bg(t.field)
            .child(bold("As you said it", 13.).text_color(t.ink_3))
            .child(
                text(original.to_owned(), 15.)
                    .line_height(px(22.))
                    .text_color(t.ink_2),
            )
            .child(
                button("copy-original", Look::Soft, Fit::Small, t)
                    .child(icon(Icon::Copy, 18.))
                    .child(parts::label("Copy"))
                    .on_click(cx.listener(move |this, _, _, cx| this.copy_original(id, cx))),
            )
    }
}

/// A sentence starts with a capital letter, but a computer's name keeps its
/// own spelling.
fn capital_name(words: &str, view: &yappr_core::view::View) -> String {
    let named = view
        .remotes
        .iter()
        .any(|r| words.starts_with(&r.about.name));
    if named {
        words.to_owned()
    } else {
        capital(words)
    }
}

/// "48 dictations and their recordings"
pub fn counted(count: usize) -> String {
    match count {
        1 => "1 dictation and its recording".into(),
        n => format!("{n} dictations and their recordings"),
    }
}

/// Where `search` appears in `words`, ignoring case.
fn matches(words: &str, search: &str) -> Vec<std::ops::Range<usize>> {
    let needle: Vec<char> = search.trim().to_lowercase().chars().collect();
    if needle.is_empty() {
        return Vec::new();
    }
    // Every lowercase letter with the place of the letter it came from.
    let letters: Vec<(char, usize, usize)> = words
        .char_indices()
        .flat_map(|(i, c)| c.to_lowercase().map(move |l| (l, i, i + c.len_utf8())))
        .collect();
    let mut found = Vec::new();
    let mut at = 0;
    while at + needle.len() <= letters.len() {
        let part = &letters[at..at + needle.len()];
        if part.iter().map(|l| l.0).eq(needle.iter().copied()) {
            found.push(part[0].1..part[part.len() - 1].2);
            at += needle.len();
        } else {
            at += 1;
        }
    }
    found
}

pub fn nothing(title: &'static str, size: f32, below: String, t: &Theme) -> Div {
    div()
        .flex_1()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .pb(px(60.))
        .child(face(Face::Calm, 96.))
        .child(heading(title, size).mt(px(24.)).text_color(t.ink))
        .child(
            text(below, 15.)
                .mt(px(6.))
                .w(px(290.))
                .text_center()
                .text_color(t.ink_2),
        )
}

#[cfg(test)]
mod tests {
    use super::matches;

    #[test]
    fn matches_ignore_case_and_keep_their_place() {
        assert_eq!(matches("Order the order", "ORDER"), [0..5, 10..15]);
        assert_eq!(matches("Schöne Grüße", "GRÜ").first(), Some(&(8..12)));
        // The lowercase form of this letter is longer than the letter.
        assert_eq!(matches("İstanbul order", "order").first(), Some(&(10..15)));
        assert!(matches("anything", " ").is_empty());
    }
}
