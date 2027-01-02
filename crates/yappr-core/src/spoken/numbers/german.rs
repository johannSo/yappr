//! German number words. They're one word up to a million, "dreiundzwanzig" and
//! "zweitausendsechsundzwanzig", but models sometimes write them apart.

use super::{Around, Near, Run, dictated, grouped, has, starts_big};

pub const AROUND: Around = Around {
    units: "prozent grad euro cent dollar uhr kilometer kilo kilogramm gramm meter zentimeter \
            millimeter liter watt volt kilowatt megabyte gigabyte terabyte stundenkilometer",
    counted: "seite schritt kapitel zimmer raum version zeile stufe teil phase abbildung abschnitt \
              frage option typ gleis band folge staffel klasse kanal tisch folie aufgabe übung linie \
              runde nummer punkt platz gruppe block ebene",
    sums: "bis plus minus mal zu",
    clock: "vor nach",
    not_before: "drittel viertel fünftel sechstel siebtel achtel neuntel zehntel hundertstel \
                 tausendstel halb halbe einhalb augen wände wänden",
    not_after: "halb viertel dreiviertel",
    someone: "die der den ihr wir uns euch diese diesen alle allen anderen",
    small_words: "sind ist waren war haben hat hatten werden wird können und oder in im an am auf \
                  zu mit aber wenn dass die der das als so dann nicht von bei wir ich sie er es",
    articles: "die der das den dem eine ein einer einen",
};

const SMALL: [&str; 20] = [
    "null",
    "eins",
    "zwei",
    "drei",
    "vier",
    "fünf",
    "sechs",
    "sieben",
    "acht",
    "neun",
    "zehn",
    "elf",
    "zwölf",
    "dreizehn",
    "vierzehn",
    "fünfzehn",
    "sechzehn",
    "siebzehn",
    "achtzehn",
    "neunzehn",
];

const TENS: [&str; 8] = [
    "zwanzig", "dreißig", "vierzig", "fünfzig", "sechzig", "siebzig", "achtzig", "neunzig",
];

fn small(word: &str) -> Option<u64> {
    let place = SMALL.iter().position(|w| *w == word)?;
    Some(place as u64)
}

/// Inside a longer word, 1 is "ein".
fn unit(word: &str) -> Option<u64> {
    match word {
        "ein" => Some(1),
        "eins" => None,
        _ => small(word).filter(|n| (1..10).contains(n)),
    }
}

fn below_hundred(word: &str) -> Option<u64> {
    if let Some(n) = small(word).filter(|n| *n > 0) {
        return Some(n);
    }
    TENS.iter().enumerate().find_map(|(place, ten)| {
        let tens = 20 + 10 * place as u64;
        match word.strip_suffix(ten)? {
            "" => Some(tens),
            rest => Some(tens + unit(rest.strip_suffix("und")?)?),
        }
    })
}

/// What follows "hundert" or "tausend", also as "tausendundeins".
fn rest(word: &str, read: fn(&str) -> Option<u64>) -> Option<u64> {
    if word.is_empty() {
        return Some(0);
    }
    read(word).or_else(|| read(word.strip_prefix("und")?))
}

fn below_thousand(word: &str) -> Option<u64> {
    let Some((left, right)) = word.split_once("hundert") else {
        return below_hundred(word);
    };
    let hundreds = if left.is_empty() { 1 } else { unit(left)? };
    Some(hundreds * 100 + rest(right, below_hundred)?)
}

/// The number that a single word says. Not "ein" and "eine", which are
/// articles nearly every time.
pub fn value(word: &str) -> Option<u64> {
    let word = &word
        .replace("dreissig", "dreißig")
        .replace("fuenf", "fünf")
        .replace("zwoelf", "zwölf");
    if word == "null" {
        return Some(0);
    }
    if let Some((left, right)) = word.split_once("tausend") {
        let thousands = match left {
            "" | "ein" => 1,
            // "hunderteintausend"
            _ => below_thousand(left).or_else(|| below_thousand(&format!("{left}s")))?,
        };
        return Some(thousands * 1_000 + rest(right, below_thousand)?);
    }
    // "neunzehnhundertvierundachtzig"
    let century = word.split_once("hundert").and_then(|(left, right)| {
        let left = small(left).filter(|n| (11..20).contains(n))?;
        Some(left * 100 + rest(right, below_hundred)?)
    });
    century.or_else(|| below_thousand(word))
}

fn is_million(word: &str) -> bool {
    has("million millionen milliarde milliarden", word)
}

/// What the words say, and the amount if it's a plain number.
fn read(words: &[&str], capital: &str) -> Option<(String, Option<u64>)> {
    if let Some(place) = words.iter().position(|w| is_million(w)) {
        let (before, after) = (&words[..place], &words[place + 1..]);
        let one = matches!(before, ["eine" | "ein"]);
        if after.is_empty() {
            let n = read(before, "")?.0;
            return Some((format!("{n} {capital}"), None));
        }
        let millions = if one { 1 } else { joined(before)? };
        let size = if words[place].starts_with("millia") {
            1_000_000_000
        } else {
            1_000_000
        };
        let n = millions * size + joined(after)?;
        return (millions < 1_000).then(|| (grouped(n, '.'), Some(n)));
    }
    if let Some(comma) = words.iter().position(|w| *w == "komma") {
        let whole = grouped(joined(&words[..comma])?, '.');
        return Some((format!("{whole},{}", decimals(&words[comma + 1..])?), None));
    }
    if words.contains(&"punkt") {
        let parts = words.split(|w| *w == "punkt").map(decimals);
        return Some((parts.collect::<Option<Vec<_>>>()?.join("."), None));
    }
    if let Some(n) = joined(words) {
        return Some((grouped(n, '.'), Some(n)));
    }
    let pieces: Option<Vec<u64>> = words.iter().map(|w| value(w)).collect();
    Some((dictated(&pieces?)?, None))
}

