//! The window: the sidebar and whichever page is open.

use super::{
    Live,
    dot_view::{Display, SmallDisplay},
    dots::{Scene, Small},
    file::drop_here,
    history::HistoryPage,
    inserting::Inserting,
    menu::{Dialog, Item, Menu, Next, Place, Previous, Toast},
    models::ModelsPage,
    output::OutputPage,
    parts::{self, Icon, bold, face, icon},
    picker::Picker,
    setup::Setup,
    theme::{DISPLAY, TEXT, Theme, theme},
    vocabulary::VocabularyPage,
};
use component::{
    Root,
    input::{InputEvent, InputState},
};
use gpui_kit::{prelude::*, *};
use std::{cell::RefCell, collections::HashMap, rc::Rc, sync::Arc, time::Duration};
use yappr_core::{
    app::{App as Core, Do},
    net::client::Link,
    order::Who,
    player::Player,
    recorder::Device,
    settings::{Press, Settings},
    shortcuts::Omarchy,
    view::{Phase, View},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Dictation,
    File,
    History,
    Vocabulary,
    Models,
    Computers,
    Settings,
    Output,
    Shortcuts,
    Plugins,
    About,
    Licences,
}

impl Page {
    fn parent(self) -> Self {
        match self {
            Self::File => Self::Dictation,
            Self::Output | Self::Shortcuts | Self::Plugins | Self::About => Self::Settings,
            Self::Licences => Self::About,
            page => page,
        }
    }

    fn top(self) -> Self {
        let parent = self.parent();
        if parent == self { self } else { parent.top() }
    }
}

/// Where buttons ended up on the screen, for opening menus next to them.
#[derive(Clone, Default)]
pub struct Spots(Rc<RefCell<HashMap<SharedString, Bounds<Pixels>>>>);

impl Spots {
    /// Put this into a relatively positioned element to remember its place.
    pub fn mark(&self, name: impl Into<SharedString>) -> Canvas<()> {
        let (spots, name) = (self.0.clone(), name.into());
        canvas(
            move |bounds, _, _| {
                spots.borrow_mut().insert(name, bounds);
            },
            |_, (), _, _| {},
        )
        .absolute()
        .inset_0()
    }

    pub fn below(&self, name: &str) -> Place {
        Place::Below(self.0.borrow().get(name).copied().unwrap_or_default())
    }

    pub fn above(&self, name: &str) -> Place {
        Place::Above(self.0.borrow().get(name).copied().unwrap_or_default())
    }
}

pub struct Main {
    pub core: Core,
    pub view: Arc<View>,
    pub page: Page,
    pub focus: FocusHandle,
    pub spots: Spots,
    pub menu: Option<Menu>,
    pub dialog: Option<Dialog>,
    pub picker: Option<Picker>,
    pub toast: Option<Toast>,
    pub big: Entity<Display>,
    pub writing: Entity<Display>,
    pub link: Entity<Display>,
    pub failed: Entity<Display>,
    pub meter: Entity<SmallDisplay>,
    pub player: Player,
    pub playing: Option<i64>,
    pub history: HistoryPage,
    pub vocabulary: VocabularyPage,
    pub models: ModelsPage,
    pub inserting: Inserting,
    pub output: OutputPage,
    /// The pairing code in Computers.
    pub code: Entity<InputState>,
    pub code_problem: Option<&'static str>,
    pub pairing: bool,
    pub setup: Option<Setup>,
    pub scroll: ScrollHandle,
    pub microphones: Vec<Device>,
    pub omarchy: Omarchy,
    listening: bool,
    /// Pairing codes count down.
    _clock: Task<()>,
}

