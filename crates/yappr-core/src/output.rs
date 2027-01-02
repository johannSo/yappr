//! How a text comes out: words to leave out, capital letters, the full stop at
//! the end and the space after it. All of it is off until someone wants it.
//!
//! [`write`] is the whole way from what was heard to what is written, used once
//! per text on the computer that writes it. [`shape`] is its last step, after
//! everything that looks at words, such as the vocabulary and spoken symbols.
//! Only a text that has to stay exactly as it is doesn't go through it.
//!
//! There is no model in here, only fixed rules. So when a word or a dot could
//! mean something else, it stays.

mod fillers;

#[cfg(test)]
mod tests;

use crate::{
    settings::{FullStop, Letters, Settings},
    spoken,
};

/// Quotes and brackets, which can stand between a word and its sentence.
const QUOTES: &[char] = &[
    '"', '\'', '“', '”', '„', '‚', '‘', '’', '«', '»', '(', ')', '[', ']',
];

/// What gets written for a text that was heard.
pub fn write(settings: &Settings, heard: &str) -> String {
    shape(settings, &spoken::finish(settings, heard))
}

/// The same on one line, for an app that nobody sees. "New line" alone stays as
/// words, or nothing would arrive.
pub fn write_line(settings: &Settings, heard: &str) -> String {
    let line = spoken::on_one_line(&spoken::finish(settings, heard));
    shape(settings, if line.is_empty() { heard } else { &line })
}

/// The same text the way the user likes it.
pub fn shape(settings: &Settings, text: &str) -> String {
    let how = &settings.output;
    let mut text = text.to_owned();
    // Nobody spoke. That must not turn into a full stop.
    if text.trim().is_empty() {
        return text;
    }
    let terms: &[String] = match settings.vocabulary.enabled {
        true => &settings.vocabulary.terms,
        false => &[],
    };
    if how.leave_out {
        text = fillers::leave_out(settings, &text, terms);
    }
    match how.letters {
        Letters::AsHeard => {}
        Letters::CapitalStart => text = start_big(&text, terms),
        Letters::Small => text = small(&text),
    }
    match how.full_stop {
        FullStop::AsHeard => {}
        FullStop::Always => add_stop(&mut text),
        FullStop::Never => remove_stop(&mut text),
    }
    // After a line break it would be at the start of the next line.
    if how.space_after && !text.ends_with(char::is_whitespace) {
        text.push(' ');
    }
    text
}

/// With a capital at the start, unless the first word has a spelling of its
/// own: "iPhone", "readme.md" or a word from the vocabulary like "kubectl".
fn start_big(text: &str, terms: &[String]) -> String {
    let start = text.find(|c: char| !c.is_whitespace() && !QUOTES.contains(&c));
    let (lead, rest) = text.split_at(start.unwrap_or(text.len()));
    let word = rest.split(char::is_whitespace).next().unwrap_or_default();
    let word = word.trim_end_matches(|c: char| !c.is_alphanumeric());
    let own = word.contains(char::is_uppercase)
        || is_address(word)
        || terms.iter().any(|term| term == word);
    let mut letters = rest.chars();
    match letters.next() {
        Some(first) if !own => {
            let first: String = first.to_uppercase().collect();
            format!("{lead}{first}{}", letters.as_str())
        }
        _ => text.to_owned(),
    }
}

/// In small letters, except where that would lead somewhere else.
fn small(text: &str) -> String {
    let words = text.split_inclusive(char::is_whitespace).map(|word| {
        if is_address(word) {
            word.to_owned()
        } else {
            word.to_lowercase()
        }
    });
    words.collect()
}

fn add_stop(text: &mut String) {
    let end = text.trim_end().len();
    let inside = text[..end].trim_end_matches(QUOTES);
    // "C#" and "C++" end like a word.
    let last = inside.trim_end_matches(['+', '#']).chars().next_back();
    let ends_open = last.is_some_and(|c| {
        // Other scripts have full stops of their own.
        c.is_alphanumeric() && c < '\u{590}' || "%€$£°".contains(c)
    });
    // A dot would become a part of it.
    let address = inside
        .split_whitespace()
        .next_back()
        .is_some_and(is_address);
    if ends_open && !address {
        text.insert(end, '.');
    }
}

/// Without the full stop at the end. "?", "!" and "…" say something, so they
/// stay.
fn remove_stop(text: &mut String) {
    let end = text.trim_end().trim_end_matches(QUOTES).len();
    let Some(inside) = text[..end].strip_suffix('.') else {
        return;
    };
    let last = inside.split_whitespace().next_back().unwrap_or_default();
    let word = last.trim_start_matches(QUOTES);
    // "a.m.", "U.S.", "z.B."
    let single = |part: &str| part.len() == 1 && !part.starts_with(char::is_numeric);
    let letters = word.contains('.') && word.split('.').all(single);
    let short = ["etc", "usw", "inc", "ltd", "jr", "sr"].contains(&&*word.to_lowercase());
    let dots = inside.ends_with('.');
    if last.contains(char::is_alphanumeric) && !dots && !letters && !short {
        text.remove(end - 1);
    }
}

/// Whether this looks like a mail or web address, a path, a file or a name from
/// some code. There, a different letter or one more dot can lead somewhere else.
fn is_address(word: &str) -> bool {
    let word = word.trim().trim_matches(QUOTES);
    let word = word.trim_end_matches([',', '.', ';', ':', '!', '?', '…']);
    if word.contains("://") || word.contains('\\') || word.starts_with("~/") {
        return true;
    }
    let joined = |by: char| {
        word.split_once(by)
            .is_some_and(|(a, b)| !a.is_empty() && !b.is_empty())
    };
    if word.starts_with('/') && word.len() > 1 || joined('@') || joined('_') {
        return true;
    }
    // "example.com/Page" and "main.rs", but not "3.5", "U.S" or "Yes.No".
    word.split('/').any(|part| {
        let Some((name, ending)) = part.rsplit_once('.') else {
            return false;
        };
        !name.is_empty()
            && ending.len() > 1
            && ending.chars().all(char::is_alphanumeric)
            && ending.starts_with(char::is_alphabetic)
            && !ending.contains(char::is_uppercase)
    })
}
