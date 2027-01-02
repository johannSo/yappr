//! The small black pill at the bottom of the screen. It never takes the
//! keyboard, or the text would end up in it instead of where it belongs.

use super::{
    Live,
    dot_view::SmallDisplay,
    dots::Small,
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
    view::{Notice, Phase, View},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Content {
    dots: Option<Small>,
    line: Option<String>,
    /// Offers to try this one again.
    retry: Option<i64>,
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
    };
    Some(Content { dots, line, retry })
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

const WIDTH: f32 = 420.;
const HEIGHT: f32 = 48.;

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
            size: size(px(WIDTH), px(HEIGHT)),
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
                dots: cx.new(|cx| SmallDisplay::new(state, true, 5., levels, cx)),
                content,
                live,
            }
        })
    })
}

pub struct Overlay {
    content: Content,
    dots: Entity<SmallDisplay>,
    live: Entity<Live>,
}

impl Overlay {
    fn show(&mut self, content: Content, cx: &mut Context<Self>) {
        if let Some(state) = content.dots {
            self.dots.update(cx, |dots, cx| dots.show(state, cx));
        }
        if self.content != content {
            self.content = content;
            cx.notify();
        }
    }
}

impl Render for Overlay {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let retry = self.content.retry.map(|entry| {
            button("retry", Look::Pill, Fit::Small, &t)
                .child(parts::label("Retry"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.live.read(cx).core.act(Do::RetryAndInsert { entry });
                }))
        });
        div().size_full().flex().justify_center().child(
            div()
                .relative()
                .flex()
                .max_w_full()
                .items_center()
                .gap(px(14.))
                .h(px(HEIGHT))
                .px(px(20.))
                .rounded_full()
                .bg(t.pill)
                .text_color(t.on_pill)
                .font_family(TEXT)
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(15.))
                .line_height(relative(1.))
                .whitespace_nowrap()
                // Clicks beside the pill go to whatever is below.
                .child(
                    canvas(
                        |bounds, window, _| window.set_input_region(Some(&[bounds])),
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
                .children(retry.map(|b| div().flex_none().mr(px(-13.)).child(b))),
        )
    }
}
