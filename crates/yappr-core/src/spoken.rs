//! What was said becomes what was meant: names and replacements, then spoken
//! symbols ("new line"), then how numbers look.
//!
//! [`finish`] is the only door, and `output.rs` is the only one that uses it, once
//! per text on the computer that writes it. The order matters. Replacements come first, so one can turn
//! a misheard "add sign" into "at sign". Numbers come last, because symbols
//! separate them: "open bracket three close bracket".
//!
//! Everything here works on words and never on what was meant. So whenever a
//! sentence could be an ordinary one, it stays as it was.

mod numbers;
mod symbols;

#[cfg(test)]
mod tests;

use crate::{
    settings::{Numbers, Settings},
    vocab,
};

/// The text that was heard, with names, symbols and numbers.
pub fn finish(settings: &Settings, heard: &str) -> String {
    let mut text = vocab::apply(&settings.vocabulary, heard).text;
    if settings.dictation.spoken_symbols {
        text = symbols::write(&text);
    }
    match settings.dictation.numbers {
        Numbers::AsHeard => text,
        how => numbers::write(
            &text,
            how,
            &settings.listen_for(),
            &settings.vocabulary.fixed(),
        ),
    }
}

/// Whether there is nothing in it to write. A line break alone is something:
/// someone said "new line".
pub fn is_blank(text: &str) -> bool {
    text.trim().is_empty() && !text.contains('\n')
}

/// The same text on one line, for where a line break could send it.
pub fn on_one_line(text: &str) -> String {
    if !text.contains(['\n', '\r']) {
        return text.to_owned();
    }
    let lines = text.split(['\n', '\r']).map(str::trim);
    let lines: Vec<_> = lines.filter(|l| !l.is_empty()).collect();
    let mut line = lines.join(" ");
    // Someone wants it there, so that the next text doesn't stick to this one.
    if !line.is_empty() && text.ends_with(' ') {
        line.push(' ');
    }
    line
}

/// A word and what surrounds it. Put together in this order, all of them are
/// the text again.
#[derive(Debug, Clone, Copy)]
struct Word<'a> {
    /// Where it starts in the text, with what surrounds it.
    start: usize,
    /// The space before it.
    gap: &'a str,
    /// Quotes and brackets that open.
    lead: &'a str,
    core: &'a str,
    /// Punctuation after it.
    trail: &'a str,
}

/// The words of a text, and the space after the last one.
fn words(text: &str) -> (Vec<Word<'_>>, &str) {
    // Models write "@ sign", and then the "@" is a word.
    let inner = |c: char| c.is_alphanumeric() || c == '@';
    let mut words = Vec::new();
    let mut at = 0;
    loop {
        let rest = &text[at..];
        let Some(gap) = rest.find(|c: char| !c.is_whitespace()) else {
            return (words, rest);
        };
        let piece = &rest[gap..];
        let piece = &piece[..piece.find(char::is_whitespace).unwrap_or(piece.len())];
        let first = piece.find(inner).unwrap_or(0);
        let last = piece
            .char_indices()
            .rfind(|(_, c)| inner(*c))
            .map_or(piece.len(), |(i, c)| i + c.len_utf8());
        words.push(Word {
            start: at + gap,
            gap: &rest[..gap],
            lead: &piece[..first],
            core: &piece[first..last],
            trail: &piece[last..],
        });
        at += gap + piece.len();
    }
}

/// Whether a word is in a list of words with spaces between them.
fn has(list: &str, word: &str) -> bool {
    !word.is_empty() && list.split_whitespace().any(|w| w == word)
}

fn ends_sentence(trail: &str) -> bool {
    trail.contains(['.', '!', '?', '…'])
}

/// With a capital, unless it's spelled in a way of its own like "iPhone".
fn capitalised(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) if !word.chars().any(char::is_uppercase) => {
            first.to_uppercase().chain(chars).collect()
        }
        _ => word.to_owned(),
    }
}

fn starts_big(word: &str) -> bool {
    word.starts_with(char::is_uppercase)
}
