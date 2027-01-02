//! The pieces every page is made of.

use super::theme::{DISPLAY, ICONS, TEXT, Theme};
use gpui_kit::{prelude::*, *};
use yappr_core::grading::Grade;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Mic,
    History,
    Models,
    Computer,
    Laptop,
    Settings,
    Power,
    Forward,
    Down,
    Up,
    Copy,
    More,
    Play,
    Stop,
    Delete,
    Download,
    Check,
    Clock,
    Devices,
    Touch,
    Retry,
    MicOff,
    Hold,
    Phone,
    Vocabulary,
    File,
    Close,
    /// Between what is heard and what is written.
    Becomes,
}

impl Icon {
    fn glyph(self) -> &'static str {
        match self {
            Self::Mic => "\u{e31d}",
            Self::History => "\u{e8b3}",
            Self::Models => "\u{f720}",
            Self::Computer => "\u{ef5b}",
            Self::Laptop => "\u{e31e}",
            Self::Settings => "\u{e429}",
            Self::Power => "\u{f8c7}",
            Self::Forward => "\u{e5cc}",
            Self::Down => "\u{e313}",
            // Drawn, see [`up`].
            Self::Up => "",
            Self::Copy => "\u{e14d}",
            Self::More => "\u{e5d3}",
            Self::Play => "\u{e037}",
            Self::Stop => "\u{e047}",
            Self::Delete => "\u{e92e}",
            Self::Download => "\u{f090}",
            Self::Check => "\u{e668}",
            Self::Clock => "\u{efd6}",
            Self::Devices => "\u{e326}",
            Self::Touch => "\u{e913}",
            Self::MicOff => "\u{e02b}",
            Self::Hold => "\u{f38a}",
            Self::Retry => "\u{e042}",
            Self::Phone => "\u{e7ba}",
            Self::Vocabulary => "\u{f539}",
            Self::File => "\u{e26c}",
            Self::Close => "\u{e5cd}",
            Self::Becomes => "\u{e5c8}",
        }
    }

    pub fn for_kind(kind: yappr_core::net::protocol::Kind) -> Self {
        match kind {
            yappr_core::net::protocol::Kind::Laptop => Self::Laptop,
            yappr_core::net::protocol::Kind::Phone => Self::Phone,
            yappr_core::net::protocol::Kind::Computer => Self::Computer,
        }
    }
}

/// `Icon::Down` upside down. The font doesn't have it.
fn up(size: f32) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let at = |x: f32, y: f32| bounds.origin + point(px(x * size), px(y * size));
            let mut path = PathBuilder::stroke(px(size * 0.095));
            path.move_to(at(0.285, 0.61));
            path.line_to(at(0.5, 0.395));
            path.line_to(at(0.715, 0.61));
            if let Ok(path) = path.build() {
                window.paint_path(path, window.text_style().color);
            }
        },
    )
    .size_full()
}

pub fn icon(icon: Icon, size: f32) -> Div {
    if icon == Icon::Up {
        return div().flex_none().size(px(size)).child(up(size));
    }
    div()
        .flex_none()
        .size(px(size))
        .font_family(ICONS)
        .font_weight(FontWeight::NORMAL)
        .text_size(px(size))
        .line_height(px(size))
        .child(icon.glyph())
}

pub fn heading(text: impl Into<SharedString>, size: f32) -> Div {
    div()
        .font_family(DISPLAY)
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(size))
        .line_height(relative(1.2))
        .child(text.into())
}

pub fn text(text: impl Into<SharedString>, size: f32) -> Div {
    div()
        .font_family(TEXT)
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(size))
        .line_height(relative(1.45))
        .child(text.into())
}

pub fn bold(words: impl Into<SharedString>, size: f32) -> Div {
    text(words, size).font_weight(FontWeight::BOLD)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// The one thing to do here.
    Main,
    Soft,
    Danger,
    /// Only text.
    Plain,
    /// On the overlay and on toasts.
    Pill,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    Huge,
    /// 42 pixels high.
    Large,
    /// 34 pixels high, inside rows.
    Small,
}

/// The ring that shows where the keyboard is. It takes no space of its own,
/// so nothing moves when it appears.
pub fn with_ring(element: Stateful<Div>, t: &Theme) -> Stateful<Div> {
    let ring = t.accent_ink;
    element
        .border_2()
        .border_color(transparent_black())
        .tab_index(0)
        .focus_visible(move |s| s.border_color(ring))
}

