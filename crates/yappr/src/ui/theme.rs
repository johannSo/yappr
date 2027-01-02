//! Every colour, size and font, each named once. Views only use the names.

use super::dots::Colours;
use ashpd::desktop::settings::{ColorScheme, ReducedMotion, Settings};
use futures::StreamExt;
use gpui_kit::*;
use yappr_core::grading::Letter;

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

    /// Text on the accent and on the cream circles, dark in both themes.
    pub fn on_accent(&self) -> Hsla {
        if self.dark { self.canvas } else { self.ink }
    }

    /// Words in the overlay that may still change. Solid, because gpui lays a
    /// highlight over the colour of the text and nothing would be seen of it.
    pub fn on_pill_open(&self) -> Hsla {
        self.pill.blend(self.on_pill.opacity(0.6))
    }

    /// The other one of a pair of circles.
    pub fn cream(&self) -> Hsla {
        if self.dark { self.ink } else { self.on_pill }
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

fn apply(dark: bool, cx: &mut App) {
    cx.set_global(if dark { Theme::dark() } else { Theme::light() });
    let mode = if dark {
        component::ThemeMode::Dark
    } else {
        component::ThemeMode::Light
    };
    component::Theme::change(mode, None, cx);
    let t = theme(cx);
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

/// Follows the desktop's light and dark setting. Without one it's dark.
pub fn follow_desktop(cx: &mut App) {
    // For screenshots, which can't wait for a desktop.
    let forced = std::env::var("YAPPR_TEST_THEME").ok();
    apply(forced.as_deref() != Some("light"), cx);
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
        let is_dark = |scheme| scheme != ColorScheme::PreferLight;
        let scheme = settings
            .color_scheme()
            .await
            .unwrap_or(ColorScheme::NoPreference);
        cx.update(|cx| apply(is_dark(scheme), cx));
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
                    Some(scheme) => cx.update(|cx| apply(is_dark(scheme), cx)),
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
    use yappr_core::grading::Letter;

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
            ("cream", t.cream()),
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
        for t in [Theme::dark(), Theme::light()] {
            let clear = c(0);
            let pairs = [
                ("ink on float", t.ink, clear, t.float),
                ("ink-2 on canvas", t.ink_2, clear, t.canvas),
                ("ink-2 on raised", t.ink_2, clear, t.raised),
                ("ink-2 on float", t.ink_2, clear, t.float),
                ("ink-3 on panel", t.ink_3, clear, t.panel),
                ("ink-3 on raised", t.ink_3, clear, t.raised),
                ("ink-3 on field", t.ink_3, clear, t.field),
                ("button", t.canvas, clear, t.ink),
                ("soft button", t.ink, t.selected, t.raised),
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
                ("percent", t.accent_ink, clear, t.raised),
                ("toast", t.on_pill, t.on_pill_soft, t.pill),
                ("open words", t.on_pill_open(), clear, t.pill),
            ];
            for (name, text, soft, below) in pairs {
                let contrast = contrast(text, soft, below);
                assert!(contrast >= 4.5, "{name}, dark {}: {contrast:.2}", t.dark);
            }
        }
    }

    #[test]
    fn all_grades_can_be_read() {
        for t in [Theme::dark(), Theme::light()] {
            for letter in Letter::ALL.map(Some).into_iter().chain([None]) {
                let (soft, ink) = t.grade(letter);
                let contrast = contrast(ink, soft, t.raised);
                assert!(
                    contrast >= 4.5,
                    "{letter:?}, dark {}: {contrast:.2}",
                    t.dark
                );
            }
        }
    }
}
