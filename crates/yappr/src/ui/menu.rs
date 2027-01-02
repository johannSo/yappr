//! Menus, dialogs and toasts. There is at most one of each, so the window
//! simply keeps them.

use super::{
    main_window::Main,
    parts::{self, Fit, Icon, Look, bold, button, field, heading, icon, text},
    theme::{DISPLAY, Theme, theme},
};
use component::input::{Input, InputState};
use gpui_kit::{prelude::*, *};
use std::{rc::Rc, time::Duration};

actions!(yappr, [Up, Down, Choose, Close, Next, Previous]);

pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("up", Up, Some("Menu")),
        KeyBinding::new("down", Down, Some("Menu")),
        KeyBinding::new("enter", Choose, Some("Menu")),
        KeyBinding::new("escape", Close, Some("Yappr")),
        KeyBinding::new("tab", Next, Some("Yappr")),
        KeyBinding::new("shift-tab", Previous, Some("Yappr")),
    ]);
}

pub type Act = Rc<dyn Fn(&mut Main, &mut Window, &mut Context<Main>)>;

pub fn act(f: impl Fn(&mut Main, &mut Window, &mut Context<Main>) + 'static) -> Act {
    Rc::new(f)
}

#[derive(Clone)]
pub struct Item {
    pub label: SharedString,
    pub note: SharedString,
    pub icon: Option<Icon>,
    pub chosen: bool,
    pub danger: bool,
    /// Can't be chosen, only seen.
    pub off: bool,
    pub act: Act,
}

impl Item {
    pub fn new(
        label: impl Into<SharedString>,
        f: impl Fn(&mut Main, &mut Window, &mut Context<Main>) + 'static,
    ) -> Self {
        Self {
            label: label.into(),
            note: SharedString::default(),
            icon: None,
            chosen: false,
            danger: false,
            off: false,
            act: act(f),
        }
    }

    pub fn note(mut self, note: impl Into<SharedString>) -> Self {
        self.note = note.into();
        self
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn chosen(mut self, chosen: bool) -> Self {
        self.chosen = chosen;
        self
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    pub fn off(mut self, off: bool) -> Self {
        self.off = off;
        self
    }
}

/// Where a menu opens.
#[derive(Clone, Copy)]
pub enum Place {
    /// Below what opened it, or above if there's no room.
    Below(Bounds<Pixels>),
    Above(Bounds<Pixels>),
    Pointer(Point<Pixels>),
}

pub struct Menu {
    pub title: Option<SharedString>,
    pub items: Vec<Item>,
    pub width: f32,
    pub place: Place,
    /// Makes the menu searchable.
    pub search: Option<Entity<InputState>>,
    /// Stays open after choosing something.
    pub stays: bool,
    /// Nothing to choose, only to read.
    pub only_shows: bool,
    pub at: Option<usize>,
    pub focus: FocusHandle,
    pub before: Option<FocusHandle>,
    pub scroll: ScrollHandle,
}

impl Menu {
    fn visible(&self, cx: &App) -> Vec<usize> {
        let search = self
            .search
            .as_ref()
            .map(|s| s.read(cx).value().trim().to_lowercase())
            .unwrap_or_default();
        self.items
            .iter()
            .enumerate()
            .filter(|(_, i)| {
                search.is_empty()
                    || i.label.to_lowercase().contains(&search)
                    || i.note.to_lowercase().contains(&search)
            })
            .map(|(n, _)| n)
            .collect()
    }

    fn step(&mut self, by: isize, cx: &App) {
        let visible: Vec<usize> = self
            .visible(cx)
            .into_iter()
            .filter(|n| !self.items[*n].off)
            .collect();
        if visible.is_empty() || self.only_shows {
            return;
        }
        let now = self.at.and_then(|at| visible.iter().position(|n| *n == at));
        let next = match now {
            None if by > 0 => 0,
            None => visible.len() - 1,
            Some(now) => (now as isize + by).rem_euclid(visible.len() as isize) as usize,
        };
        self.at = Some(visible[next]);
        let all = self.visible(cx);
        if let Some(row) = all.iter().position(|n| *n == visible[next]) {
            self.scroll.scroll_to_item(row);
        }
    }
}

pub struct Choice {
    pub label: &'static str,
    pub look: Look,
    pub act: Act,
}

pub struct Dialog {
    pub title: SharedString,
    pub body: SharedString,
    pub width: f32,
    /// Between the words and the buttons.
    pub more: Option<fn(&Theme) -> AnyElement>,
    pub choices: Vec<Choice>,
    pub focus: FocusHandle,
    pub before: Option<FocusHandle>,
}

pub struct Toast {
    pub words: SharedString,
    pub button: Option<(&'static str, Act)>,
    pub _leaves: Task<()>,
}

impl Main {
    pub fn open_menu(
        &mut self,
        place: Place,
        width: f32,
        title: Option<SharedString>,
        items: Vec<Item>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focus = cx.focus_handle();
        self.menu = Some(Menu {
            title,
            at: items.iter().position(|i| i.chosen),
            items,
            width,
            place,
            search: None,
            stays: false,
            only_shows: false,
            focus: focus.clone(),
            before: window.focused(cx),
            scroll: ScrollHandle::new(),
        });
        window.focus(&focus, cx);
        cx.notify();
    }

    pub fn make_searchable(
        &mut self,
        hint: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        input.update(cx, |input, cx| input.focus(window, cx));
        cx.observe(&input, |_, _, cx| cx.notify()).detach();
        if let Some(menu) = &mut self.menu {
            menu.search = Some(input);
        }
    }

    pub fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(menu) = self.menu.take() {
            if let Some(before) = menu.before {
                window.focus(&before, cx);
            }
            cx.notify();
        }
    }

    fn choose(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = &self.menu else { return };
        let item = menu.items[index].clone();
        if item.off || menu.only_shows {
            return;
        }
        if menu.stays {
            if let Some(item) = self.menu.as_mut().and_then(|m| m.items.get_mut(index)) {
                item.chosen = !item.chosen;
            }
        } else {
            self.close_menu(window, cx);
        }
        (item.act)(self, window, cx);
        cx.notify();
    }

    pub fn ask(
        &mut self,
        title: impl Into<SharedString>,
        body: impl Into<SharedString>,
        width: f32,
        choices: Vec<Choice>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focus = cx.focus_handle();
        self.dialog = Some(Dialog {
            title: title.into(),
            body: body.into(),
            width,
            more: None,
            choices,
            focus: focus.clone(),
            before: window.focused(cx),
        });
        window.focus(&focus, cx);
        cx.notify();
    }

    pub fn close_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dialog) = self.dialog.take() {
            if let Some(before) = dialog.before {
                window.focus(&before, cx);
            }
            cx.notify();
        }
    }

