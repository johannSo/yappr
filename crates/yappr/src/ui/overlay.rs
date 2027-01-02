//! The small black pill at the bottom of the screen. It never takes the
//! keyboard, or the text would end up in it instead of where it belongs.

use super::{
    Live,
    dot_view::SmallDisplay,
    dots::Small,
    live_text::{self, LiveText},
    parts::{self, Fit, Look, button},
    theme::{TEXT, theme},
};
use gpui_kit::{
    layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions},
    prelude::*,
    *,
};
use yappr_core::{
    app::Do,
    live::Words,
    view::{Notice, Phase, View},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Content {
    dots: Option<Small>,
    line: Option<String>,
    /// Offers to try this one again.
    retry: Option<i64>,
    /// What is being said, instead of a line.
    words: Option<Words>,
}

/// What the overlay shows, if anything.
pub fn content(view: &View) -> Option<Content> {
    if !view.settings.dictation.overlay {
        return None;
    }
    let dots = match view.phase {
        Phase::Idle => None,
        Phase::Recording => Some(Small::Voice),
        Phase::Transcribing | Phase::Inserting => Some(Small::Writing),
    };
    // Someone who sees their words needs no other line, unless it went wrong.
    let calm = matches!(view.notice, None | Some(Notice::Using(_))) || dots == Some(Small::Voice);
    let words = view
        .live
        .clone()
        .filter(|w| view.settings.dictation.live_text && dots.is_some() && calm && !w.is_empty());
    if words.is_some() {
        return Some(Content {
            dots,
            line: None,
            retry: None,
            words,
        });
    }
    let (dots, line, retry) = match (&view.notice, dots) {
        (None, None) => return None,
        (None, Some(dots)) => (Some(dots), None, None),
        (Some(Notice::Using(other)), dots) => (
            Some(dots.unwrap_or(Small::Writing)),
            Some(match other {
                Some(name) => format!("Using {name}"),
                None => format!("Using this {}", view.noun()),
            }),
            None,
        ),
        // Someone who is speaking again has moved on.
        (Some(_), Some(Small::Voice)) => (Some(Small::Voice), None, None),
        (Some(Notice::Failed { entry, reason }), _) => (
            Some(Small::Failed),
            Some(reason.clone()),
            (*entry != 0).then_some(*entry),
        ),
        (Some(Notice::Copied), _) => (None, Some("Copied instead".into()), None),
        (Some(Notice::OnClipboard), _) => (None, Some("Copied".into()), None),
        (Some(Notice::Microphone), _) => {
            (Some(Small::Failed), Some("Mic disconnected".into()), None)
        }
        // The text is where it belongs, so this is no failure of the dictation.
        (Some(Notice::Plugin(trouble, more)), _) => (None, Some(trouble.tell(*more)), None),
    };
    Some(Content {
        dots,
        line,
        retry,
        words: None,
    })
}

/// Opens the window when there is something to show and closes it after.
/// That way it also appears on the screen that is being used.
#[derive(Default)]
pub struct Holder {
    window: Option<WindowHandle<Overlay>>,
    opening: Option<Task<()>>,
    impossible: bool,
}

impl Holder {
    pub fn update(&mut self, content: Option<Content>, live: &Entity<Live>, cx: &mut App) {
        let Some(content) = content else {
            if let Some(window) = self.window.take() {
                let _ = window.update(cx, |_, window, _| window.remove_window());
            }
            return;
        };
        if let Some(window) = &self.window {
            let result = window.update(cx, |overlay, _, cx| overlay.show(content.clone(), cx));
            if result.is_ok() {
                return;
            }
        }
        if self.impossible || self.opening.is_some() {
            return;
        }
        let opened = open(content, live, cx);
        self.opening = Some(cx.spawn(async move |cx| {
            let opened = opened.await;
            cx.update(|cx| {
                if opened.is_err() {
                    // Problems are told in another way then.
                    let live = cx.global::<super::Running>().live.clone();
                    live.read(cx).core.act(Do::NoPill);
                }
                cx.global_mut::<super::Running>().overlay.opened(opened);
                // Things may have moved on in the meantime.
                super::changed(cx);
            });
        }));
    }

    fn opened(&mut self, opened: anyhow::Result<WindowHandle<Overlay>>) {
        self.opening = None;
        match opened {
            Ok(window) => self.window = Some(window),
            Err(e) => {
                self.impossible = true;
                log::warn!(
                    "this desktop can't show the overlay; dictating works without it: {e:#}"
                );
            }
        }
    }
}

/// The window has room for live text from the start and only draws the pill.
const WIDTH: f32 = 640.;
const DOT: f32 = 5.;
const HEIGHT: f32 = 48.;
/// With live text.
const TALL: f32 = live_text::HEIGHT + 2. * 14.;
/// Left free beside it on small screens.
const BESIDE: f32 = 24.;

/// As wide as the smallest screen allows, because nobody knows on which one
/// it will appear.
fn width(cx: &App) -> f32 {
    let screens = cx.displays();
    let widths = screens.iter().map(|d| f32::from(d.bounds().size.width));
    widths
        .filter(|w| *w > 0.)
        .map(|w| w - 2. * BESIDE)
        .fold(WIDTH, f32::min)
        .max(200.)
}

fn open(
    content: Content,
    live: &Entity<Live>,
    cx: &mut App,
) -> Task<anyhow::Result<WindowHandle<Overlay>>> {
    let options = WindowOptions {
        titlebar: None,
        focus: false,
        show: true,
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: point(px(0.), px(0.)),
            size: size(px(width(cx)), px(TALL)),
        })),
        app_id: Some("yappr-overlay".into()),
        window_background: WindowBackgroundAppearance::Transparent,
        kind: WindowKind::LayerShell(LayerShellOptions {
            namespace: "yappr".into(),
            layer: Layer::Overlay,
            anchor: Anchor::BOTTOM,
            margin: Some((px(0.), px(0.), px(24.), px(0.))),
            keyboard_interactivity: KeyboardInteractivity::None,
            ..Default::default()
        }),
        ..Default::default()
    };
    let live = live.clone();
    cx.open_window(options, move |_, cx| {
        cx.new(|cx| {
            let levels = live.read(cx).core.levels.clone();
            let state = content.dots.unwrap_or(Small::Failed);
            Overlay {
                dots: cx.new(|cx| SmallDisplay::new(state, true, DOT, levels, cx)),
                content,
                live,
                text: LiveText::default(),
            }
        })
    })
}

