//! "three" becomes "3", or "3" becomes "three", in English and German.
//!
//! Number words next to each other are read together or not at all: "three
//! thirty" may be a time, a price or two numbers, so it stays. And a number
//! word isn't always a number: "one of them", "acht geben".

mod english;
mod german;

use super::{Word, capitalised, ends_sentence, has, starts_big, words};
use crate::settings::Numbers;
use yappr_link::languages::identity;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tongue {
    English,
    German,
}

/// Number words that belong together.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Run {
    from: usize,
    /// The word after the last one.
    to: usize,
    /// In digits, or `None` if it isn't clear what they say.
    written: Option<String>,
    /// If it's a plain whole number.
    amount: Option<u64>,
    /// "one", "zero" and "hundert" are usually something else than a number.
    doubtful: bool,
}

/// What a language knows about the words around numbers.
struct Around {
    /// Something is measured, so even "one" is a number.
    units: &'static str,
    /// "page one"
    counted: &'static str,
    /// Between two numbers, as in "one to three".
    sums: &'static str,
    /// "five past two" and "two by two" stay as they are.
    clock: &'static str,
    /// After a number, these make it something else: "two thirds".
    not_before: &'static str,
    not_after: &'static str,
    /// "the two" is about someone, unless something is counted.
    someone: &'static str,
    /// Words that nobody counts.
    small_words: &'static str,
    articles: &'static str,
}

/// Rewrites the numbers. `spoken` are the languages the user speaks, and
/// `fixed` are names that stay as they're spelled.
pub fn write(text: &str, how: Numbers, spoken: &[String], fixed: &[&str]) -> String {
    let (words, tail) = words(text);
    let small: Vec<String> = words.iter().map(|w| w.core.to_lowercase()).collect();
    let Some(tongue) = tongue(&small, spoken) else {
        return text.to_owned();
    };
    let kept = kept(text, &words, fixed);
    let changes = match how {
        Numbers::AsHeard => return text.to_owned(),
        Numbers::Digits => digits(&words, &small, &kept, tongue),
        Numbers::Words => in_words(&words, &small, &kept, tongue),
    };
    let mut changes = changes.into_iter().peekable();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < words.len() {
        let word = &words[at];
        out.push_str(word.gap);
        out.push_str(word.lead);
        match changes.next_if(|(from, ..)| *from == at) {
            Some((_, to, new)) => {
                out.push_str(&new);
                out.push_str(words[to - 1].trail);
                at = to;
            }
            None => {
                out.push_str(word.core);
                out.push_str(word.trail);
                at += 1;
            }
        }
    }
    out + tail
}

pub fn is_number_word(small: &str) -> bool {
    english::is_number(small) || german::value(small).is_some()
}

/// Which words belong to a name from the vocabulary, such as "Studio Three".
fn kept(text: &str, words: &[Word], fixed: &[&str]) -> Vec<bool> {
    let mut kept = vec![false; words.len()];
    for name in fixed.iter().filter(|n| !n.trim().is_empty()) {
        for (start, found) in text.match_indices(name) {
            let end = start + found.len();
            for (word, kept) in words.iter().zip(&mut kept) {
                let from = word.start + word.lead.len();
                *kept |= start <= from && from + word.core.len() <= end;
            }
        }
    }
    kept
}