/// Shrinks slightly when pressed. That sets its margins, so space around it
/// has to come from its parent.
pub fn button(id: impl Into<ElementId>, look: Look, fit: Fit, t: &Theme) -> Stateful<Div> {
    let (height, side, letters, gap) = match fit {
        Fit::Huge => (56., 26., 16., 10.),
        Fit::Large => (42., 16., 16., 8.),
        Fit::Small => (34., 12., 15., 7.),
    };
    let (background, ink, over) = match look {
        Look::Main => (t.ink, t.canvas, t.ink.opacity(0.88)),
        Look::Soft => (t.selected, t.ink, t.line_strong),
        Look::Danger => (t.danger_soft, t.danger, t.danger_soft.opacity(1.6)),
        Look::Pill => (t.on_pill_soft, t.on_pill, t.on_pill_soft.opacity(1.8)),
        Look::Plain => (transparent_black(), t.ink_2, t.hover),
    };
    with_ring(div().id(id), t)
        .role(Role::Button)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(px(gap))
        .h(px(height))
        .px(px(side))
        .rounded_full()
        .bg(background)
        .text_color(ink)
        .font_family(DISPLAY)
        .font_weight(FontWeight::MEDIUM)
        .text_size(px(letters))
        .line_height(relative(1.))
        .whitespace_nowrap()
        .cursor_pointer()
        .hover(move |s| s.bg(over))
        .active(move |s| s.h(px(height - 2.)).my(px(1.)).mx(px(1.)).px(px(side - 1.)))
}

/// The words on a control. Unlike other text, screen readers find them and
/// read them out as its name.
pub fn label(words: impl Into<SharedString>) -> Text {
    let words = words.into();
    Text::new(ElementId::Name(words.clone()), words)
}

/// The details are in the log and in `yappr status`.
pub const CANT_SHARE: &str = "Another program is in the way. Restart this computer and try again";

pub const NO_NETWORK: &str = "Connect this computer to your network, then a code shows up here";

/// A button that can't be used right now.
pub fn faded(button: Stateful<Div>, fade: bool) -> Stateful<Div> {
    if fade {
        button.opacity(0.45).cursor_default()
    } else {
        button
    }
}

/// A round button with only an icon.
pub fn icon_button(
    id: impl Into<ElementId>,
    which: Icon,
    name: impl Into<SharedString>,
    t: &Theme,
) -> Stateful<Div> {
    let over = t.selected;
    with_ring(div().id(id), t)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(34.))
        .rounded_full()
        .text_color(t.ink_2)
        .cursor_pointer()
        .role(Role::Button)
        .aria_label(name)
        .hover(move |s| s.bg(over))
        .active(|s| s.size(px(32.)).m(px(1.)))
        .child(icon(which, 20.))
}

pub fn toggle(
    id: impl Into<ElementId>,
    on: bool,
    name: impl Into<SharedString>,
    t: &Theme,
) -> Stateful<Div> {
    with_ring(div().id(id), t)
        .role(Role::Switch)
        .aria_toggled(if on { Toggled::True } else { Toggled::False })
        .aria_label(name)
        .flex()
        .flex_none()
        .items_center()
        .w(px(50.))
        .h(px(30.))
        .px(px(2.))
        .when(on, |s| s.justify_end())
        .rounded_full()
        .bg(if on { t.live } else { t.line_strong })
        .cursor_pointer()
        .child(div().size(px(22.)).rounded_full().bg(t.knob(on)))
}

pub fn tag(words: &'static str, ink: Hsla, soft: Hsla) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .h(px(22.))
        .px(px(10.))
        .rounded_full()
        .bg(soft)
        .text_color(ink)
        .font_family(DISPLAY)
        .font_weight(FontWeight::MEDIUM)
        .text_size(px(12.))
        .line_height(relative(1.))
        .child(words)
}

/// How good a model is in a language: "A+", or a dash or question mark.
pub fn grade_chip(grade: Grade, narrow: bool, t: &Theme) -> Div {
    let (back, ink) = t.grade(grade.letter());
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .w(px(if narrow { 28. } else { 34. }))
        .h(px(22.))
        .rounded(px(8.))
        .bg(back)
        .text_color(ink)
        .font_family(DISPLAY)
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(14.))
        .line_height(relative(1.))
        .child(grade.label())
}

/// A row with a title, a line below it and something on the right.
pub fn row(t: &Theme) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(12.))
        .min_h(px(58.))
        .pl(px(20.))
        .pr(px(18.))
        .py(px(9.))
        .rounded(px(24.))
        .bg(t.raised)
}

pub fn two_lines(title: impl IntoElement, below: impl Into<SharedString>, t: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .font_family(TEXT)
                .font_weight(FontWeight::EXTRA_BOLD)
                .text_size(px(15.))
                .line_height(px(20.))
                .child(title),
        )
        .child(text(below, 13.).line_height(px(18.)).text_color(t.ink_2))
}

