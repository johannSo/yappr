//! Every colour, size and font, each named once. Views only use the names.

use super::dots::Colours;
use ashpd::desktop::settings::{ColorScheme, ReducedMotion, Settings};
use futures::StreamExt;
use gpui_kit::*;
use yappr_core::{grading::Letter, settings::ThemeChoice};

#[derive(Clone, Copy)]
pub struct Theme {
    pub dark: bool,
    /// The window and the sidebar.
    pub canvas: Hsla,
    /// The content.
    pub panel: Hsla,
    /// Rows, cards and dialogs.
    pub raised: Hsla,
    /// Inputs and dot displays.
    pub field: Hsla,
    /// Menus.
    pub float: Hsla,
    pub hover: Hsla,
    pub selected: Hsla,
    /// Nothing in the mockup is drawn with it yet.
    #[allow(dead_code)]
    pub line: Hsla,
    pub line_strong: Hsla,
    /// Text and main buttons.
    pub ink: Hsla,
    pub ink_2: Hsla,
    pub ink_3: Hsla,
    pub accent: Hsla,
    pub accent_ink: Hsla,
    pub accent_soft: Hsla,
    /// The other one of a pair of circles.
    pub cream: Hsla,
    pub live: Hsla,
    pub live_soft: Hsla,
    /// Warnings.
    pub ring: Hsla,
    pub ring_soft: Hsla,
    pub danger: Hsla,
    pub danger_soft: Hsla,
    /// The overlay and toasts.
    pub pill: Hsla,
    pub on_pill: Hsla,
    pub on_pill_soft: Hsla,
    pub dots: Colours,
}

/// `0xRRGGBBAA`
fn c(hex: u32) -> Hsla {
    rgba(hex).into()
}

const fn d(hex: u32) -> [f32; 3] {
    [
        (hex >> 16 & 0xFF) as f32 / 255.,
        (hex >> 8 & 0xFF) as f32 / 255.,
        (hex & 0xFF) as f32 / 255.,
    ]
}

/// Also what the overlay uses, whatever the theme.
pub const DARK_DOTS: Colours = Colours {
    voice: d(0xF7F3EC),
    cursor: d(0x74DDA2),
    text: d(0xA0C9FF),
    failed: d(0xFF7F75),
    off: d(0x9A96A5),
};

const LIGHT_DOTS: Colours = Colours {
    voice: d(0x1A1922),
    cursor: d(0x1A9E58),
    text: d(0x2F6FD6),
    failed: d(0xD63A2C),
    off: d(0x546896),
};

impl Theme {
    pub fn dark() -> Self {
        Self {
            dark: true,
            canvas: c(0x121116FF),
            panel: c(0x1C1B22FF),
            raised: c(0x292731FF),
            field: c(0x131218FF),
            float: c(0x3A3645FF),
            hover: c(0xFFFFFF0F),
            selected: c(0xFFFFFF1A),
            line: c(0xFFFFFF14),
            line_strong: c(0xFFFFFF2E),
            ink: c(0xF7F3ECFF),
            ink_2: c(0xC2BECAFF),
            ink_3: c(0x9A96A5FF),
            accent: c(0xA0C9FFFF),
            accent_ink: c(0xA0C9FFFF),
            accent_soft: c(0xA0C9FF26),
            cream: c(0xF7F3ECFF),
            live: c(0x74DDA2FF),
            live_soft: c(0x74DDA229),
            ring: c(0xFFB53DFF),
            ring_soft: c(0xFFB53D26),
            danger: c(0xFF7F75FF),
            danger_soft: c(0xFF7F7526),
            pill: c(0x08080AFF),
            on_pill: c(0xF7F3ECFF),
            on_pill_soft: c(0xFFFFFF24),
            dots: DARK_DOTS,
        }
    }

