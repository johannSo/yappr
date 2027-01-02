//! Leaves out words such as "um", and tidies up the spaces and punctuation that
//! were only there because of them.

use super::{QUOTES, start_big};
use crate::{languages, settings::Settings};
use std::ops::Range;

/// The sounds people make while they think. Models write them as long as they
/// were: "ummm", "ähh". In capitals they are something else: "UM", "ER".
const SOUNDS: &[&str] = &[
    "um", "uh", "uhm", "er", "erm", "eh", "ehm", "hm", "ah", "äh", "ähm", "öh", "öhm",
];

/// These are only sounds in English. "Um acht" and "er kommt" are German, and
/// "um café" is Portuguese.
const ONLY_IN_ENGLISH: &[&str] = &["um", "er"];

/// Small words that tell the two languages apart.
const ENGLISH: &str = "i i'm the and you to of it it's is that this for on with we are have be not \
    don't can they my your but there what from if would could should think just like know want \
    need yes";
const GERMAN: &str = "ich und der das ist nicht zu wir es ein eine einen dem den auf für mit sich \
    von sie im zum zur uhr auch wie oder wenn dass noch nur aber bei nach kann muss haben habe hat \
    wird werden sind uns mir mich dich du bitte ja nein heute morgen";

/// No comma ever follows these, so one that does belongs to the "um" after it.
const LEADS_ON: &str = "i we they he she the a an my your our their to of from into and or but because \
    it's i'm that's he's she's we're they're you're very ich wir der den dem des einen einem einer eines meine meinen deine deinen unsere und oder aber sehr zu \
    zum zur im am vom beim für von";
/// The same if they are all there is: "Can you, um, send" but not "I know who
/// you are, um, and".
const STARTS: &str = "you it this that there is are was were am have has had can could will would \
    should must need want think du er sie es ihr das die ist sind war waren bin bist habe hast hat \
    haben hatte kann kannst können will willst wollen muss musst müssen soll sollen möchte brauche \
    brauchen";

const DASHES: &[char] = &['–', '—'];
const ENDS: &[char] = &['.', '!', '?', '…', '\n'];

/// The text without the words the user doesn't want in it. If nothing else was
/// said, they stay: "Hm." can be an answer, and what was said is never lost.
pub(super) fn leave_out(settings: &Settings, text: &str, terms: &[String]) -> String {
    let words = settings.output.words.iter();
    let mut phrases: Vec<Vec<&str>> = words.map(|w| w.split_whitespace().collect()).collect();
    phrases.retain(|phrase| !phrase.is_empty());
    // "you know what" before "you know".
    phrases.sort_by_key(|phrase| std::cmp::Reverse(phrase.len()));
    let mut rest = text.to_owned();
    let mut at = 0;
    while let Some(found) = find(&rest, at, &phrases) {
        at = if is_meant(settings, &rest, &found) {
            found.end
        } else {
            cut(&mut rest, found, terms)
        };
    }
    if rest.contains(char::is_alphanumeric) {
        rest
    } else {
        text.to_owned()
    }
}

/// The next whole word. "uh-huh", "o'clock" and "um.example" are one each.
fn next_word(text: &str, from: usize) -> Option<Range<usize>> {
    // The dots of an "a" can be a character of their own.
    let letter = |c: char| c.is_alphanumeric() || ('\u{300}'..='\u{36f}').contains(&c);
    let start = from + text[from..].find(letter)?;
    let mut end = start;
    loop {
        let rest = &text[end..];
        end += rest.find(|c| !letter(c)).unwrap_or(rest.len());
        let mut after = text[end..].chars();
        match (after.next(), after.next()) {
            (Some(joint), Some(next)) if "-‑'’._@/\\&+".contains(joint) && letter(next) => {
                end += joint.len_utf8();
            }
            _ => return Some(start..end),
        }
    }
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let word = next_word(text, at)?;
        at = word.end;
        Some(&text[word])
    })
}

/// Whether a word is in a list of words with spaces between them.
fn has(list: &str, word: &str) -> bool {
    let word = word.to_lowercase().replace('’', "'");
    list.split_whitespace().any(|w| w == word)
}

/// A space on the same line.
fn blank(c: char) -> bool {
    c.is_whitespace() && c != '\n'
}

fn find(text: &str, from: usize, phrases: &[Vec<&str>]) -> Option<Range<usize>> {
    let mut at = from;
    while let Some(first) = next_word(text, at) {
        // "@um", "/um" and "$um" are names.
        if !text[..first.start].ends_with(['/', '@', '#', '\\', '_', '~', '$', '-']) {
            let ends = phrases.iter().find_map(|p| said(text, &first, p));
            if let Some(end) = ends {
                return Some(first.start..end);
            }
        }
        at = first.end;
    }
    None
}

/// Where the phrase ends, if it starts with this word.
fn said(text: &str, first: &Range<usize>, phrase: &[&str]) -> Option<usize> {
    let mut word = first.clone();
    for (n, wanted) in phrase.iter().enumerate() {
        if n > 0 {
            let next = next_word(text, word.end)?;
            if !text[word.end..next.start].chars().all(blank) {
                return None;
            }
            word = next;
        }
        if !is_same(&text[word.clone()], wanted) {
            return None;
        }
    }
    Some(word.end)
}

fn is_same(word: &str, wanted: &str) -> bool {
    if word == wanted {
        return true;
    }
    let (small, wanted) = (word.to_lowercase(), wanted.to_lowercase());
    if !SOUNDS.contains(&&*wanted) {
        return small == wanted;
    }
    if !word.contains(char::is_lowercase) {
        return false;
    }
    let mut short: Vec<char> = small.chars().collect();
    short.dedup();
    // "To err" isn't a sound.
    small == wanted || wanted != "er" && short.into_iter().eq(wanted.chars())
}

