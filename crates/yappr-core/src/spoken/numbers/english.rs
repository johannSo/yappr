//! English number words.

use super::{Around, Near, Run, dictated, grouped, has};

pub const AROUND: Around = Around {
    units: "percent degree degrees o'clock o’clock am pm a.m p.m euro euros dollar dollars cent \
            cents kilometer kilometers kilometre kilometres kilo kilos kilogram kilograms gram grams \
            centimeter centimeters centimetre millimeter millimeters millimetre megabyte megabytes \
            gigabyte gigabytes terabyte terabytes watt watts volt volts liter liters litre litres",
    counted: "page step chapter room version level item part phase figure section question option \
              type gate platform track volume episode season grade unit channel table slide exercise \
              task tier lesson line stage",
    sums: "to through plus minus times",
    clock: "past after before till",
    not_before: "first second third fourth fifth sixth seventh eighth ninth tenth half halves thirds \
                 quarter quarters fourths fifths sixths sevenths eighths ninths tenths hundredths \
                 past vision twenties thirties forties fifties sixties seventies eighties nineties",
    not_after: "no half quarter high cloud double triple square",
    someone: "the you us them these those all other we",
    small_words: "are is were was will would can could should have has had of and or in on at to for \
                  with but if when that who as so do did don't then than not from by we i you they",
    articles: "the a an that this",
};

const SMALL: [&str; 20] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];

