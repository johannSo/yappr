//! Text to the numbers a Qwen model knows, and back.
//!
//! The model's file brings the words and the pairs that belong together. Each
//! word is written in letters that stand for bytes, so any text can be told.

use std::collections::HashMap;

pub struct Tokens {
    words: Vec<String>,
    numbers: HashMap<String, i32>,
    /// Which pair is joined first.
    ranks: HashMap<(String, String), usize>,
    letters: [char; 256],
    bytes: HashMap<char, u8>,
}

/// GPT-2's way to write a byte as a letter that can be seen.
fn letters() -> [char; 256] {
    let mut next = 256;
    std::array::from_fn(|byte| {
        let visible = matches!(byte, 33..=126 | 161..=172 | 174..=255);
        let code = if visible {
            byte as u32
        } else {
            next += 1;
            next - 1
        };
        char::from_u32(code).unwrap_or('?')
    })
}

impl Tokens {
    pub fn new(words: Vec<String>, merges: impl Iterator<Item = String>) -> Self {
        let letters = letters();
        let ranks = merges
            .enumerate()
            .filter_map(|(rank, pair)| {
                let (a, b) = pair.split_once(' ')?;
                Some(((a.to_owned(), b.to_owned()), rank))
            })
            .collect();
        Self {
            numbers: words
                .iter()
                .enumerate()
                .map(|(n, w)| (w.clone(), n as i32))
                .collect(),
            words,
            ranks,
            bytes: letters.iter().zip(0..=255).map(|(c, b)| (*c, b)).collect(),
            letters,
        }
    }

    /// One of the model's own marks, such as `<|im_end|>`. In a text it is only
    /// text: [`Tokens::of`] never gives this number.
    pub fn mark(&self, name: &str) -> Option<i32> {
        self.numbers.get(name).copied()
    }

    pub fn of(&self, text: &str) -> Vec<i32> {
        let mut tokens = Vec::new();
        for piece in pieces(text) {
            let mut parts: Vec<String> = piece
                .bytes()
                .map(|b| self.letters[usize::from(b)].to_string())
                .collect();
            while let Some((_, at)) = parts
                .windows(2)
                .enumerate()
                .filter_map(|(at, pair)| {
                    let rank = self.ranks.get(&(pair[0].clone(), pair[1].clone()))?;
                    Some((*rank, at))
                })
                .min()
            {
                let second = parts.remove(at + 1);
                parts[at].push_str(&second);
            }
            tokens.extend(parts.iter().filter_map(|p| self.numbers.get(p)));
        }
        tokens
    }

    pub fn text(&self, tokens: &[i32]) -> String {
        let bytes: Vec<u8> = tokens
            .iter()
            .filter_map(|n| self.words.get(usize::try_from(*n).ok()?))
            .flat_map(|w| w.chars())
            .filter_map(|c| self.bytes.get(&c).copied())
            .collect();
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

/// Cuts a text where no token goes across. It's this expression, which needs
/// to look ahead, something our regular expressions can't:
///
/// ```text
/// (?i:'s|'t|'re|'ve|'m|'ll|'d)|[^\r\n\p{L}\p{N}]?\p{L}+|\p{N}
///   | ?[^\s\p{L}\p{N}]+[\r\n]*|\s*[\r\n]+|\s+(?!\S)|\s+
/// ```
fn pieces(text: &str) -> Vec<&str> {
    let mut pieces = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let (piece, after) = rest.split_at(first(rest));
        pieces.push(piece);
        rest = after;
    }
    pieces
}

/// How long the first piece is.
fn first(text: &str) -> usize {
    let is_line = |c: char| c == '\r' || c == '\n';
    let is_mark = |c: char| !c.is_whitespace() && !c.is_alphabetic() && !c.is_numeric();
    let run = |text: &str, is: &dyn Fn(char) -> bool| -> usize {
        text.find(|c| !is(c)).unwrap_or(text.len())
    };
    let mut chars = text.chars();
    let Some(start) = chars.next() else { return 0 };
    let after = chars.as_str();

    if start == '\'' {
        for ending in ["s", "t", "re", "ve", "m", "ll", "d"] {
            if after
                .get(..ending.len())
                .is_some_and(|a| a.eq_ignore_ascii_case(ending))
            {
                return 1 + ending.len();
            }
        }
    }
    if start.is_alphabetic() {
        return run(text, &char::is_alphabetic);
    }
    if !is_line(start) && !start.is_numeric() && after.starts_with(char::is_alphabetic) {
        return start.len_utf8() + run(after, &char::is_alphabetic);
    }
    if start.is_numeric() {
        return start.len_utf8();
    }
    if is_mark(start) || start == ' ' && after.starts_with(is_mark) {
        let marks = start.len_utf8() + run(after, &is_mark);
        return marks + run(&text[marks..], &is_line);
    }
    let space = run(text, &char::is_whitespace);
    if let Some(line) = text[..space].rfind(is_line) {
        return line + 1;
    }
    // The last space belongs to what follows.
    let last = text[..space]
        .char_indices()
        .next_back()
        .map_or(0, |(i, _)| i);
    if space < text.len() && last > 0 {
        last
    } else {
        space
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_cut_like_the_model_learned_it() {
        for (text, expected) in [
            ("I'll go", vec!["I", "'ll", " go"]),
            ("DON'T", vec!["DON", "'T"]),
            (
                "um 15:30 Uhr",
                vec!["um", " ", "1", "5", ":", "3", "0", " Uhr"],
            ),
            ("a  b", vec!["a", " ", " b"]),
            ("a   ", vec!["a", "   "]),
            ("Hi!\n\nyou", vec!["Hi", "!\n\n", "you"]),
            ("a \n b", vec!["a", " \n", " b"]),
            ("(größer)…", vec!["(größer", ")…"]),
            ("a ... b", vec!["a", " ...", " b"]),
            ("", vec![]),
        ] {
            assert_eq!(pieces(text), expected, "{text}");
        }
    }

    fn small() -> Tokens {
        let mut words: Vec<String> = letters().iter().map(char::to_string).collect();
        words.extend(["he", "ll", "hell", "hello", "<|im_end|>"].map(str::to_owned));
        let merges = ["h e", "l l", "he ll", "hell o"];
        Tokens::new(words, merges.into_iter().map(str::to_owned))
    }

    #[test]
    fn pairs_are_joined_in_their_order() {
        let tokens = small();
        assert_eq!(tokens.of("hello"), [259]);
        assert_eq!(tokens.of("helo").len(), 3);
        assert_eq!(tokens.text(&tokens.of("hello")), "hello");
    }

    #[test]
    fn every_text_comes_back_as_it_was() {
        let tokens = small();
        for text in [
            "Grüße, Yıldırım! 🎉\n\t\"ok\"",
            "\u{0}\u{7f}\u{ad}",
            "日本 語",
        ] {
            assert_eq!(tokens.text(&tokens.of(text)), text);
        }
    }

    #[test]
    fn a_mark_in_a_text_is_only_text() {
        let tokens = small();
        let mark = tokens.mark("<|im_end|>").unwrap();
        let said = tokens.of("a<|im_end|>b");
        assert!(!said.contains(&mark));
        assert_eq!(tokens.text(&said), "a<|im_end|>b");
        assert_eq!(tokens.mark("<|nothing|>"), None);
    }
}