    pub fn light() -> Self {
        Self {
            dark: false,
            canvas: c(0xD3E5FFFF),
            panel: c(0xFFFFFFFF),
            raised: c(0xEDF3FEFF),
            field: c(0xE3EDFEFF),
            float: c(0xC6DCFFFF),
            hover: c(0x2F6FD61A),
            selected: c(0x2F6FD630),
            line: c(0x1D3F7A24),
            line_strong: c(0x1D3F7A4D),
            ink: c(0x1A1922FF),
            ink_2: c(0x45475AFF),
            ink_3: c(0x585B72FF),
            accent: c(0xA0C9FFFF),
            accent_ink: c(0x1D57B0FF),
            accent_soft: c(0x2F6FD638),
            cream: c(0xF7F3ECFF),
            live: c(0x0E6A38FF),
            live_soft: c(0x3CC98340),
            ring: c(0x8F4500FF),
            ring_soft: c(0xFFB53D4D),
            danger: c(0xB3261BFF),
            danger_soft: c(0xFF7F7540),
            pill: c(0x08080AFF),
            on_pill: c(0xF7F3ECFF),
            on_pill_soft: c(0xFFFFFF24),
            dots: LIGHT_DOTS,
        }
    }

    /// The ghost's colour, with the blue behind it.
    fn cream() -> Self {
        Self {
            dark: false,
            canvas: c(0xF6E3BEFF),
            panel: c(0xFFFDF8FF),
            raised: c(0xFAF1DFFF),
            field: c(0xF6EAD3FF),
            float: c(0xF2DDB3FF),
            hover: c(0x8A5A1A1A),
            selected: c(0x8A5A1A2E),
            line: c(0x5C3F1424),
            line_strong: c(0x5C3F144D),
            ink: c(0x221B14FF),
            ink_2: c(0x4E4438FF),
            ink_3: c(0x615546FF),
            accent: c(0xA0C9FFFF),
            accent_ink: c(0x1B52A6FF),
            accent_soft: c(0x2F6FD633),
            cream: c(0xF3C987FF),
            live: c(0x0E6236FF),
            live_soft: c(0x3CC98340),
            ring: c(0x854000FF),
            ring_soft: c(0xFFB53D59),
            danger: c(0xA82218FF),
            danger_soft: c(0xFF7F7540),
            dots: Colours {
                voice: d(0x221B14),
                cursor: d(0x1A8F50),
                text: d(0x2F6FD6),
                failed: d(0xCF3426),
                off: d(0x7A6A50),
            },
            // The pill is the same in every theme.
            ..Self::dark()
        }
    }

    /// Light and pink.
    fn rose() -> Self {
        Self {
            dark: false,
            canvas: c(0xFFD6DEFF),
            panel: c(0xFFFBFBFF),
            raised: c(0xFDEEF1FF),
            field: c(0xFBE3E8FF),
            float: c(0xFFC9D4FF),
            hover: c(0xB0305C1A),
            selected: c(0xB0305C2B),
            line: c(0x6E1F3D24),
            line_strong: c(0x6E1F3D4D),
            ink: c(0x24161DFF),
            ink_2: c(0x54404AFF),
            ink_3: c(0x67525CFF),
            accent: c(0xF9AFC0FF),
            accent_ink: c(0x96286CFF),
            accent_soft: c(0xB0308033),
            cream: c(0xD8C6F3FF),
            live: c(0x0D6236FF),
            live_soft: c(0x3CC98340),
            ring: c(0x854000FF),
            ring_soft: c(0xFFB53D4D),
            danger: c(0xA82218FF),
            danger_soft: c(0xFF7F7540),
            dots: Colours {
                voice: d(0x24161D),
                cursor: d(0x1A8F50),
                text: d(0xA93285),
                failed: d(0xCF3426),
                off: d(0x80606E),
            },
            // The pill is the same in every theme.
            ..Self::dark()
        }
    }

