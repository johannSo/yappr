//! What the check has to know about words, in English and German.

use std::{collections::HashMap, ops::Range, sync::LazyLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Means nothing here and may go.
    Filler,
    /// Grammar puts it in, takes it out or swaps it for another one.
    Small,
    /// Who it's about. Only its case may change.
    Person,
    /// Turns the meaning around.
    Not,
    /// In digits or in words.
    Number,
    /// A name, an address or a German noun.
    Name,
    Plain,
}

#[derive(Debug, Clone)]
pub struct Word {
    /// Where the token with this word is. One token can have several, as "I'm".
    pub token: Range<usize>,
    /// Only its letters and digits, all small.
    pub text: String,
    /// What it's compared by.
    key: String,
    pub kind: Kind,
    /// There's a comma or a dash after it.
    pub pauses: bool,
    pub ends_sentence: bool,
    pub asks: bool,
    /// A number that is written as a word.
    spelled: bool,
    shares_token: bool,
}

const FILLERS: &str = "um uh uhm umm uhh erm hm hmm ah eh oh äh ähm öh öhm ähh ach \
    so well okay ok like basically literally actually \
    also naja na halt eben quasi sozusagen";
/// Only fillers when they stand alone between two pauses.
const FILLING_PHRASES: &[&str] = &["you know", "weißt du", "na ja", "i mean", "ich meine"];

const SMALL: &str = "a an the to of in on at for and that it 's \
    is are am was were be been being have has had having do does did done \
    der die das den dem des ein eine einen einem einer eines und dass zu \
    im am zum zur ins ans an auf es sich \
    ist sind bin bist war waren habe hast hat haben hatte hatten hab";
/// Nobody ends a sentence with one of these.
const OPEN: &str = "a an the to of in on at for and that with from by or but if because \
    is are am was were have has had do does did \
    will would can could should must may might want wanted going \
    der die das den dem des ein eine einen einem einer und dass zu im am zum zur an auf \
    mit von für bei aus oder aber wenn weil ob \
    ist sind bin war waren habe hat haben hatte hab \
    will wollte wollten kann konnte könnte muss musste soll sollte möchte würde werde wird";

const PERSONS: &[&str] = &[
    "i me my mine myself",
    "you your yours yourself",
    "he him his himself",
    "she her hers herself",
    "we us our ours ourselves",
    "they them their theirs themselves",
    "ich mich mir mein meine meinen meinem meiner meines",
    "du dich dir dein deine deinen deinem deiner deines",
    "er ihn ihm sein seine seinen seinem seiner seines",
    "sie ihnen ihr ihre ihren ihrem ihrer ihres",
    "wir uns unser unsere unseren unserem unserer unseres",
    "euch euer eure euren eurem eurer eures",
];

const NOTS: &str = "not no never nobody none nothing nowhere neither nor without \
    nicht nein nie niemals nichts nirgends weder ohne";

/// Verbs that change more than their ending.
const VERBS: &[&str] = &[
    "go goes went gone goed going",
    "buy buys bought buyed",
    "bring brings brought brung bringed",
    "think thinks thought thinked",
    "catch catches caught catched",
    "teach teaches taught teached",
    "see sees saw seen seed",
    "say says said",
    "pay pays paid payed",
    "make makes made making maked",
    "take takes took taken taking taked",
    "get gets got gotten getting",
    "give gives gave given giving gived",
    "come comes came coming comed",
    "become becomes became",
    "run runs ran running runned",
    "write writes wrote written writing writed",
    "speak speaks spoke spoken speaked",
    "break breaks broke broken breaked",
    "choose chooses chose chosen choosed",
    "drive drives drove driven driving drived",
    "eat eats ate eaten eated",
    "fall falls fell fallen falled",
    "feel feels felt feeled",
    "find finds found finded",
    "fly flies flew flown",
    "forget forgets forgot forgotten",
    "grow grows grew grown growed",
    "hold holds held holded",
    "keep keeps kept keeped",
    "know knows knew known knowed",
    "leave leaves left leaving leaved",
    "lose loses lost losing losed",
    "meet meets met meeted",
    "read reads readed",
    "ride rides rode ridden",
    "sell sells sold selled",
    "send sends sent sended",
    "sing sings sang sung",
    "sit sits sat sitting",
    "sleep sleeps slept sleeped",
    "spend spends spent spended",
    "stand stands stood standed",
    "swim swims swam swum",
    "tell tells told telled",
    "throw throws threw thrown throwed",
    "understand understands understood",
    "wear wears wore worn",
    "win wins won winned",
    "hear hears heard",
    "begin begins began begun",
    "drink drinks drank drunk",
    "this these",
    "that those",
    "man men mans",
    "woman women womans",
    "child children childs childrens",
    "person people persons",
    "gehen gehe gehst geht ging gingen gegangen geh",
    "kommen komme kommst kommt kam kamen gekommen komm",
    "nehmen nehme nimmst nimmt nahm nahmen genommen",
    "geben gebe gibst gibt gab gaben gegeben",
    "sehen sehe siehst sieht sah sahen gesehen",
    "essen esse isst aß aßen gegessen",
    "lesen lese liest las lasen gelesen",
    "helfen helfe hilfst hilft half halfen geholfen",
    "treffen treffe triffst trifft traf trafen getroffen",
    "finden finde findest findet fand fanden gefunden gefindet",
    "bringen bringe bringst bringt brachte brachten gebracht gebringt",
    "denken denke denkst denkt dachte dachten gedacht",
    "wissen weiß weißt wusste wussten gewusst",
    "schreiben schreibe schreibst schreibt schrieb schrieben geschrieben",
    "sprechen spreche sprichst spricht sprach sprachen gesprochen",
    "fahren fahre fährst fährt fuhr fuhren gefahren",
    "laufen laufe läufst läuft lief liefen gelaufen",
    "rufen rufe rufst ruft rief riefen gerufen",
    "liegen liege liegst liegt lag lagen gelegen",
    "stehen stehe stehst steht stand standen gestanden",
    "kaufen kaufe kaufst kauft kaufte kauften gekauft",
    "machen mache machst macht machte machten gemacht mach",
    "sagen sage sagst sagt sagte sagten gesagt",
];