/// The language of a text, by its small words. They're ones that the other and
/// the bigger languages around them don't have.
fn tongue(small: &[String], spoken: &[String]) -> Option<Tongue> {
    const ENGLISH: &str = "the and this with have you your are from please they it's don't \
        there their would should could about because been what when where which who than then \
        two three four five seven eight nine eleven twelve thirteen fourteen fifteen sixteen \
        seventeen eighteen nineteen twenty thirty forty fifty sixty seventy eighty ninety hundred \
        thousand one percent people of were our we i i'm i've i'll not only over just page step at it \
        is he she has had do does did my to for if his him them us me be by got that years year \
        months weeks days hours minutes seconds times ago old every all between until around";
    const GERMAN: &str = "das und ist ein eine einen einem einer nicht ich wir mit auf zu für den \
        dem sie sind haben habe hat wird bitte noch auch nur uhr oder aber wie wenn vom beim zum \
        zur ihr euch uns über seite kapitel prozent euro bis um im mal nach vor der kommen gibt \
        etwa sich";
    const OTHERS: &str = "le les la el los las una un il che het een van och att det que est \
        dans por para jest się są são é à avec pour är inte niet";
    let count = |list: &str| {
        let list: Vec<_> = list.split_whitespace().collect();
        small.iter().filter(|w| list.contains(&w.as_str())).count()
    };
    let german_numbers = |w: &&String| german::value(w).is_some();
    let english = count(ENGLISH);
    let german = count(GERMAN) + small.iter().filter(german_numbers).count();
    let others = count(OTHERS);

    let speaks = |code: &str| spoken.iter().any(|l| identity(l) == code);
    let (speaks_english, speaks_german) = (
        spoken.is_empty() || speaks("en"),
        spoken.is_empty() || speaks("de"),
    );
    if others >= english.max(german) && others > 0 {
        return None;
    }
    match english.cmp(&german) {
        std::cmp::Ordering::Greater => speaks_english.then_some(Tongue::English),
        std::cmp::Ordering::Less => speaks_german.then_some(Tongue::German),
        // Nothing tells. "ten" and "six" are words in more languages, so they
        // only count for someone who speaks none of the others.
        std::cmp::Ordering::Equal => match (speaks_english, speaks_german, spoken) {
            (true, _, [_]) => Some(Tongue::English),
            (_, true, [_]) => Some(Tongue::German),
            (true, true, [_, _]) if english == 0 => {
                let clear = small.iter().any(|w| english::is_number(w));
                clear.then_some(Tongue::English)
            }
            _ => None,
        },
    }
}

/// The words around a place, as long as no punctuation comes between.
struct Near<'a> {
    words: &'a [Word<'a>],
    small: &'a [String],
}

impl<'a> Near<'a> {
    fn joined(&self, left: usize) -> bool {
        self.words[left].trail.is_empty()
            && self.words[left + 1].lead.is_empty()
            && !self.words[left + 1].gap.contains('\n')
    }

    /// The word `n` before `at`, or "".
    fn before(&self, at: usize, n: usize) -> &'a str {
        match at.checked_sub(n) {
            Some(there) if (there..at).all(|i| self.joined(i)) => &self.small[there],
            _ => "",
        }
    }

    /// The word `n` after `at`, or "".
    fn after(&self, at: usize, n: usize) -> &'a str {
        let there = at + n;
        if there < self.small.len() && (at..there).all(|i| self.joined(i)) {
            &self.small[there]
        } else {
            ""
        }
    }

    fn starts_sentence(&self, at: usize) -> bool {
        let word = &self.words[at];
        at == 0
            || !word.lead.is_empty()
            || word.gap.contains('\n')
            || ends_sentence(self.words[at - 1].trail)
            || self.words[at - 1].trail.contains(':')
    }

    /// Whether a capital makes it a name: "Studio Three".
    fn is_name(&self, at: usize) -> bool {
        starts_big(self.words[at].core) && !self.starts_sentence(at)
    }

    /// What is between two runs: a word, a comma or nothing we know.
    fn link(&self, left: &Run, right: &Run) -> &'a str {
        if right.from == left.to {
            return if self.words[left.to - 1].trail == "," {
                ","
            } else {
                ""
            };
        }
        if right.from == left.to + 1 && self.joined(left.to) {
            return match self.words[left.to - 1].trail {
                "" if self.joined(left.to - 1) => &self.small[left.to],
                "," if has("and und or oder", &self.small[left.to]) => ",",
                _ => "",
            };
        }
        ""
    }
}