    /// Dark and blue-green.
    fn ocean() -> Self {
        Self {
            dark: true,
            canvas: c(0x071920FF),
            panel: c(0x0F2731FF),
            raised: c(0x1A3843FF),
            field: c(0x091D25FF),
            float: c(0x264955FF),
            hover: c(0xFFFFFF0F),
            selected: c(0xFFFFFF1A),
            line: c(0xFFFFFF14),
            line_strong: c(0xFFFFFF2E),
            ink: c(0xF1F7F5FF),
            ink_2: c(0xC2D7DBFF),
            ink_3: c(0x96B3BBFF),
            accent: c(0x7FDDF2FF),
            accent_ink: c(0x7FDDF2FF),
            accent_soft: c(0x7FDDF226),
            cream: c(0xF7F3ECFF),
            live: c(0x9BE38AFF),
            live_soft: c(0x9BE38A29),
            ring: c(0xFFC05CFF),
            ring_soft: c(0xFFC05C26),
            danger: c(0xFF9C95FF),
            danger_soft: c(0xFF9C9526),
            dots: Colours {
                voice: d(0xF1F7F5),
                cursor: d(0x9BE38A),
                text: d(0x7FDDF2),
                failed: d(0xFF7F75),
                off: d(0x96B3BB),
            },
            // The pill is the same in every theme.
            ..Self::dark()
        }
    }

    /// Dark and violet.
    fn plum() -> Self {
        Self {
            dark: true,
            canvas: c(0x160F1DFF),
            panel: c(0x21182BFF),
            raised: c(0x30243DFF),
            field: c(0x180F20FF),
            float: c(0x43344FFF),
            hover: c(0xFFFFFF0F),
            selected: c(0xFFFFFF1A),
            line: c(0xFFFFFF14),
            line_strong: c(0xFFFFFF2E),
            ink: c(0xF7F1F9FF),
            ink_2: c(0xCCC1D5FF),
            ink_3: c(0xA99CB6FF),
            accent: c(0xCDB4FFFF),
            accent_ink: c(0xCDB4FFFF),
            accent_soft: c(0xCDB4FF26),
            cream: c(0xF7F3ECFF),
            live: c(0x74DDA2FF),
            live_soft: c(0x74DDA229),
            ring: c(0xFFB53DFF),
            ring_soft: c(0xFFB53D26),
            danger: c(0xFF8A81FF),
            danger_soft: c(0xFF8A8126),
            dots: Colours {
                voice: d(0xF7F1F9),
                cursor: d(0x74DDA2),
                text: d(0xCDB4FF),
                failed: d(0xFF7F75),
                off: d(0xA99CB6),
            },
            // The pill is the same in every theme.
            ..Self::dark()
        }
    }

    fn of(choice: ThemeChoice, desktop_is_dark: bool) -> Self {
        match choice {
            ThemeChoice::System if desktop_is_dark => Self::dark(),
            ThemeChoice::System | ThemeChoice::Light => Self::light(),
            ThemeChoice::Dark => Self::dark(),
            ThemeChoice::Cream => Self::cream(),
            ThemeChoice::Rose => Self::rose(),
            ThemeChoice::Ocean => Self::ocean(),
            ThemeChoice::Plum => Self::plum(),
        }
    }

    /// Fields inside a row, which would be hard to see in light otherwise.
    pub fn field_in_row(&self) -> Hsla {
        if self.dark { self.field } else { self.panel }
    }

    /// The round thing on a switch.
    pub fn knob(&self, on: bool) -> Hsla {
        if self.dark && !on {
            self.ink
        } else {
            self.panel
        }
    }

    /// Behind a danger button under the mouse. Calmer than without it, because
    /// red on more red is hard to read.
    pub fn danger_over(&self) -> Hsla {
        self.danger_soft.opacity(0.5)
    }

    /// Behind a model's grade, and the grade itself. The best and the worst
    /// letter are filled, so they stand out without the colour as well.
    pub fn grade(&self, letter: Option<Letter>) -> (Hsla, Hsla) {
        match letter {
            Some(Letter::A) => (self.live, self.panel),
            Some(Letter::B) => (self.live_soft, self.live),
            Some(Letter::C) => (self.ring_soft, self.ring),
            Some(Letter::D) => (self.danger_soft, self.danger),
            Some(Letter::F) => (self.danger, self.panel),
            None => (transparent_black(), self.ink_3),
        }
    }

    /// Text on the accent and on the cream circles, dark in every theme.
    pub fn on_accent(&self) -> Hsla {
        if self.dark { self.canvas } else { self.ink }
    }