    pub fn toast(
        &mut self,
        words: impl Into<SharedString>,
        button: Option<(&'static str, Act)>,
        cx: &mut Context<Self>,
    ) {
        // Long enough to reach the button.
        let time = Duration::from_secs(if button.is_some() { 6 } else { 2 });
        let leaves = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(time).await;
            let _ = this.update(cx, |this, cx| {
                this.toast = None;
                cx.notify();
            });
        });
        self.toast = Some(Toast {
            words: words.into(),
            button,
            _leaves: leaves,
        });
        cx.notify();
    }

    /// Tab stays inside a menu or a dialog for as long as it's open.
    pub fn tab(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(menu) = &mut self.menu {
            menu.step(if forward { 1 } else { -1 }, cx);
            cx.notify();
            return;
        }
        let step = |window: &mut Window, cx: &mut Context<Self>| {
            if forward {
                window.focus_next(cx);
            } else {
                window.focus_prev(cx);
            }
        };
        step(window, cx);
        if let Some(dialog) = &self.dialog {
            // At most once around everything there is.
            for _ in 0..200 {
                if dialog.focus.contains_focused(window, cx) && !dialog.focus.is_focused(window) {
                    break;
                }
                step(window, cx);
            }
        }
    }

    pub fn close(&mut self, _: &Close, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.is_some() {
            self.close_menu(window, cx);
        } else if self.dialog.is_some() {
            self.close_dialog(window, cx);
        } else {
            self.go_back(window, cx);
        }
    }

    pub fn render_menu(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let menu = self.menu.as_ref()?;
        let t = theme(cx);
        let visible = menu.visible(cx);
        let keys = window.last_input_was_keyboard();
        let limit = (window.viewport_size().height - px(32.)).min(px(346.));
        let rows = visible
            .iter()
            .map(|n| self.render_item(*n, menu, keys, &t, cx))
            .collect::<Vec<_>>();
        let search = menu.search.as_ref().map(|input| {
            field(&t)
                .flex_none()
                .mb(px(4.))
                .child(Input::new(input).appearance(false).cleanable(false))
        });
        let list = div()
            .id("menu-list")
            .role(Role::Menu)
            .flex()
            .flex_col()
            .gap(px(2.))
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&menu.scroll)
            .children(rows);
        let body = div()
            .id("menu")
            .key_context("Menu")
            .track_focus(&menu.focus)
            .on_action(cx.listener(|this, _: &Up, _, cx| {
                let Some(mut menu) = this.menu.take() else {
                    return;
                };
                menu.step(-1, cx);
                this.menu = Some(menu);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &Down, _, cx| {
                let Some(mut menu) = this.menu.take() else {
                    return;
                };
                menu.step(1, cx);
                this.menu = Some(menu);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &Choose, window, cx| {
                let Some(menu) = &this.menu else { return };
                let visible = menu.visible(cx);
                // After a search the first match is meant.
                let at = menu
                    .at
                    .filter(|at| visible.contains(at))
                    .or(visible.first().copied());
                if let Some(at) = at {
                    this.choose(at, window, cx);
                }
            }))
            .on_mouse_down_out(cx.listener(|this, _, window, cx| this.close_menu(window, cx)))
            .occlude()
            .flex()
            .flex_col()
            .w(px(menu.width))
            .max_h(limit)
            .p(px(8.))
            .rounded(px(24.))
            .bg(t.float)
            .children(menu.title.clone().map(|title| {
                bold(title, 13.)
                    .px(px(16.))
                    .pt(px(8.))
                    .pb(px(8.))
                    .text_color(t.ink_2)
            }))
            .children(search)
            .child(list);
        let spot = match menu.place {
            Place::Below(b) => anchored()
                .anchor(gpui_kit::Anchor::TopRight)
                .position(point(b.right(), b.bottom() + px(6.))),
            Place::Above(b) => anchored()
                .anchor(gpui_kit::Anchor::BottomLeft)
                .position(point(b.left(), b.top() - px(6.))),
            Place::Pointer(p) => anchored().anchor(gpui_kit::Anchor::TopLeft).position(p),
        };
        Some(deferred(spot.snap_to_window_with_margin(px(12.)).child(body)).with_priority(1))
    }

    fn render_item(
        &self,
        n: usize,
        menu: &Menu,
        keys: bool,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let item = &menu.items[n];
        let here = menu.at == Some(n) && !menu.only_shows;
        let (ink, note, below, hover) = if item.chosen {
            (t.canvas, t.canvas, t.ink, t.ink)
        } else if item.danger {
            // Red is hard to read on the usual ones.
            (t.danger, t.ink_2, t.panel, t.panel)
        } else {
            (t.ink, t.ink_2, t.selected, t.hover)
        };
        let ring = t.accent_ink;
        div()
            .id(("item", n))
            .role(Role::MenuItem)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(14.))
            .h(px(42.))
            .px(px(14.))
            .rounded_full()
            .border_2()
            .border_color(transparent_black())
            .when(here || item.chosen, |s| s.bg(below))
            .when(here && keys, |s| s.border_color(ring))
            .when(!item.chosen && !item.off && !menu.only_shows, |s| {
                s.cursor_pointer().hover(move |s| s.bg(hover))
            })
            .when(item.off, |s| s.opacity(0.45))
            .children(item.icon.map(|i| {
                icon(i, 20.).text_color(if item.danger || item.chosen {
                    ink
                } else {
                    t.ink_2
                })
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(DISPLAY)
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(px(16.))
                    .text_color(ink)
                    .child(item.label.clone()),
            )
            .children(
                (!item.note.is_empty()).then(|| text(item.note.clone(), 13.).text_color(note)),
            )
            .on_click(cx.listener(move |this, _, window, cx| this.choose(n, window, cx)))
    }

    pub fn render_dialog(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let dialog = self.dialog.as_ref()?;
        let t = theme(cx);
        let choices = dialog.choices.iter().enumerate().map(|(n, choice)| {
            let act = choice.act.clone();
            button(("choice", n), choice.look, Fit::Large, &t)
                .child(parts::label(choice.label))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.close_dialog(window, cx);
                    act(this, window, cx);
                }))
        });
        let choices: Vec<_> = choices.collect();
        let card = div()
            .id("dialog")
            .role(Role::AlertDialog)
            .aria_label(dialog.title.clone())
            .track_focus(&dialog.focus)
            .tab_group()
            .on_mouse_down_out(cx.listener(|this, _, window, cx| this.close_dialog(window, cx)))
            .flex()
            .flex_col()
            .w(px(dialog.width))
            .p(px(30.))
            .rounded(px(32.))
            .bg(t.raised)
            .child(heading(dialog.title.clone(), 26.).text_color(t.ink))
            .child(
                text(dialog.body.clone(), 15.)
                    .mt(px(8.))
                    .line_height(px(23.))
                    .text_color(t.ink_2),
            )
            .children(dialog.more.map(|more| more(&t)))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .mt(px(24.))
                    .children(choices),
            );
        let scrim = div()
            .id("scrim")
            .occlude()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(t.canvas.opacity(0.72))
            .child(card);
        Some(deferred(div().absolute().inset_0().child(scrim)).with_priority(2))
    }

    pub fn render_toast(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let toast = self.toast.as_ref()?;
        let t = theme(cx);
        let button = toast.button.clone().map(|(label, act)| {
            button("toast-button", Look::Pill, Fit::Small, &t)
                .child(parts::label(label))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.toast = None;
                    act(this, window, cx);
                    cx.notify();
                }))
        });
        let has_button = button.is_some();
        let pill = div()
            .id("toast")
            .occlude()
            .role(Role::Status)
            .flex()
            .items_center()
            .gap(px(18.))
            .h(px(52.))
            .pl(px(24.))
            .pr(px(if has_button { 9. } else { 24. }))
            .rounded_full()
            .bg(t.pill)
            .text_color(t.on_pill)
            .child(bold(toast.words.clone(), 15.))
            .children(button);
        Some(
            deferred(
                div()
                    .absolute()
                    .bottom(px(28.))
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .child(pill),
            )
            .with_priority(3),
        )
    }
}