const TENS: [&str; 8] = [
    "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];

fn small(word: &str) -> Option<u64> {
    let place = SMALL.iter().position(|w| *w == word)?;
    Some(place as u64)
}

fn tens(word: &str) -> Option<u64> {
    let place = TENS.iter().position(|w| *w == word)?;
    Some(20 + 10 * place as u64)
}

fn scale(word: &str) -> Option<u64> {
    Some(match word {
        "thousand" => 1_000,
        "million" => 1_000_000,
        "billion" => 1_000_000_000,
        "trillion" => 1_000_000_000_000,
        _ => return None,
    })
}

fn is_atom(word: &str) -> bool {
    small(word).is_some() || tens(word).is_some() || scale(word).is_some() || word == "hundred"
}

/// "three" and "twenty-three".
pub fn is_number(word: &str) -> bool {
    word.split('-').all(is_atom)
}

/// Up to 99, and how many words it took.
fn below_hundred(atoms: &[&str]) -> Option<(u64, usize)> {
    let first = atoms.first()?;
    if let Some(n) = small(first).filter(|n| *n > 0) {
        return Some((n, 1));
    }
    let ten = tens(first)?;
    let one = atoms.get(1).and_then(|w| small(w));
    match one.filter(|n| (1..10).contains(n)) {
        Some(one) => Some((ten + one, 2)),
        None => Some((ten, 1)),
    }
}

fn below_thousand(atoms: &[&str]) -> Option<(u64, usize)> {
    let (first, mut used) = below_hundred(atoms)?;
    if atoms.get(used) != Some(&"hundred") {
        return Some((first, used));
    }
    // "nineteen hundred", but not "ten hundred" or "thirty hundred".
    if first == 10 || first > 19 {
        return None;
    }
    used += 1;
    let and = usize::from(atoms.get(used) == Some(&"and"));
    match below_hundred(&atoms[used + and..]) {
        // "one hundred and two thousand" is 102,000, "and two hundred" isn't one.
        Some((rest, more)) => Some((first * 100 + rest, used + and + more)),
        None if and == 1 => None,
        None => Some((first * 100, used)),
    }
}

fn cardinal(atoms: &[&str]) -> Option<u64> {
    if atoms == ["zero"] {
        return Some(0);
    }
    let (mut total, mut at, mut last) = (0, 0, u64::MAX);
    loop {
        let (group, used) = below_thousand(&atoms[at..])?;
        at += used;
        let Some(next) = atoms.get(at) else {
            return Some(total + group);
        };
        let scale = scale(next).filter(|s| *s < last && group < 1000)?;
        total += group * scale;
        last = scale;
        at += 1;
        match atoms.get(at) {
            None => return Some(total),
            Some(&"and") => {
                let (rest, used) = below_hundred(&atoms[at + 1..])?;
                return (at + 1 + used == atoms.len()).then_some(total + rest);
            }
            Some(_) => {}
        }
    }
}

/// "nineteen eighty-four". `prev` can say that it's about time.
fn year(atoms: &[&str], prev: &str) -> Option<u64> {
    let (century, rest) = atoms.split_first()?;
    let century = small(century).or_else(|| tens(century))?;
    if !(17..=20).contains(&century) {
        return None;
    }
    if let ["oh", one] = rest {
        let one = small(one).filter(|n| (1..10).contains(n))?;
        return Some(century * 100 + one);
    }
    let (rest, used) = below_hundred(rest)?;
    if used + 1 != atoms.len() || rest < 10 {
        return None;
    }
    // "twenty thirty people" are twenty or thirty, and "twenty twenty" is how
    // well someone sees.
    let close = rest == century + 1 || (century, rest) == (20, 20) || (century, rest) == (20, 30);
    let time = "in since until by year from before after late early mid spring summer autumn winter \
                january february march april may june july august september october november december";
    (!close || has(time, prev)).then_some(century * 100 + rest)
}

/// "three point five", "two point zero point one".
fn with_points(atoms: &[&str]) -> Option<String> {
    let (atoms, big) = match atoms.split_last() {
        Some((last, rest)) if scale(last).is_some_and(|s| s > 1_000) => (rest, Some(*last)),
        _ => (atoms, None),
    };
    let parts: Vec<_> = atoms.split(|a| *a == "point").collect();
    let (first, rest) = parts.split_first()?;
    let mut out = grouped(cardinal(first)?, ',');
    for part in rest {
        let single = part.iter().map(|w| match *w {
            "oh" => Some(0),
            w => small(w).filter(|n| *n < 10),
        });
        let digits: Option<Vec<u64>> = single.collect();
        out.push('.');
        match digits.filter(|d| !d.is_empty()) {
            Some(digits) => digits.iter().for_each(|d| out.push_str(&d.to_string())),
            None => out.push_str(&cardinal(part).filter(|n| *n < 100)?.to_string()),
        }
    }
    Some(match big {
        Some(big) if rest.len() == 1 => format!("{out} {big}"),
        Some(_) => return None,
        None => out,
    })
}

/// "seven thirty", if something says that it's a time.
fn time(atoms: &[&str], next: &str) -> Option<String> {
    if !has("am pm a.m p.m", next) {
        return None;
    }
    let (hour, rest) = atoms.split_first()?;
    let hour = small(hour).filter(|h| (1..=12).contains(h))?;
    let minute = match rest {
        ["oh", one] => small(one).filter(|n| (1..10).contains(n))?,
        _ => {
            let (minute, used) = below_hundred(rest)?;
            (used == rest.len() && (10..60).contains(&minute)).then_some(minute)?
        }
    };
    Some(format!("{hour}:{minute:02}"))
}

/// Digits and tens, for a number that is read out.
fn pieces(atoms: &[&str]) -> Option<Vec<u64>> {
    let mut pieces = Vec::new();
    let mut at = 0;
    while at < atoms.len() {
        if ["oh", "zero"].contains(&atoms[at]) {
            pieces.push(0);
            at += 1;
            continue;
        }
        let (n, used) = below_hundred(&atoms[at..])?;
        pieces.push(n);
        at += used;
    }
    Some(pieces)
}

/// What the words say, and the amount if it's a plain number.
fn read(atoms: &[&str], prev: &str, next: &str) -> Option<(String, Option<u64>)> {
    if atoms.contains(&"point") {
        return Some((with_points(atoms)?, None));
    }
    if let Some(n) = cardinal(atoms) {
        let (last, rest) = atoms.split_last()?;
        let short = scale(last)
            .filter(|s| *s > 1_000)
            .and_then(|_| cardinal(rest));
        let written = match short {
            Some(n) if n < 1_000 => format!("{n} {last}"),
            _ => grouped(n, ','),
        };
        return Some((written, Some(n)));
    }
    year(atoms, prev)
        .map(|n| n.to_string())
        .or_else(|| time(atoms, next))
        .or_else(|| dictated(&pieces(atoms)?))
        .map(|written| (written, None))
}

pub fn runs(near: &Near, fine: &dyn Fn(usize) -> bool) -> Vec<Run> {
    let len = near.small.len();
    let is_one =
        |at: usize| at < len && fine(at) && is_number(&near.small[at]) && !near.is_name(at);
    let mut runs = Vec::new();
    let mut at = 0;
    while at < len {
        if !is_one(at) {
            at += 1;
            continue;
        }
        let from = at;
        at += 1;
        while at < len && near.joined(at - 1) {
            let word = near.small[at].as_str();
            let more = at + 1 < len && near.joined(at) && is_one(at + 1);
            let after_hundred = near.small[at - 1]
                .rsplit('-')
                .next()
                .is_some_and(|w| w == "hundred" || scale(w).is_some());
            let inside = match word {
                "point" => more || near.after(at, 1) == "oh",
                "oh" => true,
                "and" => more && after_hundred,
                _ => is_one(at),
            };
            if !inside {
                break;
            }
            at += 1;
        }
        // "nine, oh" and the like.
        while at > from + 1 && near.small[at - 1] == "oh" {
            at -= 1;
        }
        add(near, from, at, &mut runs);
    }
    runs
}

/// "a hundred and five chairs". "a hundred" alone is only a way to say many, and
/// "a hundred and five page report" would lose its article.
fn with_article(near: &Near, from: usize, to: usize) -> Option<Run> {
    let next = near.after(to - 1, 1);
    let counts = next.is_empty()
        || next.ends_with('s')
        || has("people men women children percent euro", next)
        || has(AROUND.small_words, next);
    let hundred = has("hundred thousand", &near.small[from]) && to > from + 1;
    if !hundred || !counts || near.before(from, 1) != "a" {
        return None;
    }
    let mut atoms = vec!["one"];
    atoms.extend(near.small[from..to].iter().flat_map(|w| w.split('-')));
    let (written, amount) = read(&atoms, near.before(from, 2), next)?;
    Some(Run {
        from: from - 1,
        to,
        written: Some(written),
        amount: Some(amount?),
        doubtful: false,
    })
}

fn add(near: &Near, from: usize, to: usize, runs: &mut Vec<Run>) {
    if let Some(run) = with_article(near, from, to) {
        runs.push(run);
        return;
    }
    let atoms = |from: usize, to: usize| -> Vec<&str> {
        near.small[from..to]
            .iter()
            .flat_map(|w| w.split('-'))
            .collect()
    };
    let (prev, next) = (near.before(from, 1), near.after(to - 1, 1));
    let said = |from: usize, to: usize| {
        let read = read(&atoms(from, to), prev, next);
        let amount = read.as_ref().and_then(|(_, amount)| *amount);
        Run {
            from,
            to,
            written: read.map(|(written, _)| written),
            amount,
            doubtful: amount.is_some_and(|n| n < 2),
        }
    };
    let whole = said(from, to);
    // "between one hundred and two hundred"
    let two = prev == "between" && !(next == "and" && is_number(near.after(to - 1, 2)));
    if whole.written.is_none() || two {
        let ands = (from + 1..to.saturating_sub(1)).filter(|i| near.small[*i] == "and");
        for and in ands {
            let (left, right) = (said(from, and), said(and + 1, to));
            if left.written.is_some() && right.written.is_some() {
                runs.extend([left, right]);
                return;
            }
        }
    }
    runs.push(whole);
}

/// Up to a hundred.
pub fn spelled(n: u64) -> String {
    match n {
        0..20 => SMALL[n as usize].to_owned(),
        100 => "one hundred".to_owned(),
        _ => {
            let ten = TENS[(n / 10 - 2) as usize];
            match n % 10 {
                0 => ten.to_owned(),
                one => format!("{ten}-{}", SMALL[one as usize]),
            }
        }
    }
}
