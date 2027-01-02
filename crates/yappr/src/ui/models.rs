//! Which speech models are where, and getting more of them.

use super::{
    grades::grades,
    main_window::Main,
    menu::{Choice, Item, act},
    parts::{self, Fit, Icon, Look, button, field, icon, icon_button, text},
    theme::Theme,
};
use component::input::{Input, InputEvent, InputState};
use gpui_kit::{prelude::*, *};
use std::collections::HashSet;
use yappr_core::{
    app::Do,
    catalog::{Model, catalog, size},
    languages,
    net::protocol::{Download, DownloadProblem, Manage},
    order::Who,
    recommend::{most_accurate, recommend},
    view::{Remote, model_name},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filter {
    All,
    Small,
    Accurate,
}

pub struct ModelsPage {
    search: Entity<InputState>,
    filter: Filter,
    focused: bool,
}

/// What counts as a small model.
const SMALL: u64 = 550_000_000;

/// Room for the buttons of a row, so that the grades of all rows line up.
const BUTTONS: f32 = 126.;

/// Where a model is or should go. `None` is this computer.
pub type Where = Option<String>;

impl ModelsPage {
    pub fn new(window: &mut Window, cx: &mut Context<Main>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Name or language"));
        cx.subscribe(&search, |this: &mut Main, _, event, cx| {
            match event {
                InputEvent::Focus => this.models.focused = true,
                InputEvent::Blur => this.models.focused = false,
                _ => {}
            }
            cx.notify();
        })
        .detach();
        Self {
            search,
            filter: Filter::All,
            focused: false,
        }
    }
}

/// "100 languages, 886 MB", and whether words appear while someone speaks.
pub fn facts(model: &Model) -> String {
    let languages = match model.languages.as_slice() {
        [one] => languages::name(one),
        _ => format!("{} languages", model.language_count()),
    };
    let live = if model.capabilities.streaming {
        ", live text"
    } else {
        ""
    };
    format!("{languages}, {}{live}", size(model.file().size))
}

/// A model's name, which takes a second line rather than run into the grades.
pub fn name_line(name: impl Into<SharedString>) -> Div {
    div().min_w_0().child(name.into())
}

/// "CC-BY-NC-4.0"
fn licence_name(licence: &str) -> String {
    licence.to_uppercase()
}

/// Why a download stopped, and what helps.
pub fn explain_download(problem: DownloadProblem, on: &str) -> String {
    match problem {
        DownloadProblem::DiskFull => {
            format!("Not enough space on {on}. Delete a model and try again")
        }
        DownloadProblem::Connection => {
            "The internet connection was lost. Try again to continue".into()
        }
        DownloadProblem::Failed => "The download didn’t work. Try again".into(),
    }
}

impl Main {
    fn remote(&self, id: &str) -> Option<&Remote> {
        self.view.remotes.iter().find(|r| r.id == id)
    }

    fn place_name(&self, place: &Where) -> String {
        match place {
            Some(id) => self
                .remote(id)
                .map_or_else(|| "it".into(), |r| r.about.name.clone()),
            None => format!("this {}", self.view.noun()),
        }
    }

    pub fn manage(&self, place: &Where, what: Manage) {
        let act = match (place, what) {
            (Some(id), what) => Do::Manage {
                computer: id.clone(),
                what,
            },
            // The first model is used right away.
            (None, Manage::Download { model }) => Do::Download {
                take: !self.view.works_alone(),
                model,
            },
            (None, Manage::StopDownload { model }) => Do::StopDownload { model },
            (None, Manage::Use { model }) => Do::Use { model },
            (None, Manage::Delete { model }) => Do::Delete { model },
            (
                None,
                Manage::Teach { .. }
                | Manage::Unteach { .. }
                | Manage::Update { .. }
                | Manage::Unknown,
            ) => return,
        };
        self.core.act(act);
    }

    /// Every download, with where it goes.
    fn all_downloads(&self) -> Vec<(Where, Download)> {
        let here = self.view.downloads.iter().map(|d| (None, d.clone()));
        let there = self.view.remotes.iter().filter(|r| r.is_connected());
        let there = there.flat_map(|r| {
            r.status
                .downloads
                .iter()
                .map(|d| (Some(r.id.clone()), d.clone()))
        });
        // The detector comes along with a model that needs it.
        here.chain(there)
            .filter(|(_, d)| catalog().speech_models().any(|m| m.id == d.model))
            .collect()
    }

    pub fn render_models(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let v = self.view.clone();
        let mut body = div().flex().flex_col();
        for remote in v.remotes.iter().filter(|r| r.is_connected()) {
            let place = Some(remote.id.clone());
            let mut models = remote.status.models.clone();
            models.sort_by_key(|m| (remote.status.model.as_ref() != Some(m), model_name(m)));
            let rows: Vec<_> = models
                .iter()
                .map(|m| {
                    self.installed_row(
                        m,
                        &place,
                        remote.status.model.as_ref() == Some(m),
                        true,
                        t,
                        cx,
                    )
                })
                .collect();
            if !rows.is_empty() {
                body = body
                    .child(parts::section(format!("On {}", remote.about.name), None, t))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .pb(px(14.))
                            .children(rows),
                    );
            }
        }
        if !v.installed.is_empty() {
            let mut models = v.installed.clone();
            models.sort_by_key(|m| (v.settings.model.as_ref() != Some(m), model_name(m)));
            // With another computer at work, this one is only the reserve.
            let reserve = v.chosen();
            let rows: Vec<_> = models
                .iter()
                .map(|m| {
                    self.installed_row(
                        m,
                        &None,
                        v.settings.model.as_ref() == Some(m),
                        reserve.is_none(),
                        t,
                        cx,
                    )
                })
                .collect();
            let at = v.order().iter().position(|w| *w == Who::Here);
            let note = reserve.zip(at).map(|(first, at)| match at {
                1 => format!("Used when {} can’t", first.about.name),
                _ => "Used when the others can’t".into(),
            });
            body = body
                .child(parts::section(
                    format!("On this {}", v.noun()),
                    note.map(Into::into),
                    t,
                ))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .pb(px(14.))
                        .children(rows),
                );
        }
        let main = cx.entity();
        let filter = parts::segments(
            "filter",
            ["All", "Small", "Most accurate"],
            self.models.filter as usize,
            false,
            t,
            move |n, _, cx| {
                main.update(cx, |this, cx| {
                    this.models.filter = [Filter::All, Filter::Small, Filter::Accurate][n];
                    cx.notify();
                });
            },
        );
        let focused = self.models.focused;
        let offered = self.offered(cx);
        let none = offered.is_empty();
        let rows: Vec<_> = offered
            .into_iter()
            .map(|m| self.offer_row(m, t, cx))
            .collect();
        body = body
            .child(parts::section("Download", None, t))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .pb(px(10.))
                    .child(
                        field(t)
                            .flex_1()
                            .when(focused, |s| s.border_color(t.accent_ink))
                            .child(Input::new(&self.models.search).appearance(false)),
                    )
                    .child(filter),
            )
            .child(div().flex().flex_col().gap(px(6.)).children(rows))
            .when(none, |s| {
                s.child(
                    text("No model matches. Try the English name of a language.", 15.)
                        .px(px(20.))
                        .py(px(12.))
                        .text_color(t.ink_2),
                )
            });
        let mut title = self.title("Models", t, cx);
        if !v.settings.languages.is_empty() {
            title = title.child(self.grades_button(Fit::Small, t, cx));
        }
        self.scrolling(title, body)
    }

    fn installed_row(
        &self,
        id: &str,
        place: &Where,
        used: bool,
        show_used: bool,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let known = catalog().get(id);
        let name = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .min_w_0()
            .child(name_line(model_name(id)))
            .when(used && show_used, |s| {
                s.child(parts::tag("in use", t.live, t.live_soft))
            });
        let key = format!("{}-{id}", place.as_deref().unwrap_or(""));
        let use_it = (!used).then(|| {
            let (place, id) = (place.clone(), id.to_owned());
            button(
                SharedString::from(format!("use-{key}")),
                Look::Soft,
                Fit::Small,
                t,
            )
            .child(parts::label("Use"))
            .on_click(cx.listener(move |this, _, _, _| {
                this.manage(&place, Manage::Use { model: id.clone() })
            }))
        });
        let delete = (!(used && show_used)).then(|| {
            let (place, id) = (place.clone(), id.to_owned());
            icon_button(
                SharedString::from(format!("delete-{key}")),
                Icon::Delete,
                "Delete",
                t,
            )
            .on_click(
                cx.listener(move |this, _, window, cx| this.ask_to_delete(&place, &id, window, cx)),
            )
        });
        parts::row(t)
            .pr(px(14.))
            .child(parts::two_lines(
                name,
                known.map_or_else(String::new, facts),
                t,
            ))
            .children(grades(&key, known, &self.view.settings.languages, t))
            .child(self.row_end().children(use_it).children(delete))
    }

    /// Where a row's buttons go.
    fn row_end(&self) -> Div {
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_end()
            .gap(px(12.))
            .when(!self.view.settings.languages.is_empty(), |s| {
                s.min_w(px(BUTTONS))
            })
    }

    fn ask_to_delete(
        &mut self,
        place: &Where,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = model_name(id);
        let freed = catalog()
            .get(id)
            .map_or_else(|| "space".into(), |m| size(m.file().size));
        let on = self.place_name(place);
        let (place, id) = (place.clone(), id.to_owned());
        let deleted = format!("{name} deleted");
        let choices = vec![
            Choice {
                label: "Cancel",
                look: Look::Plain,
                act: act(|_, _, _| {}),
            },
            Choice {
                label: "Delete",
                look: Look::Danger,
                act: act(move |this, _, cx| {
                    this.manage(&place, Manage::Delete { model: id.clone() });
                    this.toast(deleted.clone(), None, cx);
                }),
            },
        ];
        self.ask(
            format!("Delete {name}?"),
            format!("This frees {freed} on {on}. You can download it again later."),
            440.,
            choices,
            window,
            cx,
        );
    }

    /// What can still be downloaded, best first.
    fn offered(&self, cx: &App) -> Vec<&'static Model> {
        let v = &self.view;
        let search = self.models.search.read(cx).value().trim().to_owned();
        let spoken = &v.settings.languages;
        let everywhere = |id: &String| {
            v.installed.contains(id)
                && v.remotes
                    .iter()
                    .filter(|r| r.is_connected())
                    .all(|r| r.status.models.contains(id))
        };
        let mut models: Vec<&'static Model> = match self.models.filter {
            Filter::Accurate => most_accurate(catalog(), spoken),
            _ => catalog().speech_models().collect(),
        };
        if self.models.filter == Filter::Small {
            models.retain(|m| m.file().size <= SMALL);
        }
        models.retain(|m| !everywhere(&m.id) && (search.is_empty() || m.matches(&search)));
        let running: HashSet<String> = self
            .all_downloads()
            .into_iter()
            .map(|(_, d)| d.model)
            .collect();
        if self.models.filter == Filter::Accurate {
            models.sort_by_key(|m| !running.contains(&m.id));
        } else {
            models.sort_by_key(|m| (!running.contains(&m.id), !m.curated));
        }
        models
    }

    fn offer_row(
        &self,
        model: &'static Model,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = model.id.as_str();
        let all = self.all_downloads();
        let running = all
            .iter()
            .find(|(_, d)| d.model == id && d.problem.is_none());
        let failed = all.iter().find_map(|(place, d)| {
            (d.model == id)
                .then_some(())
                .and(d.problem)
                .map(|p| (place, p))
        });
        let mut below = facts(model);
        if let Some((place, _)) = running.filter(|_| !self.view.remotes.is_empty()) {
            below = format!("{below}, on its way to {}", self.place_name(place));
        }
        let lines = match (running, failed) {
            (None, Some((place, problem))) => {
                let words = explain_download(problem, &self.place_name(place));
                parts::two_lines(name_line(model.name.clone()), "", t).child(
                    text(words, 13.)
                        .mt(px(-18.))
                        .line_height(px(18.))
                        .text_color(t.danger),
                )
            }
            _ => parts::two_lines(name_line(model.name.clone()), below, t),
        };
        // In a small window the progress gets shorter before the name does.
        let row = parts::row(t)
            .pr(px(14.))
            .child(lines.min_w(px(190.)))
            .children(grades(
                &format!("offer-{id}"),
                Some(model),
                &self.view.settings.languages,
                t,
            ));
        if let Some((place, download)) = running {
            let place = place.clone();
            return row
                .child(div().w(px(180.)).min_w(px(48.)).child(parts::progress(
                    download.percent(),
                    None,
                    12.,
                    t.field_in_row(),
                    t,
                )))
                .child(
                    text(format!("{}%", download.percent()), 13.)
                        .flex_none()
                        .w(px(36.))
                        .text_right()
                        .text_color(t.ink_2),
                )
                .child(
                    button(
                        SharedString::from(format!("stop-{id}")),
                        Look::Soft,
                        Fit::Small,
                        t,
                    )
                    .child(parts::label("Cancel"))
                    .on_click(cx.listener(move |this, _, _, _| {
                        this.manage(
                            &place,
                            Manage::StopDownload {
                                model: model.id.clone(),
                            },
                        );
                    })),
                );
        }
        let spot = SharedString::from(format!("download-{id}"));
        row.child(
            self.row_end().child(
                button(spot.clone(), Look::Soft, Fit::Small, t)
                    .relative()
                    .child(self.spots.mark(spot.clone()))
                    .child(icon(Icon::Download, 18.))
                    .child(parts::label(if failed.is_some() {
                        "Try again"
                    } else {
                        "Download"
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if model.non_commercial() {
                            this.warn_about_licence(model, spot.clone(), window, cx);
                        } else {
                            this.choose_place(model, &spot, window, cx);
                        }
                    })),
            ),
        )
    }

    /// Asks where to, if there is more than one computer.
    fn choose_place(
        &mut self,
        model: &'static Model,
        spot: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let v = self.view.clone();
        let mut items: Vec<Item> = v
            .remotes
            .iter()
            .filter(|r| r.is_connected())
            .map(|r| {
                let id = r.id.clone();
                let there = r.status.models.contains(&model.id);
                Item::new(r.about.name.clone(), move |this, _, cx| {
                    this.start_download(model, Some(id.clone()), cx)
                })
                .icon(Icon::for_kind(r.about.kind))
                .note(if there { "has it" } else { "" })
                .off(there)
            })
            .collect();
        if items.is_empty() {
            self.start_download(model, None, cx);
            return;
        }
        let there = v.installed.contains(&model.id);
        items.push(
            Item::new(format!("This {}", v.noun()), move |this, _, cx| {
                this.start_download(model, None, cx)
            })
            .icon(Icon::for_kind(v.about.kind))
            .note(if there { "has it" } else { "" })
            .off(there),
        );
        let place = self.spots.below(spot);
        self.open_menu(place, 220., Some("Download to".into()), items, window, cx);
    }

    fn start_download(&mut self, model: &'static Model, place: Where, cx: &mut Context<Self>) {
        self.manage(
            &place,
            Manage::Download {
                model: model.id.clone(),
            },
        );
        let stop = act(move |this, _, _| {
            this.manage(
                &place,
                Manage::StopDownload {
                    model: model.id.clone(),
                },
            );
        });
        self.toast("Download started", Some(("Cancel", stop)), cx);
    }

    fn warn_about_licence(
        &mut self,
        model: &'static Model,
        spot: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The closest thing without the limit: from the same family if
        // possible, else what suits this computer.
        let free = |m: &&'static Model| !m.non_commercial() && m.curated;
        let related = catalog()
            .speech_models()
            .filter(free)
            .filter(|m| m.name.starts_with(&model.name) || m.family == model.family)
            .max_by_key(|m| m.name.starts_with(&model.name));
        let related = related.or_else(|| {
            let machine = self.view.machine.as_ref()?;
            recommend(catalog(), machine, &self.view.settings.languages).map(|r| r.model)
        });
        let instead =
            related.map_or_else(String::new, |m| format!(" {} has no such limit.", m.name));
        let choices = vec![
            Choice {
                label: "Cancel",
                look: Look::Plain,
                act: act(|_, _, _| {}),
            },
            Choice {
                label: "Download anyway",
                look: Look::Soft,
                act: act(move |this, window, cx| this.choose_place(model, &spot, window, cx)),
            },
        ];
        self.ask(
            format!("{} isn’t for paid work", model.name),
            format!(
                "Its licence, {}, only allows non-commercial use.{instead}",
                licence_name(&model.license)
            ),
            460.,
            choices,
            window,
            cx,
        );
    }
}
