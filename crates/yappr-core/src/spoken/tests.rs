use super::*;
use crate::settings::Replacement;

fn symbols(text: &str) -> String {
    symbols::write(text)
}

fn speaking(how: Numbers, languages: &[&str], text: &str) -> String {
    let languages: Vec<_> = languages.iter().map(|l| l.to_string()).collect();
    numbers::write(text, how, &languages, &[])
}

fn digits(text: &str) -> String {
    speaking(Numbers::Digits, &["en", "de"], text)
}

fn in_words(text: &str) -> String {
    speaking(Numbers::Words, &["en", "de"], text)
}

/// Every text next to what should become of it, and all that went wrong at once.
fn check(write: fn(&str) -> String, cases: &[(&str, &str)]) {
    let wrong: Vec<_> = cases
        .iter()
        .filter_map(|(said, wanted)| {
            let got = write(said);
            (got != *wanted).then(|| format!("{said:?}\n  gave {got:?}\n  not  {wanted:?}"))
        })
        .collect();
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

fn stay(write: fn(&str) -> String, texts: &[&str]) {
    let cases: Vec<_> = texts.iter().map(|t| (*t, *t)).collect();
    check(write, &cases);
}

// --- Symbols ---

#[test]
fn a_new_line_and_a_new_paragraph_are_written() {
    check(
        symbols,
        &[
            (
                "first point new line second point",
                "first point\nsecond point",
            ),
            ("Hello. New line. How are you?", "Hello.\nHow are you?"),
            ("Hello, new line, how are you?", "Hello,\nhow are you?"),
            ("Hello. New line how are you?", "Hello.\nHow are you?"),
            ("Hello.\u{20}Newline. How are you?", "Hello.\nHow are you?"),
            ("Hello. New-line. How are you?", "Hello.\nHow are you?"),
            (
                "That's it. New paragraph. Next, the costs.",
                "That's it.\n\nNext, the costs.",
            ),
            (
                "That's it new paragraph next the costs",
                "That's it\n\nNext the costs",
            ),
            (
                "Dear John, new paragraph I hope you are well.",
                "Dear John,\n\nI hope you are well.",
            ),
            (
                "Hallo Joni, neuer Absatz ich bin es.",
                "Hallo Joni,\n\nich bin es.",
            ),
            (
                "Hallo Joni. Neue Zeile. Wie geht es dir?",
                "Hallo Joni.\nWie geht es dir?",
            ),
            (
                "erster Punkt neue Zeile zweiter Punkt",
                "erster Punkt\nzweiter Punkt",
            ),
            ("New line.", "\n"),
            ("New line", "\n"),
            ("New line and then we go", "\nAnd then we go"),
            ("Bye. New line.", "Bye.\n"),
            ("first new line new line two", "first\n\ntwo"),
            ("Hello. New line. New line. iPhone.", "Hello.\n\niPhone."),
            ("Hello. New line. New paragraph. Bye.", "Hello.\n\nBye."),
        ],
    );
}

#[test]
fn a_mail_address_is_put_together() {
    check(
        symbols,
        &[
            ("joni at sign example dot com", "joni@example.com"),
            ("Joni at sign example dot com.", "joni@example.com."),
            (
                "Write to Joni at sign Example dot com, please.",
                "Write to joni@example.com, please.",
            ),
            ("Joni, at sign, example, dot com.", "joni@example.com."),
            ("Joni. At sign. Example. Dot com.", "joni@example.com."),
            ("joni at-sign example.com", "joni@example.com"),
            ("joni @ sign example.com", "joni@example.com"),
            (
                "My address is joni dot sommer at sign mail dot example dot co dot uk",
                "My address is joni.sommer@mail.example.co.uk",
            ),
            (
                "joni underscore s at sign example dot shop",
                "joni_s@example.shop",
            ),
            (
                "Meine Adresse ist joni Punkt sommer At-Zeichen beispiel Punkt de.",
                "Meine Adresse ist joni.sommer@beispiel.de.",
            ),
            (
                "joni Klammeraffe mein Bindestrich beispiel Punkt de",
                "joni@mein-beispiel.de",
            ),
            (
                "joni at Zeichen beispiel Minus firma Punkt de",
                "joni@beispiel-firma.de",
            ),
        ],
    );
}

#[test]
fn an_at_sign_without_a_website_starts_a_name() {
    check(
        symbols,
        &[
            ("thanks at sign Joni for that", "thanks @Joni for that"),
            ("At sign Joni, can you look?", "@Joni, can you look?"),
            ("Danke, At-Zeichen Joni.", "Danke, @Joni."),
            ("at sign.", "@"),
        ],
    );
}

#[test]
fn names_of_files_and_websites_get_their_dots() {
    check(
        symbols,
        &[
            ("Look at example dot com.", "Look at example.com."),
            ("Open readme dot md, please.", "Open readme.md, please."),
            ("go to www dot example dot com", "go to www.example.com"),
            (
                "https colon slash slash example dot com slash blog",
                "https://example.com/blog",
            ),
            (
                "https Doppelpunkt Slash Slash beispiel Punkt de",
                "https://beispiel.de",
            ),
            ("src slash main dot rs", "src/main.rs"),
            ("192 dot 168 dot 1 dot 20", "192.168.1.20"),
            (
                "Das steht auf beispiel Punkt de.",
                "Das steht auf beispiel.de.",
            ),
        ],
    );
}

#[test]
fn symbols_between_words_leave_no_space() {
    check(
        symbols,
        &[
            ("my_name is first underscore name", "my_name is first_name"),
            ("snake underscore case underscore name", "snake_case_name"),
            ("Joni. Underscore. Test.", "Joni_Test."),
            ("src, slash, main", "src/main"),
            ("yes slash no", "yes/no"),
            ("he slash she", "he/she"),
            ("and slash or", "and/or"),
            ("Slash home slash joni", "/home/joni"),
            ("cd slash home", "cd /home"),
            ("It is in slash etc slash hosts.", "It is in /etc/hosts."),
            ("type slash help", "type /help"),
            ("C backslash Windows", "C\\Windows"),
            (
                "Open the folder slash usr slash bin.",
                "Open the folder /usr/bin.",
            ),
            ("a hyphen b", "a-b"),
            ("well hyphen known", "well-known"),
            ("Datei Unterstrich Name", "Datei_Name"),
            ("und Schrägstrich oder", "und/oder"),
            ("underscore init", "_init"),
        ],
    );
}

#[test]
fn brackets_quotes_and_the_rest_get_their_spaces() {
    check(
        symbols,
        &[
            (
                "the price open bracket without tax close bracket is fine",
                "the price (without tax) is fine",
            ),
            (
                "The price, open bracket, without tax, close bracket, is fine.",
                "The price (without tax) is fine.",
            ),
            (
                "The price open bracket without tax close bracket.",
                "The price (without tax).",
            ),
            ("Open bracket. See below. Close bracket.", "(See below)."),
            (
                "Der Preis Klammer auf ohne Steuer Klammer zu ist gut.",
                "Der Preis (ohne Steuer) ist gut.",
            ),
            ("eckige Klammer auf eins eckige Klammer zu", "[eins]"),
            ("x open curly brace y close curly brace", "x {y}"),
            (
                "He said open quote hello close quote and left.",
                "He said \"hello\" and left.",
            ),
            (
                "Is it open quote yes close quote or open quote no close quote",
                "Is it \"yes\" or \"no\"",
            ),
            ("hashtag yappr", "#yappr"),
            ("Follow us with hashtag yappr.", "Follow us with #yappr."),
            ("Smith ampersand Sons", "Smith & Sons"),
            ("R ampersand D", "R&D"),
            ("Smith Und-Zeichen Sons", "Smith & Sons"),
            ("x equals sign 5", "x = 5"),
            ("2 plus sign 2", "2 + 2"),
            ("50 percent sign, at least", "50%, at least"),
            ("50 Prozentzeichen", "50%"),
            ("How are you question mark", "How are you?"),
            ("How are you? Question mark.", "How are you?"),
            ("How are you, question mark. fine", "How are you? Fine"),
            ("Wie geht es dir Fragezeichen", "Wie geht es dir?"),
            ("Bist du 30 Fragezeichen", "Bist du 30?"),
            ("Great exclamation mark See you", "Great! See you"),
            ("it's late semicolon we go", "it's late; we go"),
        ],
    );
}

#[test]
fn spaces_around_the_text_stay_and_a_text_without_symbols_is_the_same() {
    check(
        symbols,
        &[
            ("  Words  from laptop. ", "  Words  from laptop. "),
            ("a slash b ", "a/b "),
            ("A bracket  is open. ", "A bracket  is open. "),
            ("one\ntwo  new line three ", "one\ntwo\nthree "),
            ("", ""),
            ("   ", "   "),
            (" ... - @ ", " ... - @ "),
        ],
    );
}

#[test]
fn ordinary_english_sentences_keep_their_words() {
    stay(
        symbols,
        &[
            "We launched a new line of products.",
            "Apple's new line is expensive.",
            "This is a brand new line of shoes.",
            "New line managers start on Monday.",
            "I'd like to add a new line here.",
            "Please add new line items to the invoice.",
            "Split it by new line characters.",
            "We talked about new line breaks.",
            "Start a new paragraph after that.",
            "The new paragraph is too long.",
            "New line?",
            "\"New line\" is what I said.",
            "Did you mean the at sign?",
            "Stop at sign 5 and turn left.",
            "Turn left at sign posts.",
            "It is available at sign up.",
            "Look at the sign.",
            "These results underscore the need for change.",
            "Recent events underscore growing fears.",
            "I want to underscore that this matters.",
            "We have to slash prices.",
            "They slash prices every winter.",
            "Use a slash and a hyphen.",
            "He had a slash on his arm.",
            "The method is called slash and burn.",
            "A dash of salt and a dash of pepper.",
            "The dot com bubble burst in 2000.",
            "Connect the dots, dot by dot.",
            "The red dot is on the map.",
            "There is an open bracket missing.",
            "You forgot to close bracket three.",
            "That is a big question mark for us.",
            "We need a hyphen, semicolon or question mark.",
            "Please open the door and close the window.",
            "The hashtag is trending.",
            "I signed up with Google plus sign in links.",
            "Add an asterisk to the name.",
            "Two plus two is four, minus one is three.",
            "The line is new and the paragraph is old.",
            "What's the percent sign for?",
            "It was at best a sign of hope.",
            "The first new line was fine.",
            "You look like a damn question mark.",
            "The Greek question mark looks like a semicolon.",
            "Use a forward slash, not a backward slash.",
            "They shared hashtag #yappr with us.",
        ],
    );
}

#[test]
fn ordinary_german_sentences_keep_their_words() {
    stay(
        symbols,
        &[
            "Wir haben eine neue Zeile in der Tabelle.",
            "Füge bitte eine neue Zeile ein.",
            "Dann neue Zeile einfügen.",
            "Ein neuer Absatz beginnt hier.",
            "Der neue Absatz ist zu lang.",
            "Die drei Fragezeichen sind meine Lieblingsserie.",
            "Die 3 Fragezeichen lösen den Fall.",
            "Da steht ein großes Fragezeichen.",
            "Mach die Klammer auf und wieder zu.",
            "Das Passwort hat Buchstaben und Zeichen.",
            "An diesem Punkt waren wir schon.",
            "Der Punkt ist, dass es regnet.",
            "Es sind minus fünf Grad.",
            "Das Zeichen für at kenne ich nicht.",
            "Der Bindestrich fehlt.",
            "Ein Hashtag reicht.",
            "Das ist eine Raute.",
            "Wir setzen einen Strichpunkt oder Bindestrich.",
            "Mach das Fenster auf und die Tür zu.",
            "Setz bitte kein Ausrufezeichen dahinter.",
            "Sie unterstrich die Bedeutung der Praxis.",
            "Dieser Satz braucht mehr Ausrufezeichen.",
            "Man schreibt es mit oder ohne Bindestrich.",
            "Er schreibt das Wort in Anführungszeichen auf Schwäbisch.",
            "Frage- und Ausrufezeichen stehen am Ende.",
            "Nach diesem jämmerlichen Ausrufezeichen war Schluss.",
        ],
    );
}

// --- Numbers as digits ---

#[test]
fn english_number_words_become_digits() {
    check(
        digits,
        &[
            ("We need three chairs.", "We need 3 chairs."),
            ("Twenty-three people came.", "23 people came."),
            ("I have twenty three of them.", "I have 23 of them."),
            (
                "The room holds one hundred and twenty people.",
                "The room holds 120 people.",
            ),
            (
                "It costs two thousand five hundred dollars.",
                "It costs 2500 dollars.",
            ),
            (
                "We have twelve thousand five hundred users.",
                "We have 12,500 users.",
            ),
            (
                "There are two million of them.",
                "There are 2 million of them.",
            ),
            ("It was two point five million.", "It was 2.5 million."),
            ("That was in nineteen eighty-four.", "That was in 1984."),
            ("In twenty twenty-six we moved.", "In 2026 we moved."),
            ("That was in nineteen oh five.", "That was in 1905."),
            ("Pi is about three point one four.", "Pi is about 3.14."),
            (
                "Install version two point zero point one.",
                "Install version 2.0.1.",
            ),
            ("Meet me at seven thirty pm.", "Meet me at 7:30 pm."),
            ("It starts at five o'clock.", "It starts at 5 o'clock."),
            (
                "My number is zero one seven six two three four five.",
                "My number is 01762345.",
            ),
            (
                "Agent zero zero seven is here, please.",
                "Agent 007 is here, please.",
            ),
            ("See page one and step two.", "See page 1 and step 2."),
            ("It is one percent.", "It is 1 percent."),
            (
                "Count to one, two, three with me.",
                "Count to 1, 2, 3 with me.",
            ),
            (
                "Please pick between one hundred and two hundred.",
                "Please pick between 100 and 200.",
            ),
            (
                "From five to ten people are fine.",
                "From 5 to 10 people are fine.",
            ),
            ("What is (three) for?", "What is (3) for?"),
            ("A hundred and five people came.", "105 people came."),
            (
                "It costs a thousand two hundred dollars.",
                "It costs 1200 dollars.",
            ),
            ("That is a hundred and ten percent.", "That is 110 percent."),
        ],
    );
}

#[test]
fn german_number_words_become_digits() {
    check(
        digits,
        &[
            ("Wir haben dreiundzwanzig Gäste.", "Wir haben 23 Gäste."),
            ("Dreiundzwanzig Leute sind da.", "23 Leute sind da."),
            ("Ich habe einundzwanzig Bücher.", "Ich habe 21 Bücher."),
            (
                "Das kostet zweihundertfünfzig Euro.",
                "Das kostet 250 Euro.",
            ),
            ("Das war neunzehnhundertvierundachtzig.", "Das war 1984."),
            ("Wir haben zweitausendsechsundzwanzig.", "Wir haben 2026."),
            (
                "Es sind zwölftausendfünfhundert Leute.",
                "Es sind 12.500 Leute.",
            ),
            (
                "Es sind zwei Millionen Leute.",
                "Es sind 2 Millionen Leute.",
            ),
            (
                "Es sind zwei Komma fünf Millionen.",
                "Es sind 2,5 Millionen.",
            ),
            (
                "Es sind eine Million zweihunderttausend.",
                "Es sind 1.200.000.",
            ),
            ("Das sind drei Komma eins vier.", "Das sind 3,14."),
            (
                "Wir nutzen Version zwei Punkt null.",
                "Wir nutzen Version 2.0.",
            ),
            (
                "Wir treffen uns um drei Uhr dreißig.",
                "Wir treffen uns um 3 Uhr 30.",
            ),
            ("Es ist ein Uhr.", "Es ist 1 Uhr."),
            (
                "Lies bitte Seite eins und Kapitel sieben.",
                "Lies bitte Seite 1 und Kapitel 7.",
            ),
            ("Es sind null Grad.", "Es sind 0 Grad."),
            ("Es sind hundert Prozent.", "Es sind 100 Prozent."),
            ("Das sind zwei hundert Euro.", "Das sind 200 Euro."),
            (
                "Ruf null eins sieben sechs dreiundzwanzig an, bitte.",
                "Ruf 017623 an, bitte.",
            ),
            (
                "Es sind zwischen drei und zwanzig Leute.",
                "Es sind zwischen 3 und 20 Leute.",
            ),
            (
                "Nimm eins, zwei, drei und los, bitte.",
                "Nimm 1, 2, 3 und los, bitte.",
            ),
            (
                "Vor fünf Jahren war das nicht so.",
                "Vor 5 Jahren war das nicht so.",
            ),
            ("Er ist dreissig und sie zwoelf.", "Er ist 30 und sie 12."),
            (
                "Dann brauchen wir drei Stühle.",
                "Dann brauchen wir 3 Stühle.",
            ),
            (
                "Unsere Mannschaft gewann mit drei zu eins.",
                "Unsere Mannschaft gewann mit 3 zu 1.",
            ),
        ],
    );
}

#[test]
fn every_german_number_is_read_back() {
    for n in 2..=100 {
        let word = numbers::write(&n.to_string(), Numbers::Words, &["de".into()], &[]);
        assert_ne!(word, n.to_string());
        let again = numbers::write(&word, Numbers::Digits, &["de".into()], &[]);
        let wanted = if n == 100 { word } else { n.to_string() };
        assert_eq!(again, wanted);
    }
}

#[test]
fn every_english_number_is_read_back() {
    for n in 2..=100 {
        let word = numbers::write(&n.to_string(), Numbers::Words, &["en".into()], &[]);
        assert_ne!(word, n.to_string());
        let again = numbers::write(&word, Numbers::Digits, &["en".into()], &[]);
        assert_eq!(again, n.to_string());
    }
}

#[test]
fn english_words_that_are_no_clear_numbers_stay() {
    stay(
        digits,
        &[
            "I told you a hundred times.",
            "I wrote a hundred and five page report.",
            "There were a hundred or two hundred people.",
            "It takes between a hundred and two hundred days.",
            "Thanks a million, it cost half a million dollars.",
            "This is one of them.",
            "No one is there.",
            "One day you will see.",
            "That one is mine.",
            "They love one another.",
            "I have one or two questions.",
            "The two of us went home.",
            "Which of the two is it?",
            "It is a one-way street with a two-year-old.",
            "We have zero tolerance for that.",
            "We meet at three thirty.",
            "It happened on nine eleven.",
            "They're open twenty four seven.",
            "It was a fifty fifty chance.",
            "It is half past two.",
            "It is ten past three.",
            "It's five to ten.",
            "He works nine to five.",
            "I ate two thirds of the cake.",
            "This is the twenty first century.",
            "It took two and a half hours.",
            "A hundred people were there.",
            "It cost a million dollars.",
            "Hundreds of people came.",
            "The third one is the best, the second isn't.",
            "Give the team a high five.",
            "We watched Ocean's Eleven at Studio Three.",
            "They walked two by two.",
            "It was a one on one with the boss.",
            "The line one has to cross is thin.",
            "He came first and she was second.",
            "On May 5 we have version 3.2 at 7:30.",
            "They say one two three and go.",
            "You two are the best.",
            "Three of the ten are here.",
            "He has twenty twenty vision.",
            "Hindsight is always twenty twenty.",
            "It takes a day or two.",
            "One in five people knows it.",
            "We have three, four or five of them.",
            "She is Seven of Nine, one of nine.",
            "That was in the nineteen eighties.",
            "Four or five thousand people came.",
            "It costs two dollars fifty.",
            "Your chances are one to one.",
        ],
    );
}

#[test]
fn german_words_that_are_no_clear_numbers_stay() {
    stay(
        digits,
        &[
            "Das Brett ist in acht mal acht Felder geteilt.",
            "Das Brett ist in acht mal zehn Felder geteilt.",
            "Das ist ein Haus und eine Tür.",
            "Ich habe einen Hund.",
            "Eine von ihnen ist da.",
            "Einmal ist keinmal, zweimal ist oft.",
            "Der erste und der zweite sind da.",
            "Am dreiundzwanzigsten Mai ist es so weit.",
            "Es ist halb drei.",
            "Es ist fünf vor zwölf.",
            "Es ist fünf nach halb drei.",
            "Es ist Viertel nach acht.",
            "Du musst auf ihn acht geben.",
            "Bitte gib acht!",
            "Gib auf deine Sachen acht.",
            "Er ist einen Meter achtzig groß.",
            "Es sind drei bis vierhundert Leute.",
            "Es ist zwanzig nach.",
            "Nimm dich in Acht.",
            "Er bat sie, sich in acht zu nehmen.",
            "Ich muss noch das Mehl sieben.",
            "Zwei Drittel sind weg, drei Viertel auch.",
            "Das reden wir unter vier Augen.",
            "Tausend Dank und hundert Grüße.",
            "Ich habe null Ahnung.",
            "Das ging in null Komma nichts.",
            "Es ist eine Million wert.",
            "Die zwei sind nett.",
            "Ihr drei kommt mit.",
            "Es steht eins zu eins.",
            "Ich habe drei und zwanzig Euro.",
            "Es sind ein und zwanzig Euro.",
            "Wir haben anderthalb Stunden und zweieinhalb Tage.",
            "Zu zweit ist es schöner als zu dritt.",
            "Das ist einzigartig und vielseitig.",
            "Ein Elfmeter ist kein Dreier.",
            "Am 3. Mai um 15:30 Uhr sind wir in Zimmer 12.",
        ],
    );
}

// --- Numbers as words ---

#[test]
fn digits_become_words() {
    check(
        in_words,
        &[
            ("We need 3 chairs.", "We need three chairs."),
            ("3 people came.", "Three people came."),
            ("There are 42 of them.", "There are forty-two of them."),
            ("There are 100 of them.", "There are one hundred of them."),
            ("We need 3. Then we go.", "We need three. Then we go."),
            ("Wir haben 23 Gäste.", "Wir haben dreiundzwanzig Gäste."),
            ("Es sind 21 Leute.", "Es sind einundzwanzig Leute."),
            ("Ich habe 7.", "Ich habe sieben."),
            ("Ich habe (3) davon.", "Ich habe (drei) davon."),
        ],
    );
}

#[test]
fn digits_that_are_more_than_a_count_stay() {
    stay(
        in_words,
        &[
            "That was in 1984, or in 2026.",
            "We meet at 7:30 pm, or at 8 pm.",
            "The pi is 3.14 and the rate is 5%.",
            "Call me at 0171 234 567, please.",
            "Install version 2.0.1 of the app.",
            "Install version 2 of the app.",
            "The 3rd and the 21st are fine.",
            "On May 5 and on 6 June we are there.",
            "Please use Windows 11.",
            "See page 5 and room 12.",
            "It is 5 km and costs $5 or 5€.",
            "The room is 3 x 4 and 2 + 2 is 4%.",
            "The code is 007 and the other is 05.",
            "We have 250 people.",
            "1. Buy the milk.",
            "Am 3. Mai sind wir da.",
            "Wir treffen uns um 8 Uhr.",
            "Das ist auf Seite 5 in Kapitel 3.",
            "Es sind 5 Grad und 3,5 Prozent.",
            "Ich habe 1 Haus.",
            "Er ist in Klasse 7.",
            "Er ist immer zwischen 5 und 6 Uhr hier.",
            "We expect 90 to 120 people.",
        ],
    );
}

#[test]
fn what_the_readme_and_the_decisions_promise() {
    check(
        symbols,
        &[
            ("joni at sign example dot com", "joni@example.com"),
            ("joni At-Zeichen beispiel Punkt de", "joni@beispiel.de"),
            ("first underscore name", "first_name"),
            ("yes slash no", "yes/no"),
            ("readme dot md", "readme.md"),
            ("a new line of products", "a new line of products"),
            ("Hello. New line. How are you?", "Hello.\nHow are you?"),
            ("Mail me at example dot com", "Mail me at example.com"),
            ("at sign Joni", "@Joni"),
            ("cd slash home", "cd /home"),
        ],
    );
    check(
        digits,
        &[
            ("We have a hundred and five chairs.", "We have 105 chairs."),
            ("It is three point five.", "It is 3.5."),
            ("Wir sind dreiundzwanzig Leute.", "Wir sind 23 Leute."),
            ("one of them", "one of them"),
            ("half past two", "half past two"),
            ("fünf vor zwölf", "fünf vor zwölf"),
            ("a day or two", "a day or two"),
            ("We meet at seven thirty.", "We meet at seven thirty."),
        ],
    );
}

// --- Languages ---

#[test]
fn numbers_change_only_in_a_language_that_is_known() {
    // Dutch, French and Swedish use some of the same words.
    stay(
        digits,
        &[
            "Het is acht uur en ik heb een huis.",
            "Il y a six pommes dans le panier.",
            "Jag har elf hus och en bil.",
        ],
    );
    let english = "We need three chairs, please.";
    assert_eq!(speaking(Numbers::Digits, &["de"], english), english);
    // Nobody said which language, but the sentence does.
    let any = speaking(Numbers::Digits, &[], english);
    assert_eq!(any, "We need 3 chairs, please.");
    // "3" alone could be any language, unless there is only one.
    assert_eq!(in_words("3"), "3");
    assert_eq!(speaking(Numbers::Words, &["de"], "3"), "Drei");
}

// --- Together ---

#[test]
fn nothing_changes_until_someone_wants_it() {
    let settings = Settings::default();
    for text in [
        "First new line second at sign three.",
        "Dreiundzwanzig neue Zeile 5",
        " a  b ",
    ] {
        assert_eq!(finish(&settings, text), text);
    }
}

#[test]
fn vocabulary_symbols_and_numbers_come_in_this_order() {
    let mut settings = Settings::default();
    settings.dictation.spoken_symbols = true;
    settings.dictation.numbers = Numbers::Digits;
    settings.vocabulary.replacements = vec![Replacement {
        from: "add sign".into(),
        to: "at sign".into(),
    }];
    let write = |text: &str| finish(&settings, text);
    assert_eq!(write("joni add sign example dot com"), "joni@example.com");
    assert_eq!(
        write("We have open bracket three close bracket"),
        "We have (3)"
    );
    assert_eq!(write("It's fifty percent sign."), "It's 50%.");
    assert_eq!(
        write("We need two chairs new line three tables"),
        "We need 2 chairs\n3 tables"
    );
}

#[test]
fn names_from_the_vocabulary_keep_their_numbers() {
    let mut settings = Settings::default();
    settings.vocabulary.terms = vec!["studio three".into()];
    settings.dictation.numbers = Numbers::Digits;
    assert_eq!(
        finish(&settings, "The studio three has three rooms."),
        "The studio three has 3 rooms."
    );
    settings.vocabulary.terms.clear();
    settings.vocabulary.replacements = vec![Replacement {
        from: "studio free".into(),
        to: "studio 3".into(),
    }];
    settings.dictation.numbers = Numbers::Words;
    assert_eq!(
        finish(&settings, "The studio free has 3 rooms."),
        "The studio 3 has three rooms."
    );
}

#[test]
fn doing_it_twice_changes_nothing_more() {
    let mut settings = Settings::default();
    settings.dictation.spoken_symbols = true;
    settings.dictation.numbers = Numbers::Digits;
    for text in [
        "Write to joni at sign example dot com. New line. We need twenty-three chairs.",
        "Dreiundzwanzig Leute, neue Zeile, Klammer auf ohne uns Klammer zu.",
    ] {
        let once = finish(&settings, text);
        assert_ne!(once, text);
        assert_eq!(finish(&settings, &once), once);
    }
}

#[test]
fn a_line_break_alone_isnt_blank() {
    assert!(is_blank(""));
    assert!(is_blank(" \t "));
    assert!(!is_blank("\n"));
    assert!(!is_blank("a"));
}

#[test]
fn a_text_goes_on_one_line() {
    assert_eq!(on_one_line("a  b "), "a  b ");
    assert_eq!(on_one_line("a,\nb\n\nc\r\n"), "a, b c");
    assert_eq!(on_one_line("a\nb "), "a b ");
    assert_eq!(on_one_line("\n"), "");
    assert_eq!(on_one_line("\n "), "");
}