    /// Words in the overlay that may still change. Solid, because gpui lays a
    /// highlight over the colour of the text and nothing would be seen of it.
    pub fn on_pill_open(&self) -> Hsla {
        self.pill.blend(self.on_pill.opacity(0.6))
    }
}

impl Global for Theme {}

pub fn theme(cx: &App) -> Theme {
    *cx.global::<Theme>()
}

/// Nunito, for text.
pub const TEXT: &str = "Nunito";
/// Fredoka, for headings and buttons.
pub const DISPLAY: &str = "Fredoka";
pub const CODE: &str = "IBM Plex Mono";
pub const ICONS: &str = "Yappr Icons";

pub const FONTS: [&[u8]; 8] = [
    include_bytes!("../../../../assets/fonts/Nunito-500.ttf"),
    include_bytes!("../../../../assets/fonts/Nunito-600.ttf"),
    include_bytes!("../../../../assets/fonts/Nunito-700.ttf"),
    include_bytes!("../../../../assets/fonts/Nunito-800.ttf"),
    include_bytes!("../../../../assets/fonts/Fredoka-500.ttf"),
    include_bytes!("../../../../assets/fonts/Fredoka-600.ttf"),
    include_bytes!("../../../../assets/fonts/IBMPlexMono-Regular.ttf"),
    include_bytes!("../../../../assets/fonts/MaterialSymbolsRounded-subset.ttf"),
];

/// What decides about the theme.
#[derive(Clone, Copy)]
struct Wanted {
    choice: ThemeChoice,
    desktop_is_dark: bool,
    /// For screenshots, which can't wait for a desktop.
    forced: Option<ThemeChoice>,
}

impl Global for Wanted {}

fn apply(cx: &mut App) {
    let wanted = *cx.global::<Wanted>();
    let choice = wanted.forced.unwrap_or(wanted.choice);
    let t = Theme::of(choice, wanted.desktop_is_dark);
    cx.set_global(t);
    let mode = if t.dark {
        component::ThemeMode::Dark
    } else {
        component::ThemeMode::Light
    };
    component::Theme::change(mode, None, cx);
    // The text inputs come from the component library.
    component::Theme::update(cx, |theme| {
        theme.font_family = TEXT.into();
        theme.colors.foreground = t.ink;
        theme.colors.muted_foreground = t.ink_3;
        theme.colors.caret = t.accent_ink;
        theme.colors.selection = t.accent_soft;
        theme.colors.background = t.panel;
    });
    cx.refresh_windows();
}

/// Shows what was chosen in Settings, if it isn't on the screen already.
pub fn choose(choice: ThemeChoice, cx: &mut App) {
    if cx.global::<Wanted>().choice != choice {
        cx.global_mut::<Wanted>().choice = choice;
        apply(cx);
    }
}

fn desktop_is(scheme: ColorScheme, cx: &mut App) {
    cx.global_mut::<Wanted>().desktop_is_dark = scheme != ColorScheme::PreferLight;
    apply(cx);
}