/// Numbers on both sides of these are one amount.
const HALVES_OF: &str = "euro meter dollar dollars pound pounds foot feet";

type Change = (usize, usize, String);

fn digits(words: &[Word], small: &[String], kept: &[bool], tongue: Tongue) -> Vec<Change> {
    let near = Near { words, small };
    // What may stand right before a number, like "(" or "$".
    let fine = |at: usize| {
        !kept[at]
            && words[at]
                .lead
                .chars()
                .all(|c| "\"'“”„‘’‚«»([{€$£".contains(c))
    };
    let (runs, around) = match tongue {
        Tongue::English => (english::runs(&near, &fine), &english::AROUND),
        Tongue::German => (german::runs(&near, &fine), &german::AROUND),
    };
    let stays = staying(&near, &runs, around, tongue);
    runs.into_iter()
        .zip(stays)
        .filter(|(_, stays)| !stays)
        .filter_map(|(run, _)| Some((run.from, run.to, run.written?)))
        .collect()
}

/// Which runs stay as they were said.
fn staying(near: &Near, runs: &[Run], around: &Around, tongue: Tongue) -> Vec<bool> {
    let links: Vec<&str> = runs.windows(2).map(|w| near.link(&w[0], &w[1])).collect();
    // "one, two, three" is a list of numbers, even though it starts with "one".
    let mut listed = vec![false; runs.len()];
    let mut start = 0;
    for i in 0..runs.len() {
        if links.get(i).is_some_and(|l| has(", and und", l)) {
            continue;
        }
        if i - start >= 2 {
            listed[start..=i].fill(true);
        }
        start = i + 1;
    }

    let mut stays: Vec<bool> = runs
        .iter()
        .enumerate()
        .map(|(i, run)| {
            let last = run.to - 1;
            let (prev, before_that) = (near.before(run.from, 1), near.before(run.from, 2));
            let (next, after_that) = (near.after(last, 1), near.after(last, 2));
            if run.written.is_none() {
                return true;
            }
            let digit = |w: &str| w.contains(|c: char| c.is_ascii_digit());
            if digit(prev) || digit(next) {
                return true;
            }
            if has(around.not_before, next) || has(around.not_after, prev) {
                return true;
            }
            // "two and a half", "drei und ein halb"
            let halves = "half quarter third halb halbe halbes viertel drittel";
            let third = near.after(last, 3);
            if has("and und", next) && has("a ein eine", after_that) && has(halves, third) {
                return true;
            }
            // "It's ten to.", "Es ist fünf nach halb drei."
            let clock = around.clock.split(',').next().unwrap_or_default();
            if (has(clock, next) || next == "to")
                && (after_that.is_empty() || has(halves, after_that))
            {
                return true;
            }
            // "einen Meter achtzig"
            if has(HALVES_OF, prev) && run.amount.is_some_and(|n| (10..100).contains(&n)) {
                return true;
            }
            // "half past two", "Viertel nach acht"
            if has(clock, prev) && has(halves, before_that) {
                return true;
            }
            let few = run.amount.is_some_and(|n| n <= 12);
            // "a day or two"
            let counted_before = !before_that.is_empty() && !is_number_word(before_that);
            let two = run.amount == Some(2) && !has(around.units, next);
            if two && has("or oder", prev) && counted_before {
                return true;
            }
            if few && next == "of" {
                return true;
            }
            // "Ihr drei kommt", but "Dann brauchen wir drei Stühle".
            let us = has("ihr wir uns euch", prev) && run.to < near.words.len();
            let alone = next.is_empty()
                || has(around.small_words, next)
                || us && !starts_big(near.words[run.to].core);
            if few && alone && has(around.someone, prev) {
                return true;
            }
            if tongue == Tongue::German && german::is_a_verb(near, run) {
                return true;
            }
            if !run.doubtful {
                return false;
            }
            let summed = |link: Option<&&str>, other: Option<&Run>| {
                let (Some(link), Some(other)) = (link, other) else {
                    return false;
                };
                has(around.sums, link)
                    && other.amount.is_some()
                    && (other.amount != run.amount || has("plus minus", link))
            };
            // "the line one has to cross" isn't line 1.
            let counted = has(around.counted, prev)
                && !(has(around.articles, before_that) && !next.is_empty());
            let sure = has(around.units, next)
                || counted
                || listed[i]
                || summed(links.get(i), runs.get(i + 1))
                || i > 0 && summed(links.get(i - 1), Some(&runs[i - 1]));
            !sure
        })
        .collect();

    for (i, link) in links.iter().enumerate() {
        let (left, right) = (&runs[i], &runs[i + 1]);
        let (Some(a), Some(b)) = (left.amount, right.amount) else {
            continue;
        };
        let clock = has(around.clock, link)
            || link == &"to" && {
                // "five to ten" can be 9:55 or a guess.
                let from = near.before(left.from, 1);
                let next = near.after(right.to - 1, 1);
                let counts = !next.is_empty() && !has(around.small_words, next);
                a >= b || [5, 10, 20, 25].contains(&a) && b <= 12 && !counts && from != "from"
            };
        // "two by two", "eins zu eins"
        let pair = has("by on to für um zu", link) && a == b;
        // "drei und zwanzig" is how some models write 23.
        let split = tongue == Tongue::German
            && *link == "und"
            && (1..=9).contains(&a)
            && (20..100).contains(&b)
            && b % 10 == 0
            && !(1..=2).any(|n| near.before(left.from, n) == "zwischen");
        // "four or five thousand" are thousands both times.
        let shared = has("or oder and und to bis", link)
            && (1..100).contains(&a)
            && [100, 1000]
                .iter()
                .any(|s| b % s == 0 && b / s > a && b / s < 100);
        // "two dollars fifty" is one price.
        let price = has(HALVES_OF, link) && b < 100;
        if clock || pair || split || shared || price {
            stays[i] = true;
            stays[i + 1] = true;
        }
    }

    // Not "one or 2", and in "three, four or five of them" all three.
    loop {
        let before = stays.clone();
        for (i, link) in links.iter().enumerate() {
            let few = |run: &Run| run.amount.is_some_and(|n| n <= 12);
            let (left, right) = (&runs[i], &runs[i + 1]);
            // Nor "a hundred or 200".
            let unread = left.written.is_none() || right.written.is_none();
            let together = has("or oder and und to bis ,", link) && few(left) && few(right)
                || has("in of von", link) && few(left) && right.amount.is_some()
                || has("or oder to bis", link) && unread
                || has("mal times", link);
            if together && stays[i] != stays[i + 1] {
                stays[i] = true;
                stays[i + 1] = true;
            }
        }
        if stays == before {
            return stays;
        }
    }
}