pub fn open(live: &Entity<Live>, cx: &mut App) -> Task<anyhow::Result<WindowHandle<Root>>> {
    let first = !live.read(cx).view.settings.setup_done;
    let wanted = if first {
        size(px(960.), px(680.))
    } else {
        size(px(1280.), px(800.))
    };
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: point(px(0.), px(0.)),
            size: wanted,
        })),
        titlebar: Some(TitlebarOptions {
            title: Some("Yappr".into()),
            ..Default::default()
        }),
        app_id: Some("yappr".into()),
        window_min_size: Some(size(px(860.), px(600.))),
        ..Default::default()
    };
    let live = live.clone();
    cx.open_window(options, move |window, cx| {
        let main = cx.new(|cx| Main::new(&live, window, cx));
        window.focus(&main.read(cx).focus.clone(), cx);
        let closing = main.clone();
        window.on_window_should_close(cx, move |_, cx| {
            closing.update(cx, |main, cx| main.leave(cx));
            true
        });
        cx.new(|cx| Root::new(main, window, cx))
    })
}

impl Main {
    fn new(live: &Entity<Live>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (core, view) = {
            let live = live.read(cx);
            (live.core.clone(), live.view.clone())
        };
        let levels = core.levels.clone();
        cx.observe_in(live, window, |this, live, window, cx| {
            let before = std::mem::replace(&mut this.view, live.read(cx).view.clone());
            this.changed(&before, window, cx);
            cx.notify();
        })
        .detach();
        let code = cx.new(|cx| InputState::new(window, cx).placeholder("Paste the code"));
        cx.subscribe_in(&code, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } => this.pair(window, cx),
            InputEvent::Change => {
                this.code_problem = None;
                cx.notify();
            }
            _ => {}
        })
        .detach();
        let setup = (!view.settings.setup_done).then(|| Setup::new(&view, window, cx));
        let page = std::env::var("YAPPR_TEST_PAGE").map_or(Page::Dictation, |p| match p.as_str() {
            "file" => Page::File,
            "history" => Page::History,
            "vocabulary" => Page::Vocabulary,
            "models" => Page::Models,
            "computers" => Page::Computers,
            "settings" => Page::Settings,
            "output" => Page::Output,
            "shortcuts" => Page::Shortcuts,
            "plugins" => Page::Plugins,
            "about" => Page::About,
            "licences" => Page::Licences,
            _ => Page::Dictation,
        });
        let clock = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let ticked = this.update(cx, |this: &mut Self, cx| {
                    this.watch_gnome();
                    this.watch_plugins();
                    if this.setup.is_some() || this.page == Page::Computers {
                        cx.notify();
                    }
                });
                if ticked.is_err() {
                    return;
                }
            }
        });
        cx.spawn(async move |this, cx| {
            let looking = cx.background_executor().spawn(async { Omarchy::find() });
            let omarchy = looking.await;
            let _ = this.update(cx, |this, cx| {
                this.omarchy = omarchy;
                cx.notify();
            });
        })
        .detach();
        let mut this = Self {
            big: cx.new(|cx| Display::new(Scene::Idle, 16., levels.clone(), cx)),
            writing: cx.new(|cx| Display::new(Scene::Writing, 16., levels.clone(), cx)),
            link: cx.new(|cx| Display::new(Scene::Link, 6.65, levels.clone(), cx)),
            failed: cx.new(|cx| Display::new(Scene::Failed, 7., levels.clone(), cx)),
            meter: cx.new(|cx| SmallDisplay::new(Small::Voice, false, 5., levels, cx)),
            history: HistoryPage::new(window, cx),
            vocabulary: VocabularyPage::new(window, cx),
            models: ModelsPage::new(window, cx),
            inserting: Inserting::new(&view, window, cx),
            output: OutputPage::new(window, cx),
            core,
            view,
            page,
            focus: cx.focus_handle(),
            spots: Spots::default(),
            menu: None,
            dialog: None,
            picker: None,
            toast: None,
            player: Player::default(),
            playing: None,
            code,
            code_problem: None,
            pairing: false,
            setup,
            scroll: ScrollHandle::new(),
            microphones: Vec::new(),
            omarchy: Omarchy::default(),
            listening: false,
            _clock: clock,
        };
        this.load_history(cx);
        this.load_microphones(cx);
        this.listen(cx);
        this
    }

    /// The window is about to close.
    fn leave(&mut self, _: &mut Context<Self>) {
        self.player.stop();
        self.core.act(Do::Listen(false));
        self.core.act(Do::TryOut(false));
    }

    /// Something happened outside this window.
    fn changed(&mut self, before: &View, window: &mut Window, cx: &mut Context<Self>) {
        if before.history != self.view.history {
            self.load_history(cx);
        }
        let scene = match self.view.phase {
            Phase::Idle => Scene::Idle,
            Phase::Recording => Scene::Voice,
            Phase::Transcribing | Phase::Inserting => Scene::Writing,
        };
        self.big.update(cx, |big, cx| big.show(scene, cx));
        let up = self
            .view
            .partner()
            .is_none_or(|r| r.is_connected() || r.link == Link::Connecting);
        self.link.update(cx, |link, cx| {
            link.show(if up { Scene::Link } else { Scene::Failed }, cx)
        });
        self.file_changed(before.file.as_ref(), cx);
        self.refresh_update_bubble();
        self.setup_changed(before, window, cx);
    }

    pub fn change(&self, f: impl FnOnce(&mut Settings) + Send + 'static) {
        self.core.change(f);
    }

    /// Opens the microphone while something on the screen shows its level.
    pub fn listen(&mut self, cx: &mut Context<Self>) {
        let wanted = match &self.setup {
            Some(setup) => setup.wants_microphone(),
            None => self.page == Page::Settings,
        };
        if wanted != self.listening {
            self.listening = wanted;
            self.core.act(Do::Listen(wanted));
        }
        if wanted {
            self.load_microphones(cx);
            self.look_for_tools(cx);
        }
    }

    pub fn go(&mut self, page: Page, cx: &mut Context<Self>) {
        self.page = page;
        self.menu = None;
        self.scroll.set_offset(point(px(0.), px(0.)));
        self.listen(cx);
        self.watch_plugins();
        cx.notify();
    }

    pub fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.setup.is_some() {
            self.setup_back(window, cx);
        } else if self.page.parent() != self.page {
            self.go(self.page.parent(), cx);
        }
    }

    /// "Hold F8" or "Press F8".
    pub fn key_words(&self) -> String {
        let key = self.key();
        match self.view.press() {
            Press::Hold => format!("Hold {key}"),
            Press::Once => format!("Press {key}"),
        }
    }

    pub fn copy(&mut self, words: impl Into<String>, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(words.into()));
        self.toast("Copied", None, cx);
    }

    fn sidebar(&self, t: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let entries = [
            (Page::Dictation, Icon::Mic, "Dictation"),
            (Page::History, Icon::History, "History"),
            (Page::Vocabulary, Icon::Vocabulary, "Vocabulary"),
            (Page::Models, Icon::Models, "Models"),
            (Page::Computers, Icon::Computer, "Computers"),
            (Page::Settings, Icon::Settings, "Settings"),
        ];
        let entries = entries.map(|(page, symbol, name)| self.entry(page, symbol, name, t, cx));
        div()
            .flex()
            .flex_none()
            .flex_col()
            .w(px(232.))
            .h_full()
            .pt(px(20.))
            .pb(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .h(px(42.))
                    .mb(px(20.))
                    .pl(px(22.))
                    .child(face(parts::Face::Logo, 42.))
                    .child(parts::heading("Yappr", 24.).text_color(t.ink)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .tab_group()
                    .children(entries),
            )
            .child(div().flex_1())
            .children(self.status(t, cx))
            .children(self.update_widget(t, cx))
    }

    fn entry(
        &self,
        page: Page,
        symbol: Icon,
        name: &'static str,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let open = self.page.top() == page;
        let recording = page == Page::Dictation && self.view.phase == Phase::Recording;
        // The panel continues into the open entry, with small curves where
        // they meet.
        let curve = |above: bool| {
            let cut = div().size(px(14.)).bg(t.canvas);
            let cut = if above {
                cut.rounded_br(px(14.))
            } else {
                cut.rounded_tr(px(14.))
            };
            let corner = div()
                .absolute()
                .right_0()
                .size(px(14.))
                .bg(t.panel)
                .child(cut);
            if above {
                corner.top(px(-14.))
            } else {
                corner.bottom(px(-14.))
            }
        };
        let hover = t.hover;
        let shape = div()
            .absolute()
            .left(px(14.))
            .right_0()
            .top_0()
            .bottom_0()
            .when(open, |s| s.rounded_l(px(23.)).bg(t.panel));
        let ring = t.accent_ink;
        div()
            .relative()
            .h(px(46.))
            .child(shape)
            .when(open, |s| s.child(curve(true)).child(curve(false)))
            .child(
                div()
                    .id(name)
                    .tab_index(0)
                    .role(Role::Tab)
                    .aria_selected(open)
                    .absolute()
                    .left(px(14.))
                    .right(px(14.))
                    .top_0()
                    .bottom_0()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .pl(px(14.))
                    .rounded(px(23.))
                    .border_2()
                    .border_color(transparent_black())
                    .focus_visible(move |s| s.border_color(ring))
                    .cursor_pointer()
                    .text_color(if open { t.ink } else { t.ink_2 })
                    .when(!open, |s| s.hover(move |s| s.bg(hover)))
                    .child(icon(symbol, 22.))
                    .child(
                        div()
                            .font_family(DISPLAY)
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(17.))
                            .line_height(relative(1.))
                            .child(name),
                    )
                    .when(recording, |s| {
                        s.child(div().flex_1()).child(parts::dot(t.live).mr(px(6.)))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.go(page, cx))),
            )
    }

    /// The line at the bottom: who this computer works with right now.
    fn status(&self, t: &Theme, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let v = &self.view;
        let (colour, words) = if let Some(remote) = v.chosen() {
            let name = &remote.about.name;
            match remote.link {
                Link::Connected => (t.live, format!("{name} connected")),
                Link::Connecting => (t.ink_3, format!("Connecting to {name}")),
                Link::Off => (t.ring, format!("{name} is off")),
                Link::Refused(_) | Link::WrongCertificate => {
                    (t.danger, format!("Pair {name} again"))
                }
            }
        } else {
            let sharing: Vec<_> = v.clients.iter().filter(|c| c.connected).collect();
            match sharing.as_slice() {
                _ if v.sharing_problem.is_some() => (t.danger, "Sharing doesn’t work".to_owned()),
                [] if v.clients.is_empty() && v.remotes.is_empty() => return None,
                [] if v.settings.computers.share && !v.clients.is_empty() => {
                    (t.ink_3, "ready to share".to_owned())
                }
                [] if v.remotes.is_empty() => return None,
                [] => (t.live, format!("this {} transcribes", v.noun())),
                [one] => (t.live, format!("sharing with {}", one.about.name)),
                more => (t.live, format!("sharing with {} computers", more.len())),
            }
        };
        let ring = t.accent_ink;
        let hover = t.hover;
        Some(
            div()
                .id("status")
                .relative()
                .tab_index(0)
                .flex()
                .items_center()
                .gap(px(9.))
                .h(px(34.))
                .mx(px(14.))
                .px(px(12.))
                .rounded_full()
                .border_2()
                .border_color(transparent_black())
                .focus_visible(move |s| s.border_color(ring))
                .hover(move |s| s.bg(hover))
                .cursor_pointer()
                .child(self.spots.mark("status"))
                .child(parts::dot(colour))
                .child(bold(words, 13.).truncate().text_color(t.ink_2))
                .on_click(cx.listener(|this, _, window, cx| {
                    let place = this.spots.above("status");
                    this.open_transcribe_on(place, window, cx);
                })),
        )
    }

    pub fn open_transcribe_on(
        &mut self,
        place: Place,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let v = self.view.clone();
        let order = v.order();
        let mut items: Vec<Item> = v
            .remotes
            .iter()
            .map(|r| {
                let who = Who::Computer(r.id.clone());
                let chosen = order.first() == Some(&who);
                Item::new(r.about.name.clone(), move |this, _, _| {
                    this.put_first(who.clone());
                })
                .icon(Icon::for_kind(r.about.kind))
                .chosen(chosen)
            })
            .collect();
        items.push(
            Item::new(format!("This {}", v.noun()), |this, _, _| {
                this.put_first(Who::Here);
            })
            .icon(Icon::for_kind(v.about.kind))
            .chosen(order.first() == Some(&Who::Here)),
        );
        self.open_menu(place, 250., Some("Transcribe on".into()), items, window, cx);
    }

    /// The title of a page. On pages below another one its first part leads
    /// back.
    pub fn title(&self, words: impl Into<SharedString>, t: &Theme, cx: &mut Context<Self>) -> Div {
        let bar = div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(74.))
            .pl(px(20.))
            .pr(px(6.))
            .gap(px(8.));
        let parent = self.page.parent();
        let bar = if parent == self.page {
            bar
        } else {
            let name = match parent {
                Page::Dictation => "Dictation",
                Page::Settings => "Settings",
                _ => "About",
            };
            let over = t.ink;
            bar.child(
                parts::with_ring(div().id("back"), t)
                    .rounded(px(10.))
                    .cursor_pointer()
                    .hover(move |s| s.text_color(over))
                    .text_color(t.ink_3)
                    .child(parts::heading(name, 26.).font_weight(FontWeight::MEDIUM))
                    .on_click(cx.listener(move |this, _, _, cx| this.go(parent, cx))),
            )
            .child(icon(Icon::Forward, 24.).text_color(t.ink_3))
        };
        bar.child(
            parts::heading(words, 26.)
                .min_w_0()
                .truncate()
                .text_color(t.ink),
        )
        .child(div().flex_1())
    }

    /// A page that scrolls when it's longer than the window.
    pub fn scrolling(&self, bar: impl IntoElement, body: impl IntoElement) -> AnyElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(bar)
            .child(
                div()
                    .id("page")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(div().flex().flex_col().pb(px(24.)).child(body)),
            )
            .into_any_element()
    }
}