const CORRECTIONS: &[&str] = &[
    "no",
    "no no",
    "no wait",
    "no sorry",
    "wait",
    "wait no",
    "sorry",
    "actually",
    "rather",
    "or rather",
    "or no",
    "well no",
    "oh no",
    "scratch that",
    "make that",
    "correction",
    "i mean",
    "i meant",
    "nein",
    "nein nein",
    "nein warte",
    "nein sorry",
    "nee",
    "nee warte",
    "ne",
    "ne warte",
    "warte",
    "sorry nein",
    "quatsch",
    "ach quatsch",
    "ach nein",
    "oder nein",
    "oder nee",
    "entschuldigung",
    "vielmehr",
    "besser gesagt",
    "korrektur",
    "moment",
    "stopp",
    "ich meine",
    "ich mein",
    "ich meinte",
];

const NUMBERS: &str = "zero one two three four five six seven eight nine ten eleven twelve \
    thirteen fourteen fifteen sixteen seventeen eighteen nineteen";
const TENS: &str = "twenty thirty forty fifty sixty seventy eighty ninety";
const GERMAN_NUMBERS: &str = "null eins zwei drei vier fünf sechs sieben acht neun zehn elf \
    zwölf dreizehn vierzehn fünfzehn sechzehn siebzehn achtzehn neunzehn";
const GERMAN_TENS: &str = "zwanzig dreißig vierzig fünfzig sechzig siebzig achtzig neunzig";

static KINDS: LazyLock<HashMap<&str, Kind>> = LazyLock::new(|| {
    let lists = [
        (FILLERS, Kind::Filler),
        (SMALL, Kind::Small),
        (NOTS, Kind::Not),
    ];
    let lists = lists.into_iter();
    lists
        .chain(PERSONS.iter().map(|p| (*p, Kind::Person)))
        .flat_map(|(list, kind)| list.split_whitespace().map(move |w| (w, kind)))
        .collect()
});

/// Which list of forms a word is in.
static FORMS: LazyLock<HashMap<&str, usize>> = LazyLock::new(|| {
    let lists = PERSONS.iter().chain(VERBS).enumerate();
    lists
        .flat_map(|(n, list)| list.split_whitespace().map(move |w| (w, n)))
        .collect()
});

static VALUES: LazyLock<HashMap<String, u32>> = LazyLock::new(|| {
    let mut values = HashMap::new();
    for (ones, tens, english) in [(NUMBERS, TENS, true), (GERMAN_NUMBERS, GERMAN_TENS, false)] {
        for (word, value) in ones.split_whitespace().zip(0..) {
            values.insert(word.to_owned(), value);
        }
        for (ten, value) in tens.split_whitespace().zip((20..).step_by(10)) {
            values.insert(ten.to_owned(), value);
            for (one, small) in ones.split_whitespace().zip(0..10).skip(1) {
                let word = if english {
                    format!("{ten}{one}")
                } else {
                    let one = if one == "eins" { "ein" } else { one };
                    format!("{one}und{ten}")
                };
                values.insert(word, value + small);
            }
        }
    }
    values
});