/// Whole numbers up to a hundred. Longer ones nobody wants to read as words.
fn in_words(words: &[Word], small: &[String], kept: &[bool], tongue: Tongue) -> Vec<Change> {
    let near = Near { words, small };
    let around = match tongue {
        Tongue::English => &english::AROUND,
        Tongue::German => &german::AROUND,
    };
    let mut changes = Vec::new();
    for (at, word) in words.iter().enumerate() {
        let plain = word.core.bytes().all(|b| b.is_ascii_digit())
            && (word.core == "0" || !word.core.starts_with('0'));
        let Some(n) = plain
            .then(|| word.core.parse::<u64>().ok())
            .flatten()
            .filter(|n| *n <= 100 && !kept[at])
        else {
            continue;
        };
        let quotes = |c: char| "\"'“”„‘’‚«»()[]".contains(c);
        let ends = |c: char| quotes(c) || ".,;:!?…".contains(c);
        if !word.lead.chars().all(quotes) || !word.trail.chars().all(ends) {
            continue;
        }
        let (prev, next) = (near.before(at, 1), near.after(at, 1));
        let digit = |w: &str| w.contains(|c: char| c.is_ascii_digit());
        let sign = |w: &str| !w.is_empty() && !w.contains(char::is_alphanumeric);
        if [prev, next]
            .into_iter()
            .any(|w| digit(w) || sign(w) || w == "x")
        {
            continue;
        }
        // "5 km", "3 Uhr", "page 3" and "3 May" are written like that.
        let short = "km m cm mm kg g mg l ml mb gb tb kb px pt ms s h min kwh w v hz mhz ghz am pm \
                     a.m p.m uhr percent prozent grad degrees";
        let months = "january february march april may june july august september october november \
                      december januar februar märz mai juni juli oktober dezember";
        if has(short, next) || has(months, next) || has(months, prev) || has(around.counted, prev) {
            continue;
        }
        if has(
            "number nummer chapter highway route figure top windows iphone",
            prev,
        ) {
            continue;
        }
        // "Windows 11" and "Klasse 7", but "We need 3".
        if at > 0 && !prev.is_empty() && starts_big(words[at - 1].core) {
            let usual = has(around.small_words, prev)
                || has(around.articles, prev)
                || has(around.someone, prev)
                || has(
                    "i we they he she it need have take give buy only about",
                    prev,
                )
                || has("ich wir sie er es nur etwa über noch nimm kauf", prev);
            if !usual {
                continue;
            }
        }
        let starts = near.starts_sentence(at);
        let full_stop = word.trail.starts_with('.');
        // "1. Buy milk" and "am 3. Mai"
        let more = at + 1 < words.len();
        if full_stop && more && (starts || tongue == Tongue::German) {
            continue;
        }
        let new = match tongue {
            Tongue::English => english::spelled(n),
            // "1 Haus" is "ein", "1 Tasse" is "eine".
            Tongue::German if n == 1 => continue,
            Tongue::German => german::spelled(n),
        };
        let first = at == 0 || starts && word.lead.is_empty() && !word.gap.contains('\n');
        changes.push((at, at + 1, if first { capitalised(&new) } else { new }));
    }
    // "between 5 and 6 pm" keeps both, not only the one next to "pm".
    let written = |at: usize| {
        small
            .get(at)
            .is_some_and(|w| w.starts_with(|c: char| c.is_ascii_digit()))
    };
    loop {
        let changed: Vec<usize> = changes.iter().map(|(at, ..)| *at).collect();
        let stays = |at: usize| written(at) && !changed.contains(&at);
        changes.retain(|(at, ..)| {
            let link = "and or to und oder bis zu by mal times plus minus";
            let left = has(link, near.before(*at, 1)) && !near.before(*at, 2).is_empty();
            let right = has(link, near.after(*at, 1)) && !near.after(*at, 2).is_empty();
            !(left && stays(at - 2) || right && stays(at + 2))
        });
        if changes.len() == changed.len() {
            return changes;
        }
    }
}

/// With a separator from five digits on. Four could be a year.
fn grouped(n: u64, separator: char) -> String {
    let digits = n.to_string();
    if digits.len() < 5 {
        return digits;
    }
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(separator);
        }
        out.push(digit);
    }
    out
}

/// A number read out digit by digit, like "zero one seven six". Short ones are
/// more often a few numbers in a row, and "one two three four five" is counting.
fn dictated(parts: &[u64]) -> Option<String> {
    let zero = parts.first() == Some(&0);
    let single = parts.iter().all(|p| *p < 10);
    let code = zero && parts.len() >= 3 && parts.iter().all(|p| *p < 100);
    let long = single && parts.len() >= 5;
    let counting = parts.windows(2).all(|w| w[1] == w[0] + 1);
    ((code || long) && !counting).then(|| parts.iter().map(u64::to_string).collect())
}
