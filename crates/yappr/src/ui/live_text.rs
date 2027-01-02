//! What is being said, in the pill. Two lines that fill up like on a
//! typewriter: a full one moves up, and nothing else ever moves.

use super::theme::{TEXT, Theme};
use gpui_kit::{prelude::*, *};
use std::ops::Range;
use yappr_core::{live::Words, view::View};

const LINES: usize = 2;
const SIZE: f32 = 15.;
const LINE_HEIGHT: f32 = 22.;
pub const HEIGHT: f32 = LINES as f32 * LINE_HEIGHT;

/// What the switch in the settings says below its name. The models are marked
/// in their list.
pub fn about(view: &View) -> String {
    let doing = "The words appear in the bubble while you speak";
    if view.can_write_along() && view.chosen().is_none() {
        doing.into()
    } else if let Some(other) = view.chosen() {
        let (noun, other) = (view.noun(), &other.about.name);
        format!("{doing}. Not while {other} does the work for this {noun}")
    } else {
        format!("{doing}. Only with models that say “live text” in the list")
    }
}

/// Remembers which line is the upper one.
#[derive(Default)]
pub struct LiveText {
    top: usize,
}

impl LiveText {
    pub fn render(
        &mut self,
        words: &Words,
        width: Pixels,
        t: &Theme,
        window: &Window,
    ) -> impl IntoElement + use<> {
        let text = words.all();
        let mut font = font(TEXT);
        font.weight = FontWeight::SEMIBOLD;
        let mut wrapper = window.text_system().line_wrapper(font, px(SIZE));
        let breaks: Vec<usize> = wrapper
            .wrap_line(
                &[LineFragment::text(&text)],
                width,
                IndentAdjustment::NoIndent,
            )
            .map(|b| b.ix)
            .collect();
        let lines = lines(&text, &breaks);
        let open = HighlightStyle {
            color: Some(t.on_pill_open()),
            ..Default::default()
        };
        let shown = self.visible(lines.len());
        let rows = lines[shown].iter().map(|line| {
            let settled = words.settled.len().clamp(line.start, line.end) - line.start;
            let row = text[line.clone()].to_owned();
            let soft = settled..row.len();
            div().h(px(LINE_HEIGHT)).child(
                StyledText::new(row).with_highlights((!soft.is_empty()).then_some((soft, open))),
            )
        });
        div()
            .w(width)
            .h(px(HEIGHT))
            .flex_none()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_size(px(SIZE))
            .line_height(px(LINE_HEIGHT))
            .children(rows.collect::<Vec<_>>())
    }

    /// The newest lines. A line that is gone doesn't come back when the last
    /// words get shorter, or the text would jump up and down.
    fn visible(&mut self, lines: usize) -> Range<usize> {
        let newest = lines.saturating_sub(LINES);
        let last = lines.saturating_sub(1);
        self.top = self.top.clamp(newest, last);
        self.top..lines.min(self.top + LINES)
    }

    pub fn begin_again(&mut self) {
        self.top = 0;
    }
}

/// Where each line begins and ends, without the spaces around it.
fn lines(text: &str, breaks: &[usize]) -> Vec<Range<usize>> {
    let starts = [0].into_iter().chain(breaks.iter().copied());
    let ends = breaks.iter().copied().chain([text.len()]);
    let trimmed = starts.zip(ends).map(|(start, end)| {
        let line = &text[start..end];
        let start = start + line.len() - line.trim_start().len();
        start..start + line.trim().len()
    });
    trimmed.filter(|l| !l.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::{LiveText, lines};

    #[test]
    fn lines_have_no_spaces_around_them() {
        let text = "Ask not what your country";
        let lines = lines(text, &[8, 13]);
        let lines: Vec<_> = lines.into_iter().map(|l| &text[l]).collect();
        assert_eq!(lines, ["Ask not", "what", "your country"]);
        assert_eq!(super::lines("", &[]).len(), 0);
        assert_eq!(super::lines("a ", &[2]), vec![0..1]);
    }

    #[test]
    fn the_newest_words_are_always_visible_and_lines_only_move_up() {
        let mut text = LiveText::default();
        assert_eq!(text.visible(0), 0..0);
        assert_eq!(text.visible(1), 0..1);
        assert_eq!(text.visible(2), 0..2);
        assert_eq!(text.visible(3), 1..3);
        assert_eq!(text.visible(2), 1..2, "the upper line stays where it is");
        assert_eq!(text.visible(3), 1..3);
        assert_eq!(text.visible(9), 7..9);
        assert_eq!(text.visible(1), 0..1);
        assert_eq!(text.visible(4), 2..4);
        text.begin_again();
        assert_eq!(text.visible(2), 0..2);
    }
}