impl Word {
    pub fn same(&self, other: &Word) -> bool {
        self.key == other.key
    }

    pub fn is_small(&self) -> bool {
        self.kind == Kind::Small
    }

    /// Nothing about it may change, and it can't get lost on the way.
    pub fn is_exact(&self) -> bool {
        matches!(self.kind, Kind::Not | Kind::Number | Kind::Name)
    }

    /// Whether its token has no other word in it, as "I'm" has.
    pub fn is_alone(&self) -> bool {
        !self.shares_token
    }

    pub fn leaves_open(&self) -> bool {
        OPEN.split_whitespace().any(|w| w == self.key)
    }

    /// Whether it's the same word in another form, as "went" is of "go".
    pub fn form_of(&self, said: &Word) -> bool {
        let changes = |w: &Word| !matches!(w.kind, Kind::Filler | Kind::Not | Kind::Number);
        if self.same(said) {
            return true;
        }
        if !changes(self) || !changes(said) || self.has_digit() || said.has_digit() {
            return false;
        }
        let form = |w: &Word| FORMS.get(w.key.as_str()).copied();
        if form(self).is_some() && form(self) == form(said) {
            return true;
        }
        self.kind != Kind::Person
            && said.kind != Kind::Person
            && !is_address(&self.key)
            && !is_address(&said.key)
            && (other_ending(&said.key, &self.key)
                || said.kind == Kind::Plain && other_vowel(&said.key, &self.key))
    }

    fn has_digit(&self) -> bool {
        self.key.contains(|c: char| c.is_ascii_digit())
    }
}

/// "week" and "weeks", "Kunde" and "Kunden", "company" and "companies".
fn other_ending(a: &str, b: &str) -> bool {
    const ENDINGS: &[&str] = &[
        "", "s", "es", "ed", "d", "ing", "ly", "t", "st", "te", "ten", "e", "n", "en", "em", "er",
    ];
    let shared: usize = a
        .chars()
        .zip(b.chars())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    // The stem can end earlier than what they share: "gute" and "guten".
    let length = a[..shared].chars().count();
    let (a, b) = (&a[shared..], &b[shared..]);
    let known = |ending: &str| ENDINGS.contains(&ending);
    let y = |a: &str, b: &str| a == "y" && ["ies", "ied"].contains(&b);
    length >= 4 && (known(a) && known(b) || y(a, b) || y(b, a))
        || length == 3 && ["s", "es", "ed", "ing", "t", "st"].contains(&&*format!("{a}{b}"))
}

/// "verschiebt" and "verschoben". Short words are too often another word, as
/// "leben" and "lieben" are.
fn other_vowel(a: &str, b: &str) -> bool {
    let bones = |word: &str| -> String {
        let stem = ["en", "st", "te", "t", "e"]
            .iter()
            .find_map(|ending| word.strip_suffix(ending))
            .unwrap_or(word);
        stem.chars().filter(|c| !"aeiouäöüy".contains(*c)).collect()
    };
    a.chars().count() >= 7
        && b.chars().count() >= 7
        && a.chars().next() == b.chars().next()
        && bones(a) == bones(b)
}

fn is_address(word: &str) -> bool {
    let inside = |c: char| {
        let mut parts = word.split(c);
        parts.next().is_some_and(|p| !p.is_empty()) && parts.next().is_some_and(|p| !p.is_empty())
    };
    word.contains("://") || word.contains('@') || inside('.') || inside('/') || inside('_')
}

pub fn without_marks(token: &str) -> &str {
    token.trim_matches(is_mark)
}

fn is_mark(c: char) -> bool {
    c.is_ascii_punctuation() || "“”„‟‚‘’‛«»‹›…–—¿¡".contains(c)
}