pub fn section(title: impl Into<SharedString>, note: Option<SharedString>, t: &Theme) -> Div {
    div()
        .flex()
        .flex_none()
        .items_end()
        .gap(px(10.))
        .h(px(36.))
        .pb(px(7.))
        .px(px(20.))
        .child(
            heading(title, 17.)
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.ink),
        )
        .children(note.map(|n| text(n, 13.).line_height(px(20.)).text_color(t.ink_3)))
}

/// The dark round thing around inputs.
pub fn field(t: &Theme) -> Div {
    div()
        .flex()
        .items_center()
        .h(px(42.))
        // The input inside adds the other ten.
        .px(px(8.))
        .rounded_full()
        .bg(t.field)
        .border_2()
        .border_color(transparent_black())
        .font_family(TEXT)
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(14.))
        .text_color(t.ink)
}

/// Looks like an input and opens a menu.
pub fn dropdown(
    id: impl Into<ElementId>,
    words: impl Into<SharedString>,
    in_row: bool,
    t: &Theme,
) -> Stateful<Div> {
    let words = words.into();
    with_ring(div().id(id), t)
        .role(Role::ComboBox)
        .aria_label(words.clone())
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .h(px(42.))
        .pl(px(18.))
        .pr(px(14.))
        .rounded_full()
        .bg(if in_row { t.field_in_row() } else { t.field })
        .cursor_pointer()
        .child(text(words, 14.).truncate().text_color(t.ink))
        .child(icon(Icon::Down, 20.).text_color(t.ink_2))
}

pub fn progress(percent: u32, width: Option<f32>, height: f32, back: Hsla, t: &Theme) -> Div {
    let edge = if height > 20. { 4. } else { 2. };
    let inside = height - 2. * edge;
    let bar = div()
        .flex_none()
        .h(px(height))
        .p(px(edge))
        .rounded_full()
        .bg(back)
        .child(
            div()
                .h(px(inside))
                .min_w(px(inside))
                .w(relative(percent.min(100) as f32 / 100.))
                .rounded_full()
                .bg(t.accent),
        );
    match width {
        Some(width) => bar.w(px(width)),
        None => bar.w_full(),
    }
}

pub fn dot(colour: Hsla) -> Div {
    div().flex_none().size(px(10.)).rounded_full().bg(colour)
}

pub enum Face {
    Logo,
    Calm,
    Upset,
}

pub fn face(which: Face, size: f32) -> Img {
    let path = match which {
        Face::Logo => "logo/yappr.svg",
        Face::Calm => "logo/face-calm.svg",
        Face::Upset => "logo/face-upset.svg",
    };
    img(path).flex_none().size(px(size))
}

/// The files the interface shows, all built in.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<std::borrow::Cow<'static, [u8]>>> {
        let bytes: &'static [u8] = match path {
            "logo/yappr.svg" => include_bytes!("../../../../assets/logo/yappr.svg"),
            "logo/face-calm.svg" => include_bytes!("../../../../assets/logo/face-calm.svg"),
            "logo/face-upset.svg" => include_bytes!("../../../../assets/logo/face-upset.svg"),
            _ => return Ok(None),
        };
        Ok(Some(bytes.into()))
    }

    fn list(&self, _: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

/// A few choices next to each other, one of them picked.
pub fn segments<const N: usize>(
    id: &'static str,
    names: [&'static str; N],
    picked: usize,
    in_row: bool,
    t: &Theme,
    pick: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> Div {
    let pick = std::rc::Rc::new(pick);
    let hover = t.ink;
    let choices = names.into_iter().enumerate().map(|(n, name)| {
        let pick = pick.clone();
        let on = n == picked;
        with_ring(div().id((id, n)), t)
            .role(Role::RadioButton)
            .aria_label(name)
            .aria_selected(on)
            .flex()
            .items_center()
            .h(px(34.))
            .px(px(14.))
            .rounded_full()
            .cursor_pointer()
            .font_family(DISPLAY)
            .font_weight(FontWeight::MEDIUM)
            .text_size(px(15.))
            .line_height(relative(1.))
            .when(on, |s| s.bg(t.ink).text_color(t.canvas))
            .when(!on, |s| {
                s.text_color(t.ink_2).hover(move |s| s.text_color(hover))
            })
            .child(name)
            .on_click(move |_, window, cx| pick(n, window, cx))
    });
    div()
        .flex()
        .flex_none()
        .items_center()
        .h(px(42.))
        .p(px(4.))
        .gap(px(2.))
        .rounded_full()
        .bg(if in_row { t.field_in_row() } else { t.field })
        .children(choices.collect::<Vec<_>>())
}