/// Whether this is a word here and not only a sound.
fn is_meant(settings: &Settings, text: &str, found: &Range<usize>) -> bool {
    let (left, right) = (&text[..found.start], &text[found.end..]);
    // Someone talks about it: say “um” less often.
    let inside = right.trim_start_matches([',', '.', '!', '?', '…']);
    if left.ends_with(QUOTES) && inside.starts_with(QUOTES) {
        return true;
    }
    let word = text[found.clone()].to_lowercase();
    ONLY_IN_ENGLISH.contains(&&*word) && !is_english(settings, text, found)
}

fn is_english(settings: &Settings, text: &str, found: &Range<usize>) -> bool {
    if let Some(always) = &settings.language {
        return languages::identity(always) == "en";
    }
    let spoken: Vec<_> = settings
        .languages
        .iter()
        .map(|l| languages::identity(l))
        .collect();
    let (left, right) = (&text[..found.start], &text[found.end..]);
    let pause = right.starts_with([',', '.', '…']);
    // "Er hilft in Not" and "Er mag World of Warcraft" have an English word too.
    let doubt = usize::from(!pause && spoken.iter().any(|l| l == "de"));
    let start = left.rfind(ENDS).unwrap_or(0);
    let end = right.find(ENDS).map_or(text.len(), |n| found.end + n);
    let count = |part: &str, list: &str| words(part).filter(|w| has(list, w)).count();
    for part in [&text[start..end], text] {
        let (english, german) = (count(part, ENGLISH), count(part, GERMAN));
        if english != german {
            return english > german + doubt;
        }
    }
    // Nothing to tell by: "Um, okay". Then it depends on who speaks. A German
    // "um" never stands alone at the start, but often at the end: "Tom zog um."
    let only = |known: &[&str]| !spoken.is_empty() && spoken.iter().all(|l| known.contains(&&**l));
    let alone = pause && words(&left[start..]).next().is_none();
    only(&["en"]) || only(&["en", "de"]) && alone
}

/// Takes one out, and what was only there because of it. Gives the place where
/// it was.
fn cut(text: &mut String, found: Range<usize>, terms: &[String]) -> usize {
    let (left, right) = (&text[..found.start], &text[found.end..]);
    let big = text[found.clone()].starts_with(char::is_uppercase);
    let bare = left.trim_end_matches(blank);
    let marks = right.find(|c| !",;:.!?…".contains(c));
    let (mark, after) = right.split_at(marks.unwrap_or(right.len()));
    let next = after.trim_start_matches(blank);
    let touches = next.len() == after.len();

    // A dash after it goes as well if another one is before it, or if it
    // belongs to it: "äh- ich".
    let without_dash = next.strip_prefix(DASHES).or_else(|| {
        let rest = next.strip_prefix('-')?;
        (rest.is_empty() || rest.starts_with(char::is_whitespace)).then_some(rest)
    });
    let without_dash = without_dash.map(|rest| rest.trim_start_matches(blank));
    let after_dash = bare.ends_with(DASHES) || bare.ends_with(" -");

    let opened = left.ends_with(QUOTES);
    let outside = left.trim_end_matches(QUOTES).trim_end_matches(blank);
    let outside = if opened { outside } else { bare };
    let starts = outside.is_empty() || outside.ends_with(ENDS) || outside.ends_with(':');
    let line_ends = next.is_empty() || next.starts_with('\n');

    let (before, rest) = if starts || opened {
        // "Um, hello": all that belongs to it is after it.
        let rest = without_dash.unwrap_or(next);
        let rest = if big {
            start_big(rest, terms)
        } else {
            rest.to_owned()
        };
        if line_ends || !opened && touches && next.starts_with(QUOTES) {
            (bare.to_owned(), rest)
        } else if opened || left.is_empty() || left.ends_with(char::is_whitespace) {
            (left.to_owned(), rest)
        } else {
            (left.to_owned(), format!(" {rest}"))
        }
    } else {
        let dots = mark.contains('…') || mark.contains("..");
        let closes = line_ends || touches && next.starts_with(QUOTES);
        let ends = if dots {
            closes || next.starts_with(char::is_uppercase)
        } else {
            mark.contains(['.', '!', '?', ';', ':'])
        };
        let body = bare.trim_end_matches([',', ' ']);
        if ends || closes {
            // "It was good, um."
            let body = body.strip_suffix(" -").unwrap_or(body);
            let body = body.trim_end_matches(DASHES).trim_end_matches(blank);
            let rest = if ends {
                format!("{mark}{after}")
            } else {
                next.to_owned()
            };
            (body.to_owned(), rest)
        } else if after_dash {
            // "I was – um – late"
            (left.to_owned(), without_dash.unwrap_or(next).to_owned())
        } else if let Some(rest) = without_dash {
            let rest = if touches && !next.starts_with(DASHES) {
                rest
            } else {
                next
            };
            (body.to_owned(), format!(" {rest}"))
        } else if (bare.ends_with(',') || mark.contains(',')) && !leads_on(body) {
            (body.to_owned(), format!(", {next}"))
        } else {
            (body.to_owned(), format!(" {next}"))
        }
    };
    let at = before.len();
    *text = before + &rest;
    at
}

/// Whether what was said so far can't be followed by a comma.
fn leads_on(body: &str) -> bool {
    let clause = body.rsplit([',', ';', ':', '.', '!', '?', '…', '–', '—', '\n']);
    let clause: Vec<_> = words(clause.into_iter().next().unwrap_or_default()).collect();
    let all = |list: &str| clause.iter().all(|w| has(STARTS, w) || has(list, w));
    clause.last().is_some_and(|last| has(LEADS_ON, last)) || clause.len() < 3 && all(LEADS_ON)
}