/// The words of a text. Punctuation only shows in what comes after them.
pub fn of(text: &str) -> Vec<Word> {
    let mut words: Vec<Word> = Vec::new();
    let mut starts = true;
    for (start, token) in tokens(text) {
        let range = start..start + token.len();
        // A sign of money or a plus is part of what it stands at.
        let edge = |c: char| is_mark(c) && !"$%+#&".contains(c);
        let mut core = token.trim_matches(edge);
        let minus = |token: &str| {
            token
                .strip_prefix('-')
                .is_some_and(|t| t.starts_with(|c: char| c.is_ascii_digit()))
        };
        if minus(token) {
            core = token.trim_end_matches(edge);
        }
        let tail = &token[token.trim_end_matches(is_mark).len()..];
        let ends = tail.contains(['.', '!', '?', '…']);
        let before = words.len();
        if token.contains(|c: char| !is_mark(c)) {
            split(core, &range, starts, &mut words);
        }
        if words.len() > before + 1 {
            words[before..]
                .iter_mut()
                .for_each(|w| w.shares_token = true);
        }
        if words.len() == before {
            // Only a mark, such as a dash with spaces around it.
            if let Some(last) = words.last_mut() {
                last.token.end = range.end;
                last.pauses |= token.contains(['-', '–', '—', ',']);
            }
        }
        if let Some(last) = words.last_mut() {
            last.pauses |= tail.contains([',', ';', ':', '-', '–', '—', '…']) || tail == "...";
            last.ends_sentence |= ends;
            last.asks |= tail.contains('?');
            starts = last.ends_sentence;
        }
    }
    let mut words = joined(words);
    mark_phrases(&mut words);
    words
}

fn tokens(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.split_whitespace()
        .map(|token| (token.as_ptr() as usize - text.as_ptr() as usize, token))
}

fn split(core: &str, token: &Range<usize>, starts: bool, words: &mut Vec<Word>) {
    let mut add = |key: &str, kind: Kind| {
        words.push(Word {
            token: token.clone(),
            text: key.chars().filter(|c| c.is_alphanumeric()).collect(),
            key: key.to_owned(),
            kind,
            pauses: false,
            ends_sentence: false,
            asks: false,
            spelled: false,
            shares_token: false,
        });
    };
    if is_address(core) && !core.starts_with(|c: char| c.is_ascii_digit() || "$€£+".contains(c))
    {
        // Large and small letters can make a difference in here.
        add(core, Kind::Name);
        return;
    }
    let small = core.to_lowercase().replace('’', "'");
    let digits = small.contains(|c: char| c.is_ascii_digit());
    let unit = |c: char| match c {
        '€' => Some("euro"),
        '$' => Some("dollar"),
        '£' => Some("pound"),
        '%' => Some("percent"),
        _ => None,
    };
    if digits && small.starts_with(|c: char| c.is_ascii_digit() || "$€£+-".contains(c)) {
        let number = small.trim_start_matches(|c| unit(c).is_some());
        let sign = small.chars().next().and_then(unit);
        let end = number
            .rfind(|c: char| c.is_ascii_digit())
            .map_or(0, |at| at + 1);
        let end = number
            .find(char::is_alphabetic)
            .filter(|at| *at < end)
            .map_or(end, |_| number.len());
        let (number, rest) = number.split_at(end);
        add(&plain_number(number), Kind::Number);
        // It's said after the number, wherever it's written.
        if let Some(unit) = sign {
            add(unit, Kind::Plain);
        }
        match rest {
            "" | "st" | "nd" | "rd" | "th" => {}
            _ => {
                let mut signs = rest.chars();
                match (signs.next().and_then(unit), signs.next()) {
                    (Some(unit), None) => add(unit, Kind::Plain),
                    _ => add(rest, Kind::Plain),
                }
            }
        }
        return;
    }
    if let Some(value) = VALUES.get(&small.replace('-', "")) {
        add(&value.to_string(), Kind::Number);
        words
            .iter_mut()
            .next_back()
            .into_iter()
            .for_each(|w| w.spelled = true);
        return;
    }
    let name = |word: &str| {
        let capital = core.starts_with(char::is_uppercase);
        let known = KINDS.get(word).copied();
        // English writes "I" large everywhere, German "Sie".
        known.unwrap_or(if digits || capital && !starts {
            Kind::Name
        } else {
            Kind::Plain
        })
    };
    match small.as_str() {
        "cannot" | "can't" => {
            add("can", Kind::Plain);
            add("not", Kind::Not);
            return;
        }
        "won't" => {
            add("will", Kind::Plain);
            add("not", Kind::Not);
            return;
        }
        "gonna" => {
            add("going", Kind::Plain);
            add("to", Kind::Small);
            return;
        }
        "wanna" => {
            add("want", Kind::Plain);
            add("to", Kind::Small);
            return;
        }
        "€" | "euros" => return add("euro", Kind::Plain),
        "$" | "dollars" => return add("dollar", Kind::Plain),
        "£" | "pounds" => return add("pound", Kind::Plain),
        "%" | "prozent" => return add("percent", Kind::Plain),
        _ => {}
    }
    for (ending, word, kind) in [
        ("n't", "not", Kind::Not),
        ("'s", "'s", Kind::Small),
        ("'re", "are", Kind::Small),
        ("'m", "am", Kind::Small),
        ("'ve", "have", Kind::Small),
        ("'ll", "will", Kind::Plain),
    ] {
        if let Some(base) = small.strip_suffix(ending).filter(|b| !b.is_empty()) {
            add(base, name(base));
            add(word, kind);
            return;
        }
    }
    for (stem, endings) in [("kein", "e en em er es"), ("niemand", "en em")] {
        let rest = small.strip_prefix(stem);
        if rest.is_some_and(|r| r.is_empty() || endings.split(' ').any(|e| e == r)) {
            return add(stem, Kind::Not);
        }
    }
    add(&small, name(&small));
}