/// "eins vier" after a comma, or "vierzehn".
fn decimals(words: &[&str]) -> Option<String> {
    let digits = words.iter().map(|w| small(w).filter(|n| *n < 10));
    let digits: Option<Vec<u64>> = digits.collect();
    match digits.filter(|d| !d.is_empty()) {
        Some(digits) => Some(digits.iter().map(u64::to_string).collect()),
        None => match words {
            [word] => value(word).filter(|n| *n < 100).map(|n| n.to_string()),
            _ => None,
        },
    }
}

/// One number, also if it was written apart like "zwei hundert". Only next to
/// "hundert" and "tausend", because "vier zehn" isn't "vierzehn".
fn joined(words: &[&str]) -> Option<u64> {
    let big = ["hundert", "tausend"];
    let fits = words
        .windows(2)
        .all(|w| big.iter().any(|b| w[0].ends_with(b) || w[1].starts_with(b)));
    fits.then(|| value(&words.concat())).flatten()
}

pub fn runs(near: &Near, fine: &dyn Fn(usize) -> bool) -> Vec<Run> {
    let len = near.small.len();
    let is_one = |at: usize| {
        let Some(word) = near.small.get(at).filter(|_| fine(at)) else {
            return false;
        };
        is_million(word)
            || value(word).is_some() && (!near.is_name(at) || has("hundert tausend", word))
    };
    // "ein hundert", "eine Million zweihunderttausend" and "ein Uhr".
    let is_article = |at: usize| {
        let word = near.small[at].as_str();
        let next = near.after(at, 1);
        fine(at)
            && (word == "ein" && (has("hundert tausend uhr", next))
                || word == "eine" && is_million(next) && value(near.after(at, 2)).is_some())
    };
    let mut runs = Vec::new();
    let mut at = 0;
    while at < len {
        if !is_one(at) && !is_article(at) {
            at += 1;
            continue;
        }
        let from = at;
        at += 1;
        while at < len && near.joined(at - 1) {
            let between = has("komma punkt", &near.small[at])
                && near.joined(at - 1)
                && at + 1 < len
                && near.joined(at)
                && value(&near.small[at + 1]).is_some_and(|n| n < 100);
            if !(is_one(at) || between) {
                break;
            }
            at += 1;
        }
        let words: Vec<_> = near.small[from..at].iter().map(String::as_str).collect();
        let read = match words[..] {
            ["ein"] => Some(("1".to_owned(), Some(1))),
            _ => read(&words, near.words[at - 1].core),
        };
        let amount = read.as_ref().and_then(|(_, amount)| *amount);
        runs.push(Run {
            from,
            to: at,
            written: read.map(|(written, _)| written),
            amount,
            // "hundert Leute" and "tausend Dank" aren't counted.
            doubtful: matches!(words[..], ["null" | "eins" | "hundert" | "tausend"]),
        });
    }
    runs
}

/// "Gib acht", "das Mehl sieben", and "ein und zwanzig", whose "ein" isn't
/// found as a number.
pub fn is_a_verb(near: &Near, run: &Run) -> bool {
    let last = run.to - 1;
    let (prev, next) = (near.before(run.from, 1), near.after(last, 1));
    match run.amount {
        Some(8) => {
            let give = |word: &str| has("gib gibt gebt geben gegeben gebe gab gaben", word);
            // "Gib auf den Verkehr acht", but "Er gibt acht Leuten die Hand".
            let given = (1..6).any(|n| give(near.before(run.from, n)));
            let counts = !next.is_empty() && starts_big(near.words[run.to].core);
            // "sich in acht nehmen"
            let given = given || has("in außer", prev);
            given && !counts || give(next) || next == "zu" && give(near.after(last, 2))
        }
        Some(7) => {
            let thing = run.from > 0
                && !prev.is_empty()
                && starts_big(near.words[run.from - 1].core)
                && !near.starts_sentence(run.from - 1)
                && !has(AROUND.counted, prev);
            thing && (next.is_empty() || has("und oder", next)) || next == "sachen"
        }
        Some(20..100) => prev == "und" && near.before(run.from, 2) == "ein",
        _ => false,
    }
}

/// Up to a hundred, but not 1: that depends on what is counted.
pub fn spelled(n: u64) -> String {
    match n {
        0..20 => SMALL[n as usize].to_owned(),
        100 => "hundert".to_owned(),
        _ => {
            let ten = TENS[(n / 10 - 2) as usize];
            match n % 10 {
                0 => ten.to_owned(),
                1 => format!("einund{ten}"),
                one => format!("{}und{ten}", SMALL[one as usize]),
            }
        }
    }
}
