//! "new line", "at sign" and "underscore" become what they name.
//!
//! The names are ordinary words too, so each is looked at with its neighbours:
//! "a new line of products" talks about one and "first new line second" wants
//! one. English and German names both work in either language, because people
//! who speak German say "Slash" and "Underscore" as well.

use super::{Word, capitalised, ends_sentence, has, starts_big, words};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Symbol {
    /// One line break, or two for a paragraph.
    Break(&'static str),
    /// Nothing goes between it and the words around it.
    Join(&'static str),
    At,
    /// Only inside addresses and file names: "dot" and "minus" are too common.
    Dot,
    Minus,
    Hash,
    /// A space on both sides.
    Between(&'static str),
    Open(&'static str),
    Close(&'static str),
    /// Belongs to the word before it.
    After(&'static str),
    Percent,
}

use Symbol::*;

/// What a name stands for. Small letters, with spaces between the words.
fn named(name: &str) -> Option<Symbol> {
    Some(match name {
        "new line" | "newline" | "neue zeile" => Break("\n"),
        "new paragraph" | "neuer absatz" => Break("\n\n"),
        "at sign" | "at symbol" | "@ sign" | "@ symbol" => At,
        "at zeichen" | "atzeichen" | "ät zeichen" | "@ zeichen" | "klammeraffe" => At,
        "underscore" | "underscore sign" | "unterstrich" => Join("_"),
        "slash" | "forward slash" | "slash sign" | "schrägstrich" => Join("/"),
        "backslash" | "back slash" | "backward slash" => Join("\\"),
        "hyphen" | "bindestrich" => Join("-"),
        "colon slash slash" | "doppelpunkt slash slash" => Join("://"),
        "doppelpunkt schrägstrich schrägstrich" => Join("://"),
        "dot" | "punkt" => Dot,
        "minus" => Minus,
        "hashtag" | "hash sign" | "raute" | "rautezeichen" => Hash,
        // "Buchstaben und Zeichen" are two words, so the hyphen has to be there.
        "ampersand" | "und-zeichen" | "undzeichen" | "kaufmännisches und" => Between("&"),
        "plus sign" | "pluszeichen" | "plus zeichen" => Between("+"),
        "equals sign" | "equal sign" | "gleichheitszeichen" => Between("="),
        "asterisk" | "sternchen" => Between("*"),
        "open bracket" | "open parenthesis" | "open paren" | "klammer auf" => Open("("),
        "runde klammer auf" => Open("("),
        "close bracket" | "close parenthesis" | "close paren" | "klammer zu" => Close(")"),
        "runde klammer zu" => Close(")"),
        "open square bracket" | "eckige klammer auf" => Open("["),
        "close square bracket" | "eckige klammer zu" => Close("]"),
        "open curly bracket" | "open brace" | "open curly brace" => Open("{"),
        "geschweifte klammer auf" => Open("{"),
        "close curly bracket" | "close brace" | "close curly brace" => Close("}"),
        "geschweifte klammer zu" => Close("}"),
        "open quote" | "open quotes" | "open quotation mark" | "open quotation marks" => Open("\""),
        "anführungszeichen auf" | "anführungszeichen unten" => Open("\""),
        "close quote" | "close quotes" | "close quotation mark" | "close quotation marks" => {
            Close("\"")
        }
        "anführungszeichen zu" | "anführungszeichen oben" => Close("\""),
        "question mark" | "fragezeichen" => After("?"),
        "exclamation mark" | "exclamation point" | "ausrufezeichen" => After("!"),
        "semicolon" | "semikolon" | "strichpunkt" => After(";"),
        "percent sign" | "prozentzeichen" | "prozent zeichen" => Percent,
        _ => return None,
    })
}

/// After one of these the name is what is talked about: "a new line".
const ARTICLES: &str = "\
    a an the this that these those my your his her its our their whose each every another \
    any some which what ein eine einen einem einer eines der die das den dem des dieser \
    diese dieses diesen diesem jede jeder jedes jeden jedem kein keine keinen keinem keiner \
    mein meine meinen meinem meiner dein deine deinen deinem deiner sein seine seinen seinem \
    seiner ihr ihre ihren ihrem ihrer unser unsere unseren unserem unserer euer eure welche \
    welcher welches am im vom zum zur beim ins ans";

/// The same for most symbols.
const DESCRIBING: &str = "\
    no one first second third next last same single double extra whole entire brand blank \
    empty big huge large more missing inverted final bold damn red nächste nächsten erste \
    ersten letzte letzten andere anderen großes großen mehr viele weniger fehlende fehlendes \
    doppelte doppelten";

const COUNTS: &str = "\
    one two three four five six seven eight nine ten zwei drei vier fünf sechs sieben acht \
    neun zehn mehrere viele einige";

const AND: &str = "and or und oder";

const PREPOSITIONS: &str = "\
    with without by per via as for of between in into on from after before to mit ohne als \
    für durch zwischen auf nach vor bei von";

/// Before one of these the name is what is talked about.
const ABOUT_IT: &str = "\
    is are was were isn't character characters key keys symbol symbols sign signs ist sind war \
    werden wird muss soll fehlt taste zeichen";

/// "Add new line" asks someone else for one.
const VERBS: &str = "\
    add adds added adding insert inserts inserted start starts started begin begins press \
    pressed use uses used using write writes type typed put make makes create creates \
    created delete remove removed say says said saying call called want wants need needs see \
    enter launch launches launched launching introduce introduces introduced offer offers \
    offered opened expect expected like is are was were füge fügt setze setz setzt mach \
    mache macht schreib schreibe schreibt tippe drücke drück lösche brauche braucht brauchen \
    beginne beginnt nimm nehme sage sag sagt sagen heißt heißen ist sind war word wort zeichen character key mark";

const MODALS: &str = "\
    to will would can could might may must should shall please not didn't don't doesn't \
    won't can't didn’t don’t doesn’t won’t can’t then zu bitte";

const PRONOUNS: &str = "i you he she it we they him her them his ich du er sie es wir ihr ihm ihn";

/// A path starts after one of these, so "/" gets a space before it.
const BEFORE_A_PATH: &str = "\
    cd ls cat rm open edit see under visit at run is and or use type say write enter folder \
    directory path file öffne unter aus im ist ordner verzeichnis pfad datei";

/// What it takes for "dot" to be one: "example dot com", "readme dot md".
const ENDINGS: &str = "\
    com org de io dev ai eu uk ch edu gov txt md pdf rs py js ts json toml yaml yml html css \
    sh exe zip png jpg csv docx xlsx";

/// A name that was found, and whether it's a command.
#[derive(Debug, Clone, Copy)]
struct Found {
    at: usize,
    len: usize,
    symbol: Symbol,
    /// Part of an address, where the punctuation is the model's guess.
    in_address: bool,
    /// Said between other symbols, as only someone who spells does.
    in_chain: bool,
}

impl Found {
    fn end(&self) -> usize {
        self.at + self.len
    }

    fn joins(&self) -> bool {
        matches!(self.symbol, Join(_) | At | Dot | Minus)
    }
}

/// Puts the symbols in. A text without any comes back as it was.
pub fn write(text: &str) -> String {
    let (words, tail) = words(text);
    let small: Vec<String> = words.iter().map(|w| w.core.to_lowercase()).collect();
    let mut found = find(&words, &small);
    let addresses = addresses(&words, &small, &mut found);
    found.retain(|f| f.in_address || !matches!(f.symbol, Dot | Minus));
    for i in 0..found.len() {
        let next_to = |a: &Found, b: &Found| a.joins() && b.joins() && b.at == a.end() + 1;
        found[i].in_chain = found[i].in_address
            || i > 0 && next_to(&found[i - 1], &found[i])
            || found.get(i + 1).is_some_and(|n| next_to(&found[i], n));
    }
    let commands = commands(&words, &small, &found);
    if commands.is_empty() {
        return text.to_owned();
    }
    put_together(&words, &small, tail, &commands, &addresses)
}

/// Every name in the text, the longest one at each place.
fn find(words: &[Word], small: &[String]) -> Vec<Found> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < words.len() {
        let longest = (1..=3.min(words.len() - at)).rev().find_map(|len| {
            let inside = &words[at..at + len];
            let whole = inside[..len - 1].iter().all(|w| w.trail.is_empty())
                && inside[1..]
                    .iter()
                    .all(|w| w.lead.is_empty() && !w.gap.contains('\n'));
            // In quotes it's certainly talked about.
            let bare = inside[0].lead.is_empty()
                && inside[len - 1].trail.chars().all(|c| ".,:;!?…".contains(c));
            if !whole || !bare {
                return None;
            }
            let name = small[at..at + len].join(" ");
            let symbol = named(&name).or_else(|| named(&name.replace('-', " ")))?;
            Some(Found {
                at,
                len,
                symbol,
                in_address: false,
                in_chain: false,
            })
        });
        at += longest.map_or(1, |f| f.len);
        found.extend(longest);
    }
    found
}

/// Marks the symbols that are part of an address, a file name or a version, and
/// says which words mail addresses are made of.
fn addresses(
    words: &[Word],
    small: &[String],
    found: &mut [Found],
) -> Vec<std::ops::RangeInclusive<usize>> {
    let starting = |found: &[Found], at: usize| found.iter().position(|f| f.at == at);
    let ending = |found: &[Found], at: usize| found.iter().position(|f| f.end() == at);
    let free = |found: &[Found], at: usize| {
        at < words.len() && !found.iter().any(|f| (f.at..f.end()).contains(&at))
    };
    // A model that hears pauses puts commas, or a full stop after each piece.
    let loose = |at: usize| matches!(words[at].trail, "" | "," | ".");
    let label = |at: usize| {
        !has(ARTICLES, &small[at])
            && !has(PREPOSITIONS, &small[at])
            && !has(PRONOUNS, &small[at])
            && !has(VERBS, &small[at])
    };

    let mut mails = Vec::new();
    for i in 0..found.len() {
        if found[i].symbol != At || !free(found, found[i].end()) {
            continue;
        }
        let mut parts = vec![i];
        let mut last = found[i].end();
        let mut dotted = known_ending(&small[last]).is_some();
        while loose(last)
            && let Some(next) = starting(found, last + 1)
            && matches!(found[next].symbol, Dot | Minus | Join("-"))
            && free(found, found[next].end())
        {
            dotted |= found[next].symbol == Dot;
            parts.push(next);
            last = found[next].end();
        }
        if !dotted {
            continue;
        }
        let mut first = found[i].at;
        if first > 0 && free(found, first - 1) && loose(first - 1) && label(first - 1) {
            first -= 1;
            while let Some(before) = ending(found, first)
                && matches!(found[before].symbol, Dot | Minus | Join("-" | "_"))
                && found[before].at > 0
                && free(found, found[before].at - 1)
                && loose(found[before].at - 1)
                && label(found[before].at - 1)
            {
                parts.push(before);
                first = found[before].at - 1;
            }
        }
        for part in parts {
            found[part].in_address = true;
        }
        mails.push(first..=last);
    }

    for i in 0..found.len() {
        let dot = found[i];
        if dot.symbol != Dot || dot.in_address || dot.at == 0 {
            continue;
        }
        if !free(found, dot.at - 1) || !free(found, dot.end()) || !label(dot.at - 1) {
            continue;
        }
        let digits = |at: usize| small[at].bytes().all(|b| b.is_ascii_digit() || b == b'.');
        let bare = |at: usize| matches!(words[at].trail, "" | ",");
        let mut parts = vec![i];
        let mut last = dot.end();
        let mut whole = has(ENDINGS, &small[last]) || digits(dot.at - 1) && digits(last);
        while !whole
            && bare(last)
            && let Some(next) = starting(found, last + 1)
            && found[next].symbol == Dot
            && free(found, found[next].end())
        {
            parts.push(next);
            last = found[next].end();
            whole = has(ENDINGS, &small[last]);
        }
        if whole && bare(dot.at - 1) && bare(dot.at) {
            for part in parts {
                found[part].in_address = true;
            }
        }
    }
    mails
}

/// What comes after the last dot, if that makes a word the name of a website.
fn known_ending(word: &str) -> Option<&str> {
    let (name, ending) = word.rsplit_once('.')?;
    let fine = !name.is_empty() && ending.len() > 1 && ending.chars().all(char::is_alphabetic);
    fine.then_some(ending)
}

/// The names that are meant as commands.
fn commands(words: &[Word], small: &[String], found: &[Found]) -> Vec<Found> {
    let mut commands: Vec<Found> = Vec::new();
    // Where the last name ends that is only talked about.
    let mut talked_about = None;
    for f in found {
        // "a hyphen, semicolon or question mark" is a list of names.
        let in_a_list = talked_about.is_some_and(|end: usize| match &small[end..f.at] {
            [] => words[end - 1].trail == ",",
            [word] => has(AND, word),
            _ => false,
        });
        let after_command = commands.last().is_some_and(|c| c.end() == f.at);
        // One that closes what was opened, or opens what gets closed.
        let in_pair = match f.symbol {
            Open(s) => found.iter().any(|c| {
                let between = small.get(f.end()..c.at).unwrap_or_default();
                let only_and = matches!(between, [word] if has(AND, word));
                matches!(c.symbol, Close(c) if closes(c) == s) && !between.is_empty() && !only_and
            }),
            Close(s) => {
                let count = |symbol| commands.iter().filter(|c| c.symbol == symbol).count();
                count(Open(closes(s))) > count(Close(s))
            }
            _ => false,
        };
        let meant = || is_meant(f, words, small, found, after_command, in_pair);
        if !in_a_list && (f.in_address || meant()) {
            commands.push(*f);
        } else {
            talked_about = Some(f.end());
        }
    }
    commands
}

/// "a slash b", where "a" isn't an article.
fn are_letters(prev: &str, next: &str) -> bool {
    prev == "a" && next.len() == 1 && next != "i"
}

/// What opens the bracket that this one closes.
fn closes(symbol: &str) -> &'static str {
    match symbol {
        ")" => "(",
        "]" => "[",
        "}" => "{",
        _ => "\"",
    }
}

/// Whether someone wants the symbol, or says its name in a sentence.
fn is_meant(
    f: &Found,
    words: &[Word],
    small: &[String],
    found: &[Found],
    after_command: bool,
    in_pair: bool,
) -> bool {
    let trail = words[f.end() - 1].trail;
    let close = |at: usize| words[at].trail.is_empty() && words[at + 1].lead.is_empty();
    // Only words of the same breath say something about it.
    let before = (f.at > 0 && !after_command && close(f.at - 1)).then(|| small[f.at - 1].as_str());
    let before_that = if before.is_some() && f.at > 1 && close(f.at - 2) {
        small[f.at - 2].as_str()
    } else {
        ""
    };
    let next_is_name = found.iter().any(|n| n.at == f.end());
    let after = (f.end() < words.len() && trail.is_empty() && !next_is_name)
        .then(|| small[f.end()].as_str());
    let prev = before.unwrap_or_default();
    let next = after.unwrap_or_default();

    let asks = trail.contains('?') && !matches!(f.symbol, Close(_) | After(_) | Percent);
    if asks {
        return false;
    }
    // (";" semicolon) is explained, and "hashtag #yappr" has its symbol.
    let at_end = |at: usize| {
        let bare = !words[at].core.contains(char::is_alphanumeric);
        let end = if bare {
            words[at].core
        } else {
            words[at].trail
        };
        end.contains(|c: char| !".,:;!?…'’".contains(c))
    };
    let shown = f.at > 0 && !after_command && at_end(f.at - 1)
        || words.get(f.end()).is_some_and(|w| !w.lead.is_empty());
    if shown && !matches!(f.symbol, Break(_) | Open(_) | Close(_)) {
        return false;
    }
    if f.in_chain || in_pair && matches!(f.symbol, Close(_)) {
        return true;
    }
    if let Break(_) = f.symbol
        && before.is_none()
        && after.is_none()
    {
        return true;
    }

    let owned = (prev.ends_with("'s") || prev.ends_with("’s"))
        && !["it", "that", "let", "what", "here", "there"].contains(&&prev[..prev.len() - 2])
        && !prev.ends_with("t’s");
    // "The first new line", but "first new line second". And names of files are
    // spelled with all of these: "big underscore name".
    let described = has(DESCRIBING, prev)
        && (prev == "no"
            || has(ARTICLES, before_that)
            || !f.joins() && !has("first second third next last erste letzte", prev));
    if has(ARTICLES, prev) && !are_letters(prev, next) || owned || described {
        return false;
    }
    // "Slash and underscore are symbols."
    let about_it = has(ABOUT_IT, next);
    let and = has(AND, prev) || has(AND, next);
    let ends = after.is_none() && !next_is_name;
    let next_is_big = after.is_none() || starts_big(words[f.end()].core);

    match f.symbol {
        Break(_) => {
            let english = small[f.at].starts_with("new");
            let goes_on = has(
                "of manager managers management item items cinema extension extensions break breaks about up \
                 einfügen beginnen anfangen machen hinzufügen einsetzen setzen kommt im dazu",
                next,
            );
            // After an English one it starts the next line often enough.
            let goes_on = goes_on || next == "in" && !english;
            !goes_on && !about_it && !has(PREPOSITIONS, prev) && !has(VERBS, prev)
        }
        After(_) => {
            // "Die drei Fragezeichen", "die 3 Fragezeichen"
            let digits = !prev.is_empty() && prev.bytes().all(|b| b.is_ascii_digit());
            let counted = has(COUNTS, prev) && !small[f.at].ends_with("mark")
                || digits && has(ARTICLES, before_that);
            // "mit diesem jämmerlichen Ausrufezeichen", but "Wer ist der Chef Fragezeichen"
            let adjective = ["en", "em", "es", "er"].iter().any(|e| prev.ends_with(e))
                && small[f.at].ends_with("zeichen")
                && has(ARTICLES, before_that)
                && f.at > 0
                && !starts_big(words[f.at - 1].core);
            // They end a sentence, so what follows starts one.
            let goes_on = !next_is_big && f.symbol != After(";");
            !counted
                && !adjective
                && !goes_on
                && !about_it
                && !and
                && !has(PREPOSITIONS, prev)
                && !has(VERBS, prev)
        }
        Percent => {
            before.is_none() && after.is_none()
                || prev.starts_with(|c: char| c.is_ascii_digit())
                || super::numbers::is_number_word(prev)
        }
        // Half a pair can be a sentence like "I have to close bracket three".
        Open(_) | Close(_) if in_pair => !has(MODALS, prev),
        Open(_) | Close(_) => {
            (before.is_none() || ends)
                && !about_it
                && !has(MODALS, prev)
                && !has(VERBS, prev)
                && !has(PREPOSITIONS, prev)
        }
        Between(_) => {
            !has(VERBS, prev)
                && !has(PREPOSITIONS, prev)
                && !and
                && !about_it
                && !has("in up", next)
                && !(ends && before.is_some())
        }
        Hash => {
            // "Raute" is a shape, and only a symbol in front of something.
            let shape = small[f.at] == "raute" && ends && before.is_some();
            !shape && !and && !about_it
        }
        At => {
            // "Stop at sign 5" and "available at sign up".
            let on_the_way = has(
                "stop stopped look turn turned left right wait waited arrive arrived meet met",
                prev,
            );
            let sign = has("in up posts language", next)
                || has(COUNTS, next)
                || next.starts_with(|c: char| c.is_ascii_digit());
            !on_the_way && !sign && !and && !about_it && !(has(VERBS, prev) && ends)
        }
        Join("/") if prev == "and" && next == "or" || prev == "und" && next == "oder" => true,
        Join(_) if and || about_it || has(MODALS, prev) => false,
        // Nothing is left to join, as in "der doppelte Bindestrich".
        Join(_) if ends && before.is_some() => false,
        // "Sie unterstrich das" is a verb. The model writes the noun with a capital.
        Join("_") if words[f.at].core == "unterstrich" => false,
        Join("/") => {
            let cut = "price prices cost costs job jobs budget budgets spending rates taxes tax \
                       wound wounds through";
            // "They slash prices", but "he slash she".
            let someone_cuts = has(PRONOUNS, prev) && !has(PRONOUNS, next);
            let verb = someone_cuts || has(ARTICLES, next) || has(cut, next);
            !(verb && small[f.at] == "slash")
        }
        Join("_") if small[f.at] == "underscore" => {
            // "Recent events underscore growing fears"
            let several = !before_that.is_empty()
                && prev.ends_with('s')
                && !prev.ends_with("ss")
                && !prev.ends_with("us");
            !several
                && !has(VERBS, prev)
                && !has(PREPOSITIONS, prev)
                && !has(PRONOUNS, prev)
                && !has(ARTICLES, next)
                && !has("how why just need importance fact both", next)
        }
        Join(_) => !has(VERBS, prev) && !has(PREPOSITIONS, prev),
        Dot | Minus => false,
    }
}

fn put_together(
    words: &[Word],
    small: &[String],
    tail: &str,
    commands: &[Found],
    mails: &[std::ops::RangeInclusive<usize>],
) -> String {
    let mut out = Text::default();
    let mut commands = commands.iter().peekable();
    let mut at = 0;
    while at < words.len() {
        let Some(command) = commands.next_if(|c| c.at == at) else {
            let mail = mails.iter().find(|m| m.contains(&at));
            let inside = mail.is_some_and(|m| *m.end() != at);
            out.word(&words[at], mail.is_some(), inside);
            at += 1;
            continue;
        };
        if at == 0 {
            out.text.push_str(words[0].gap);
        }
        out.command(command, words, small, mails);
        at = command.end();
    }
    if !out.text.ends_with('\n') {
        out.text.push_str(tail);
    }
    out.text
}

/// The text as it grows.
#[derive(Default)]
struct Text {
    text: String,
    /// The next word follows without a space.
    glued: bool,
    /// The next word starts with a capital.
    big: bool,
}

impl Text {
    fn word(&mut self, word: &Word, in_mail: bool, more_follows: bool) {
        if !self.glued {
            self.text.push_str(word.gap);
        }
        self.text.push_str(word.lead);
        match (in_mail, self.big) {
            (true, _) => self.text.push_str(&word.core.to_lowercase()),
            (_, true) => self.text.push_str(&capitalised(word.core)),
            _ => self.text.push_str(word.core),
        }
        if !more_follows {
            self.text.push_str(word.trail);
        }
        self.glued = false;
        self.big = false;
    }

    fn drop_end(&mut self, what: &[char]) {
        let kept = self.text.trim_end_matches(what).len();
        self.text.truncate(kept);
    }

    /// Whether what follows is the first thing in a sentence.
    fn at_start(&self) -> bool {
        let said = self.text.trim_end();
        said.is_empty() || said.ends_with(['.', '!', '?', '…']) || self.text.ends_with('\n')
    }

    /// A space, unless there is nothing to keep apart.
    fn space(&mut self) {
        let open = self.text.ends_with(['(', '[', '{', '/', '_', '@', '#']) || self.glued;
        if !self.text.is_empty() && !open && !self.text.ends_with(char::is_whitespace) {
            self.text.push(' ');
        }
    }

    fn command(
        &mut self,
        command: &Found,
        words: &[Word],
        small: &[String],
        mails: &[std::ops::RangeInclusive<usize>],
    ) {
        let trail = words[command.end() - 1].trail;
        let before = command.at.checked_sub(1).map(|i| &words[i]);
        let prev = command.at.checked_sub(1).map_or("", |i| small[i].as_str());
        let next = small.get(command.end()).map_or("", String::as_str);
        // "Joni. Underscore. Test." has a full stop for every pause.
        let alone = trail.ends_with('.') && before.is_some_and(|w| w.trail.ends_with('.'));
        let commas = trail.ends_with(',') && before.is_some_and(|w| w.trail.ends_with(','));
        let starts = self.at_start();
        let big = starts && starts_big(words[command.at].core);

        match command.symbol {
            Break(lines) => {
                self.drop_end(&[' ']);
                self.big |= match lines {
                    // After "Dear Joni," it depends on the language.
                    "\n\n" => !self.text.ends_with(','),
                    _ => ends_sentence(before.map_or("", |w| w.trail)) || big,
                };
                if lines == "\n\n" {
                    // "New line, new paragraph" is one empty line, not two.
                    self.drop_end(&['\n']);
                }
                self.text.push_str(lines);
                self.glued = true;
                return;
            }
            Join(_) | At | Dot | Minus => {
                let mail = mails.iter().find(|m| m.contains(&command.at));
                let first = mail.is_some_and(|m| *m.start() == command.at);
                let apart = match command.symbol {
                    At => mail.is_none() || first,
                    Join("/") if are_letters(prev, next) => false,
                    Join("/") => {
                        let path = has(BEFORE_A_PATH, prev)
                            || has(ARTICLES, prev)
                            || has(PREPOSITIONS, prev);
                        path && !(has(AND, prev) && has(AND, next))
                            && before.is_some_and(|w| w.trail.is_empty())
                    }
                    _ => false,
                };
                if apart {
                    self.space();
                } else {
                    self.drop_end(&[',']);
                    if alone || mail.is_some() {
                        self.drop_end(&['.']);
                    }
                    if ends_sentence(
                        &self.text[self.text.trim_end_matches(['.', '!', '?']).len()..],
                    ) {
                        self.space();
                    }
                }
                self.text.push_str(match command.symbol {
                    Join(s) => s,
                    At => "@",
                    Dot => ".",
                    _ => "-",
                });
                self.glued = true;
            }
            Hash => {
                self.space();
                self.text.push('#');
                self.glued = true;
            }
            Between(s) => {
                let letter = |w: &str| w.chars().count() == 1 && w.chars().all(char::is_alphabetic);
                self.drop_end(&[',']);
                if alone {
                    self.drop_end(&['.']);
                }
                // "R&D", but "Smith & Sons".
                let tight = s == "&" && letter(prev) && letter(next);
                if !tight {
                    self.space();
                }
                self.text.push_str(s);
                self.glued = tight;
            }
            Open(s) => {
                self.drop_end(&[',']);
                self.space();
                self.text.push_str(s);
                self.glued = true;
                self.big |= big;
                return;
            }
            Close(s) => {
                self.drop_end(&[' ', ',']);
                if alone {
                    self.drop_end(&['.']);
                }
                self.text.push_str(s);
                if !commas {
                    self.text.push_str(trail);
                }
                self.glued = false;
            }
            After(s) => {
                self.drop_end(&[' ', ',', '.', ';', ':']);
                if !self.text.ends_with(s) {
                    self.text.push_str(s);
                }
                self.glued = false;
                self.big = s != ";";
                return;
            }
            Percent => {
                self.text.push('%');
                self.text.push_str(trail);
                self.glued = false;
            }
        }
        self.big = false;
    }
}