pub struct Overlay {
    content: Content,
    dots: Entity<SmallDisplay>,
    live: Entity<Live>,
    text: LiveText,
}

impl Overlay {
    fn show(&mut self, content: Content, cx: &mut Context<Self>) {
        if let Some(state) = content.dots {
            self.dots.update(cx, |dots, cx| dots.show(state, cx));
        }
        if self.content != content {
            if content.words.is_none() {
                self.text.begin_again();
            }
            self.content = content;
            cx.notify();
        }
    }
}

/// Between the edge and the dots, and between the dots and the words.
const EDGE: f32 = 20.;
const GAP: f32 = 14.;

impl Render for Overlay {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let retry = self.content.retry.map(|entry| {
            button("retry", Look::Pill, Fit::Small, &t)
                .child(parts::label("Retry"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.live.read(cx).core.act(Do::RetryAndInsert { entry });
                }))
        });
        let can_click = retry.is_some();
        let words = self.content.words.as_ref().map(|words| {
            let dots = SmallDisplay::width(DOT);
            let room = f32::from(window.viewport_size().width) - 2. * EDGE - GAP - dots;
            self.text.render(words, px(room), &t, window)
        });
        div().size_full().flex().justify_center().items_end().child(
            div()
                .relative()
                .flex()
                .max_w_full()
                .items_center()
                .gap(px(GAP))
                .h(px(if words.is_some() { TALL } else { HEIGHT }))
                .px(px(EDGE))
                .rounded(px(HEIGHT / 2.))
                .bg(t.pill)
                .text_color(t.on_pill)
                .font_family(TEXT)
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(15.))
                .line_height(relative(1.))
                .whitespace_nowrap()
                // Clicks go to whatever is below, except on a button.
                .child(
                    canvas(
                        move |bounds, window, _| {
                            let region = [bounds];
                            let region = if can_click { &region[..] } else { &[] };
                            window.set_input_region(Some(region));
                        },
                        |_, (), _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
                .children(
                    self.content
                        .dots
                        .map(|_| div().flex_none().child(self.dots.clone())),
                )
                // Someone may have given a computer a long name.
                .children(
                    self.content
                        .line
                        .clone()
                        .map(|l| div().min_w_0().truncate().child(l)),
                )
                .children(words)
                .children(retry.map(|b| div().flex_none().mr(px(-13.)).child(b))),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Content, Small, content, live_text::about};
    use yappr_core::{
        live::Words,
        net::identity::about_this_computer,
        settings::Settings,
        view::{Notice, Phase, View},
    };

    fn speaking() -> View {
        View {
            settings: Settings::default(),
            about: about_this_computer(),
            phase: Phase::Recording,
            notice: None,
            installed: Vec::new(),
            downloads: Vec::new(),
            machine: None,
            remotes: Vec::new(),
            clients: Vec::new(),
            sharing_problem: None,
            history: 0,
            retrying: Default::default(),
            file: None,
            keys: Default::default(),
            show: 0,
            tried: None,
            live: Some(words()),
            autostart: false,
            old_app: false,
            gnome: None,
            clean_up: Default::default(),
            plugins: Default::default(),
            updates: Default::default(),
            handy: Default::default(),
            quitting: false,
            restarting: false,
        }
    }

    fn words() -> Words {
        Words::new("Ask not", "Ask not what")
    }

    fn just(dots: Small) -> Option<Content> {
        Some(Content {
            dots: Some(dots),
            line: None,
            retry: None,
            words: None,
        })
    }

    #[test]
    fn words_stay_until_the_text_is_there() {
        let mut view = speaking();
        for (phase, dots) in [
            (Phase::Recording, Small::Voice),
            (Phase::Transcribing, Small::Writing),
            (Phase::Inserting, Small::Writing),
        ] {
            view.phase = phase;
            let shown = content(&view).unwrap();
            assert_eq!(shown.dots, Some(dots));
            assert_eq!(shown.words, Some(words()));
        }
        view.phase = Phase::Idle;
        assert_eq!(content(&view), None);
    }

    #[test]
    fn without_words_the_pill_is_as_ever() {
        let mut view = speaking();
        view.live = Some(Words::default());
        assert_eq!(content(&view), just(Small::Voice));
        view.live = None;
        assert_eq!(content(&view), just(Small::Voice));
        view.live = Some(words());
        view.settings.dictation.live_text = false;
        assert_eq!(content(&view), just(Small::Voice));
        view.settings.dictation.live_text = true;
        view.settings.dictation.overlay = false;
        assert_eq!(content(&view), None);
    }

    #[test]
    fn what_went_wrong_is_more_important_than_words() {
        let mut view = speaking();
        view.phase = Phase::Transcribing;
        view.notice = Some(Notice::Microphone);
        let shown = content(&view).unwrap();
        assert_eq!(shown.words, None);
        assert_eq!(shown.line.as_deref(), Some("Mic disconnected"));
        // But words say more than which computer writes them.
        view.notice = Some(Notice::Using(None));
        assert_eq!(content(&view).unwrap().words, Some(words()));
        view.live = None;
        let line = content(&view).unwrap().line.unwrap();
        assert!(line.starts_with("Using this"), "{line}");
    }

    #[test]
    fn the_settings_say_which_models_can_do_it() {
        let mut view = speaking();
        assert!(about(&view).contains("Only with models that say “live text”"));
        view.settings.model = Some("whisper-tiny.en".into());
        view.installed = vec!["whisper-tiny.en".into(), "moonshine-streaming-tiny".into()];
        assert!(about(&view).contains("Only with models"));
        view.settings.model = Some("moonshine-streaming-tiny".into());
        assert_eq!(
            about(&view),
            "The words appear in the bubble while you speak"
        );
    }
}