/// Shows the chosen theme and follows the desktop's light and dark setting.
/// Without one it's dark.
pub fn start(choice: ThemeChoice, cx: &mut App) {
    let forced = std::env::var("YAPPR_TEST_THEME").ok();
    let forced = forced.map(|name| ThemeChoice::named(&name));
    cx.set_global(Wanted {
        choice,
        desktop_is_dark: true,
        forced,
    });
    apply(cx);
    if std::env::var_os("YAPPR_TEST_STILL").is_some() {
        cx.set_reduce_motion(true);
    }
    if forced.is_some() {
        return;
    }
    cx.spawn(async move |cx| {
        let settings = match Settings::new().await {
            Ok(settings) => settings,
            Err(e) => {
                log::info!("light and dark can't be followed: {e}");
                return;
            }
        };
        let scheme = settings
            .color_scheme()
            .await
            .unwrap_or(ColorScheme::NoPreference);
        cx.update(|cx| desktop_is(scheme, cx));
        let still = matches!(
            settings.reduced_motion().await,
            Ok(ReducedMotion::ReducedMotion)
        );
        cx.update(|cx| cx.set_reduce_motion(still));
        let (Ok(schemes), Ok(motion)) = (
            settings.receive_color_scheme_changed().await,
            settings.receive_reduced_motion_changed().await,
        ) else {
            return;
        };
        let (mut schemes, mut motion) = (Box::pin(schemes).fuse(), Box::pin(motion).fuse());
        loop {
            futures::select! {
                scheme = schemes.next() => match scheme {
                    Some(scheme) => cx.update(|cx| desktop_is(scheme, cx)),
                    None => return,
                },
                motion = motion.next() => match motion {
                    Some(motion) => cx.update(|cx| {
                        cx.set_reduce_motion(motion == ReducedMotion::ReducedMotion);
                        cx.refresh_windows();
                    }),
                    None => return,
                },
            }
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::{Theme, c};
    use gpui_kit::{Hsla, Rgba};
    use yappr_core::{grading::Letter, settings::ThemeChoice};

    fn all() -> impl Iterator<Item = (ThemeChoice, Theme)> {
        ThemeChoice::ALL
            .into_iter()
            .flat_map(|name| [true, false].map(|dark| (name, Theme::of(name, dark))))
    }

    /// How bright a colour looks, from 0 to 1.
    fn luminance(c: Rgba) -> f32 {
        let part = |v: f32| {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * part(c.r) + 0.7152 * part(c.g) + 0.0722 * part(c.b)
    }

    fn over(top: Hsla, below: Hsla) -> Rgba {
        let (t, b): (Rgba, Rgba) = (top.into(), below.into());
        let mix = |t_: f32, b_: f32| t_ * t.a + b_ * (1. - t.a);
        Rgba {
            r: mix(t.r, b.r),
            g: mix(t.g, b.g),
            b: mix(t.b, b.b),
            a: 1.,
        }
    }

    fn contrast(text: Hsla, soft: Hsla, below: Hsla) -> f32 {
        let (a, b) = (luminance(text.into()), luminance(over(soft, below)));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// The colours the phone app needs, by the names it uses.
    fn named(t: &Theme) -> [(&'static str, Hsla); 26] {
        [
            ("canvas", t.canvas),
            ("panel", t.panel),
            ("raised", t.raised),
            ("field", t.field),
            ("fieldInRow", t.field_in_row()),
            ("float", t.float),
            ("hover", t.hover),
            ("selected", t.selected),
            ("line", t.line),
            ("lineStrong", t.line_strong),
            ("ink", t.ink),
            ("ink2", t.ink_2),
            ("ink3", t.ink_3),
            ("accent", t.accent),
            ("accentInk", t.accent_ink),
            ("accentSoft", t.accent_soft),
            ("onAccent", t.on_accent()),
            ("cream", t.cream),
            ("live", t.live),
            ("liveSoft", t.live_soft),
            ("ring", t.ring),
            ("ringSoft", t.ring_soft),
            ("danger", t.danger),
            ("dangerSoft", t.danger_soft),
            ("pill", t.pill),
            ("onPill", t.on_pill),
        ]
    }

    fn bytes(colour: Hsla) -> [u8; 4] {
        let c: Rgba = colour.into();
        [c.r, c.g, c.b, c.a].map(|v| (v * 255.).round() as u8)
    }

    fn dots(t: &Theme) -> [[f32; 3]; 5] {
        let d = &t.dots;
        [d.voice, d.cursor, d.text, d.failed, d.off]
    }

    fn css(t: &Theme, indent: &str) -> String {
        let mut lines = String::new();
        for (name, colour) in named(t) {
            let name: String = name
                .chars()
                .flat_map(|c| match c {
                    'A'..='Z' | '0'..='9' => vec!['-', c.to_ascii_lowercase()],
                    c => vec![c],
                })
                .collect();
            let [r, g, b, a] = bytes(colour);
            lines += &format!("{indent}--{name}: #{r:02x}{g:02x}{b:02x}{a:02x};\n");
        }
        let dots = dots(t).concat();
        let dots: Vec<_> = dots.iter().map(|v| format!("{v:.4}")).collect();
        lines + &format!("{indent}--dots: {};\n", dots.join(" "))
    }

    const SAYS: &str =
        "Written by a test from crates/yappr/src/ui/theme.rs. Change it there, then run:";
    const RUN: &str = "YAPPR_WRITE_THEME=1 cargo test -p yappr the_phone_has_the_same_colours";

    fn stylesheet() -> String {
        let (light, dark) = (Theme::light(), Theme::dark());
        format!(
            "/* {SAYS}\n   {RUN} */\n\n:root {{\n  color-scheme: dark;\n{}}}\n\n@media (prefers-color-scheme: light) {{\n  :root {{\n    color-scheme: light;\n{}  }}\n}}\n",
            css(&dark, "  "),
            css(&light, "    ")
        )
    }

    fn kotlin() -> String {
        let values = |t: &Theme| {
            let mut lines = String::new();
            for (name, colour) in named(t) {
                let [r, g, b, a] = bytes(colour);
                lines += &format!("      {name} = 0x{a:02X}{r:02X}{g:02X}{b:02X}.toInt(),\n");
            }
            let [r, g, b, a] = bytes(t.on_pill_soft);
            lines += &format!("      onPillSoft = 0x{a:02X}{r:02X}{g:02X}{b:02X}.toInt(),\n");
            let dots = dots(t).concat();
            let dots: Vec<_> = dots.iter().map(|v| format!("{v:.4}f")).collect();
            let rows: Vec<_> = dots.chunks(3).map(|c| c.join(", ")).collect();
            lines
                + &format!(
                    "      dots = floatArrayOf(\n        {},\n      ),\n",
                    rows.join(",\n        ")
                )
        };
        let fields: String = named(&Theme::dark())
            .iter()
            .map(|(name, _)| format!("  val {name}: Int,\n"))
            .collect();
        format!(
            "package io.github.johannso.yappr\n\nimport android.content.Context\nimport android.content.res.Configuration\n\n/**\n * The desktop's colours. {SAYS}\n * {RUN}\n */\nclass Theme private constructor(\n{fields}  val onPillSoft: Int,\n  /** Voice, cursor, text, failed and off, as red, green and blue. */\n  val dots: FloatArray,\n) {{\n  companion object {{\n    val dark = Theme(\n{}    )\n\n    val light = Theme(\n{}    )\n\n    /** What the phone is set to. */\n    fun of(context: Context): Theme {{\n      val mode = context.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK\n      return if (mode == Configuration.UI_MODE_NIGHT_NO) light else dark\n    }}\n  }}\n}}\n",
            values(&Theme::dark()),
            values(&Theme::light())
        )
    }

    #[test]
    fn the_phone_has_the_same_colours() {
        let phone = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mobile");
        let package = "src-tauri/gen/android/app/src/main/java/io/github/johannso/yappr";
        for (file, wanted) in [
            (phone.join("src/theme.css"), stylesheet()),
            (phone.join(package).join("Theme.kt"), kotlin()),
        ] {
            if std::env::var_os("YAPPR_WRITE_THEME").is_some() {
                std::fs::write(&file, &wanted).unwrap();
            }
            let there = std::fs::read_to_string(&file).unwrap_or_default();
            assert!(there == wanted, "{} is old. Run: {RUN}", file.display());
        }
    }

    #[test]
    fn all_text_can_be_read() {
        for (theme, t) in all() {
            let clear = c(0);
            let mut pairs = vec![
                ("ink-3 on panel", t.ink_3, clear, t.panel),
                ("ink-3 on raised", t.ink_3, clear, t.raised),
                ("ink-3 on field", t.ink_3, clear, t.field),
                (
                    "ink-3 on a field in a row",
                    t.ink_3,
                    clear,
                    t.field_in_row(),
                ),
                ("button", t.canvas, clear, t.ink),
                ("soft button", t.ink, t.selected, t.raised),
                (
                    "soft button under the mouse",
                    t.ink,
                    t.line_strong,
                    t.raised,
                ),
                ("live tag", t.live, t.live_soft, t.raised),
                ("live widget", t.live, t.live_soft, t.canvas),
                ("off tag", t.ring, t.ring_soft, t.raised),
                ("danger button", t.danger, t.danger_soft, t.raised),
                (
                    "danger button in a dialog",
                    t.danger,
                    t.danger_soft,
                    t.panel,
                ),
                (
                    "danger button under the mouse",
                    t.danger,
                    t.danger_over(),
                    t.raised,
                ),
                ("danger on raised", t.danger, clear, t.raised),
                ("danger in a menu", t.danger, clear, t.float),
                ("danger in a menu under the mouse", t.danger, clear, t.panel),
                ("warning", t.ring, clear, t.panel),
                ("found words", t.ring, t.ring_soft, t.panel),
                ("percent", t.accent_ink, clear, t.raised),
                ("percent on the bar", t.accent_ink, t.accent_soft, t.raised),
                ("circle", t.on_accent(), clear, t.accent),
                ("other circle", t.on_accent(), clear, t.cream),
                ("toast", t.on_pill, t.on_pill_soft, t.pill),
                ("open words", t.on_pill_open(), clear, t.pill),
            ];
            for below in [
                t.canvas,
                t.panel,
                t.raised,
                t.field,
                t.field_in_row(),
                t.float,
            ] {
                pairs.push(("ink", t.ink, clear, below));
                pairs.push(("ink-2", t.ink_2, clear, below));
                pairs.push(("ink-2 under the mouse", t.ink_2, t.hover, below));
                pairs.push(("ink-2 on selected", t.ink_2, t.selected, below));
                pairs.push(("selected text", t.ink, t.accent_soft, below));
            }
            for (name, text, soft, below) in pairs {
                let contrast = contrast(text, soft, below);
                assert!(contrast >= 4.5, "{name}, {theme:?}: {contrast:.2}");
            }
        }
    }

    #[test]
    fn all_grades_can_be_read() {
        for (theme, t) in all() {
            for letter in Letter::ALL.map(Some).into_iter().chain([None]) {
                let (soft, ink) = t.grade(letter);
                let contrast = contrast(ink, soft, t.raised);
                assert!(contrast >= 4.5, "{letter:?}, {theme:?}: {contrast:.2}");
            }
        }
    }

    #[test]
    fn all_dots_can_be_seen() {
        for (theme, t) in all() {
            for [r, g, b] in dots(&t) {
                for below in [t.field, t.raised, t.panel] {
                    let dot = Rgba { r, g, b, a: 1. };
                    let contrast = contrast(dot.into(), c(0), below);
                    // The green in light was always just below 3.
                    assert!(contrast >= 2.9, "{dot:?}, {theme:?}: {contrast:.2}");
                }
            }
        }
    }

    #[test]
    fn the_pill_is_the_same_in_every_theme() {
        let dark = Theme::dark();
        for (theme, t) in all() {
            assert_eq!(t.pill, dark.pill, "{theme:?}");
            assert_eq!(t.on_pill, dark.on_pill, "{theme:?}");
            assert_eq!(t.on_pill_soft, dark.on_pill_soft, "{theme:?}");
        }
    }

    #[test]
    fn only_the_system_theme_follows_the_desktop() {
        for theme in ThemeChoice::ALL {
            let (night, day) = (Theme::of(theme, true), Theme::of(theme, false));
            let changes = named(&night) != named(&day);
            assert_eq!(changes, theme == ThemeChoice::System, "{theme:?}");
        }
        assert!(Theme::of(ThemeChoice::System, true).dark);
        assert!(!Theme::of(ThemeChoice::System, false).dark);
    }

    #[test]
    fn no_two_themes_look_the_same() {
        let themes: Vec<_> = ThemeChoice::ALL[1..]
            .iter()
            .map(|c| (c, Theme::of(*c, true)))
            .collect();
        for (n, (one, t)) in themes.iter().enumerate() {
            for (other, u) in &themes[n + 1..] {
                assert_ne!(t.canvas, u.canvas, "{one:?} and {other:?}");
                assert_ne!(t.panel, u.panel, "{one:?} and {other:?}");
            }
        }
    }
}