/// "1,250" and "1.250" are 1250. "2.4.1" and "15:30" stay.
fn plain_number(number: &str) -> String {
    let mut groups = number.split([',', '.']);
    let first = groups.next().unwrap_or_default();
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    let mut rest = groups.peekable();
    let grouped = (1..=3).contains(&first.len())
        && digits(first)
        && rest.peek().is_some()
        && rest.all(|g| g.len() == 3 && digits(g));
    if grouped {
        number.replace([',', '.'], "")
    } else {
        number.to_owned()
    }
}

/// Puts numbers together that are only written apart: "030 123" and "twenty
/// five".
fn joined(words: Vec<Word>) -> Vec<Word> {
    let mut joined: Vec<Word> = Vec::with_capacity(words.len());
    for word in words {
        let digits = |w: &Word| {
            w.kind == Kind::Number && w.key.bytes().all(|b| b.is_ascii_digit() || b == b'+')
        };
        match joined.last_mut() {
            Some(last)
                if digits(last)
                    && digits(&word)
                    && !last.pauses
                    && !last.ends_sentence
                    && last.spelled == word.spelled =>
            {
                let (a, b) = (last.key.parse::<u32>(), word.key.parse::<u32>());
                match (word.spelled, a, b) {
                    (true, Ok(ten), Ok(one))
                        if ten >= 20 && ten % 10 == 0 && (1..10).contains(&one) =>
                    {
                        last.key = (ten + one).to_string();
                    }
                    (true, ..) => {
                        joined.push(word);
                        continue;
                    }
                    (false, ..) => last.key.push_str(&word.key),
                }
                last.text = last.key.clone();
                last.token.end = word.token.end;
                last.pauses = word.pauses;
                last.ends_sentence = word.ends_sentence;
                last.asks = word.asks;
            }
            _ => joined.push(word),
        }
    }
    joined
}

fn mark_phrases(words: &mut [Word]) {
    for phrase in FILLING_PHRASES {
        let length = phrase.split(' ').count();
        for at in 0..words.len().saturating_sub(length - 1) {
            let here = &words[at..at + length];
            let alone = (at == 0 || words[at - 1].pauses || words[at - 1].ends_sentence)
                && here.last().is_some_and(|w| w.pauses);
            if alone && here.iter().map(|w| w.key.as_str()).eq(phrase.split(' ')) {
                words[at..at + length]
                    .iter_mut()
                    .for_each(|w| w.kind = Kind::Filler);
            }
        }
    }
}

/// How many words from the first one on say that what came before was wrong.
/// `paused` is whether there was a pause before them.
pub fn correction(words: &[Word], paused: bool) -> usize {
    let mut length = 0;
    loop {
        let rest = &words[length..];
        let paused = paused || length > 0;
        let found = CORRECTIONS
            .iter()
            .filter(|phrase| {
                let count = phrase.split(' ').count();
                rest.len() > count
                    && rest
                        .iter()
                        .map(|w| &*w.key)
                        .take(count)
                        .eq(phrase.split(' '))
                    && (paused || rest[count - 1].pauses || count > 1)
            })
            .map(|phrase| phrase.split(' ').count())
            .max();
        match found {
            Some(count) => length += count,
            // "no, uh, sorry": what's between two of them belongs to it.
            None if length > 0 && rest.first().is_some_and(|w| w.kind == Kind::Filler) => {
                length += 1;
            }
            None => return length,
        }
    }
}

/// Whether a text is in a language the check knows. In another one it couldn't
/// tell a filler from a "not".
pub fn is_known_language(words: &[Word]) -> bool {
    const FOREIGN: usize = 6;
    let known = words
        .iter()
        .filter(|w| w.kind != Kind::Filler && w.kind != Kind::Number)
        .filter(|w| KINDS.contains_key(&*w.key) || FORMS.contains_key(&*w.key) || w.leaves_open())
        .count();
    // Every sentence has some small words. A short one may have none.
    known * FOREIGN >= words.len() && (known > 0 || words.len() < FOREIGN)
}
