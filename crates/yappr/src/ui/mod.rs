//! Everything that can be seen. This is the only place that knows GPUI, and
//! it only reads the app's current view and sends it wishes.

mod clean_up;
mod computers;
mod dictation;
mod dot_view;
mod file;
mod gnome;
mod grades;
mod handy;
mod history;
mod inserting;
mod live_text;
mod main_window;
mod menu;
mod models;
mod order;
mod output;
mod overlay;
mod parts;
mod picker;
mod plugins;
mod qr;
mod settings;
mod setup;
mod theme;
mod updates;
mod vocabulary;

use crate::session;
use futures::{StreamExt, channel::mpsc};
use gpui_kit::*;
use std::{
    ffi::OsString,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use yappr_core::{
    app::{App as Core, Do},
    insert::Environment,
    view::View,
};
use yappr_dots as dots;

/// What the app looks like right now, for every window.
pub struct Live {
    pub core: Core,
    pub view: Arc<View>,
}

struct Running {
    live: Entity<Live>,
    overlay: overlay::Holder,
    window: Option<WindowHandle<component::Root>>,
    opening: Option<Task<()>>,
    /// Requests for the window that were already answered.
    shown: u64,
}

impl Global for Running {}

pub struct End {
    /// `false` if it ended for another reason than quitting, such as the
    /// desktop going away.
    pub wanted: bool,
    /// The window was open until then.
    pub with_window: bool,
}

/// Runs until the app quits.
pub fn run(core: Core, window: bool) -> End {
    let with_window = Arc::new(AtomicBool::new(false));
    let was_open = with_window.clone();
    let (tx, mut changes) = mpsc::unbounded();
    core.watch(move || {
        let _ = tx.unbounded_send(());
    });
    let done = core.clone();
    platform::linux(WindowingModes::WAYLAND | WindowingModes::HEADLESS)
        .with_quit_mode(QuitMode::Explicit)
        .with_windowing(WindowingRequest::Headless)
        .with_assets(parts::Assets)
        .run(move |cx| {
            component::init(cx);
            if let Err(e) = cx
                .text_system()
                .add_fonts(theme::FONTS.map(Into::into).to_vec())
            {
                log::error!("the fonts can't be used: {e:#}");
            }
            let view = core.view();
            theme::start(view.settings.theme, cx);
            menu::init(cx);
            let shown = view.show;
            let live = cx.new(|_| Live { core, view });
            cx.set_global(Running {
                live: live.clone(),
                overlay: overlay::Holder::default(),
                window: None,
                opening: None,
                shown: if window { shown.wrapping_sub(1) } else { shown },
            });
            cx.spawn(async move |cx| {
                while changes.next().await.is_some() {
                    // One look is enough for any number of changes.
                    while changes.try_recv().is_ok() {}
                    cx.update(|cx| {
                        live.update(cx, |live, cx| {
                            live.view = live.core.view();
                            cx.notify();
                        });
                        theme::choose(live.read(cx).view.settings.theme, cx);
                        let open = cx.global::<Running>().window;
                        let open = open.is_some_and(|w| w.update(cx, |_, _, _| ()).is_ok());
                        with_window.store(open, Ordering::Relaxed);
                        changed(cx);
                    });
                }
            })
            .detach();
            cx.spawn(async move |cx| connect(cx).await).detach();
        });
    End {
        wanted: done.view().quitting,
        with_window: was_open.load(Ordering::Relaxed),
    }
}

/// Waits for a desktop to appear and moves in.
async fn connect(cx: &mut AsyncApp) {
    let mut waiting = false;
    loop {
        let found = cx
            .background_executor()
            .spawn(async { session::find() })
            .await;
        if let Some(environment) = found {
            let request = WindowingRequest::Windowed(graphical(&environment));
            let switching = cx.update(|cx| cx.request_windowing(request));
            match switching.await {
                Ok(()) => {
                    log::info!("connected to the desktop");
                    cx.update(|cx| {
                        let core = cx.global::<Running>().live.read(cx).core.clone();
                        core.act(Do::Desktop(environment));
                        changed(cx);
                        core.act(Do::Ready);
                    });
                    return;
                }
                Err(e) => log::debug!("the desktop isn't ready: {e:#}"),
            }
        }
        if !waiting {
            waiting = true;
            log::info!("there is no desktop yet; sharing works, and the rest starts with it");
            cx.update(|cx| {
                let live = cx.global::<Running>().live.clone();
                live.read(cx).core.act(Do::Ready);
            });
        }
        cx.background_executor().timer(Duration::from_secs(2)).await;
    }
}

fn graphical(environment: &Environment) -> GraphicalEnvironment {
    let get = |name: &str| {
        environment
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| OsString::from(v))
    };
    GraphicalEnvironment {
        wayland_display: get("WAYLAND_DISPLAY"),
        x11_display: None,
        xdg_runtime_dir: get("XDG_RUNTIME_DIR"),
        current_desktop: get("XDG_CURRENT_DESKTOP"),
        activation_token: None,
    }
}

/// Opens and closes windows to match the view.
fn changed(cx: &mut App) {
    let live = cx.global::<Running>().live.clone();
    let view = live.read(cx).view.clone();
    if view.quitting {
        cx.quit();
        return;
    }
    if cx.graphical_environment().is_none() {
        return;
    }
    let content = overlay::content(&view);
    let mut holder = std::mem::take(&mut cx.global_mut::<Running>().overlay);
    holder.update(content, &live, cx);
    cx.global_mut::<Running>().overlay = holder;

    if cx.global::<Running>().shown != view.show {
        cx.global_mut::<Running>().shown = view.show;
        let open = cx.global::<Running>().window;
        let raised = open.is_some_and(|w| {
            w.update(cx, |_, window, _| window.activate_window())
                .is_ok()
        });
        if !raised && cx.global::<Running>().opening.is_none() {
            let opened = main_window::open(&live, cx);
            let opening = cx.spawn(async move |cx| {
                let opened = opened.await;
                if let Err(e) = &opened {
                    log::error!("the window can't be opened: {e:#}");
                }
                cx.update(|cx| {
                    let running = cx.global_mut::<Running>();
                    running.window = opened.ok();
                    running.opening = None;
                });
            });
            cx.global_mut::<Running>().opening = Some(opening);
        }
    }
}