impl Render for Main {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let content = if self.setup.is_some() {
            self.render_setup(&t, window, cx)
        } else {
            let page = match self.page {
                Page::Dictation => self.render_dictation(&t, cx),
                Page::File => self.render_file(&t, cx),
                Page::History => self.render_history(&t, cx),
                Page::Vocabulary => self.render_vocabulary(&t, cx),
                Page::Models => self.render_models(&t, cx),
                Page::Computers => self.render_computers(&t, window, cx),
                Page::Settings => self.render_settings(&t, cx),
                Page::Output => self.render_output(&t, cx),
                Page::Shortcuts => self.render_shortcuts(&t, cx),
                Page::Plugins => self.render_plugins(&t, cx),
                Page::About => self.render_about(&t, cx),
                Page::Licences => self.render_licences(&t, cx),
            };
            div()
                .size_full()
                .flex()
                .child(self.sidebar(&t, cx))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .pt(px(12.))
                        .pr(px(12.))
                        .pb(px(12.))
                        .child(
                            div()
                                .size_full()
                                .overflow_hidden()
                                .px(px(14.))
                                .rounded(px(32.))
                                .bg(t.panel)
                                .child(page),
                        ),
                )
                .into_any_element()
        };
        div()
            .id("yappr")
            .key_context("Yappr")
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::close))
            .on_action(cx.listener(|this, _: &Next, window, cx| this.tab(true, window, cx)))
            .on_action(cx.listener(|this, _: &Previous, window, cx| this.tab(false, window, cx)))
            .relative()
            .size_full()
            .bg(if self.setup.is_some() {
                t.panel
            } else {
                t.canvas
            })
            .text_color(t.ink)
            .font_family(TEXT)
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(15.))
            .child(content)
            .when(self.setup.is_none(), |s| {
                s.on_drop(cx.listener(|this, files: &ExternalPaths, _, cx| {
                    this.open_files(files.paths(), cx)
                }))
                .child(drop_here(&t))
            })
            .children(self.render_menu(window, cx))
            .children(self.render_dialog(cx))
            .children(self.render_picker(window, cx))
            .children(self.render_toast(cx))
    }
}
