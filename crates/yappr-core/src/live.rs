//! What someone has said so far, shown while they still speak. It's only for
//! looking at: the text that counts always comes from the whole recording.

use std::fmt;
use yappr_link::request::CancelToken;

/// Never saved, logged or sent anywhere.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Words {
    /// Stays as it is.
    pub settled: String,
    /// May still turn into something else. Follows without a gap.
    pub open: String,
}

/// Whoever prints a view shouldn't find someone's words in the log.
impl fmt::Debug for Words {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Words({} + {})", self.settled.len(), self.open.len())
    }
}

/// Longer than any word. It comes from a script without spaces, and has to be
/// settled letter by letter.
const LONGEST_WORD: usize = 24;

impl Words {
    /// `settled` is what the model promised to keep, `all` what it thinks now.
    /// Some models break that promise, though mostly with a comma. The last
    /// word is never settled, because it may get longer.
    pub fn new(settled: &str, all: &str) -> Self {
        let all = tidy(all);
        let mut promised = settled.split_whitespace();
        let mut end = 0;
        while let Some(word) = all[end..].split(' ').find(|w| !w.is_empty()) {
            let same = promised.next().unwrap_or_default();
            let gap = usize::from(end > 0);
            let last = end + gap + word.len() == all.len();
            if word.chars().count() > LONGEST_WORD {
                end += gap + common(word, same);
                if common(word, same) == word.len() && !last {
                    continue;
                }
                break;
            }
            if last || !sounds_same(word, same) {
                break;
            }
            end += gap + word.len();
        }
        Self {
            settled: all[..end].to_owned(),
            open: all[end..].to_owned(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.settled.is_empty() && self.open.is_empty()
    }

    /// The same words behind what was said earlier.
    pub fn after(self, earlier: &str) -> Self {
        let gap = if earlier.is_empty() || self.is_empty() {
            ""
        } else {
            " "
        };
        Self {
            settled: format!("{earlier}{gap}{}", self.settled),
            open: self.open,
        }
    }

    pub fn all(&self) -> String {
        format!("{}{}", self.settled, self.open)
    }
}

/// Whether two words differ in nothing but commas and capitals.
fn sounds_same(a: &str, b: &str) -> bool {
    let letters = |w: &str| {
        let letters = w.chars().filter(|c| c.is_alphanumeric());
        letters.flat_map(char::to_lowercase).collect::<String>()
    };
    letters(a) == letters(b)
}

/// How many bytes two words have in common at the beginning.
fn common(a: &str, b: &str) -> usize {
    let same = a.chars().zip(b.chars()).take_while(|(a, b)| a == b);
    same.map(|(c, _)| c.len_utf8()).sum()
}

/// One line with single spaces.
fn tidy(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Hands an engine the speech of someone who is still speaking, and takes
/// what it understood.
pub trait Ear {
    /// The next piece, as soon as there is enough of it. `None` means stop.
    fn listen(&mut self) -> Option<Vec<f32>>;
    /// Everything understood since the start or the last [`Ear::go_on`].
    fn heard(&mut self, words: Words);
    /// What was heard so far stays, and the engine begins anew behind it.
    fn go_on(&mut self);
    /// Cancelled when the engine should drop what it's doing.
    fn cancel(&self) -> &CancelToken;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(settled: &str, all: &str) -> (String, String) {
        let words = Words::new(settled, all);
        assert_eq!(words.all(), tidy(all));
        (words.settled, words.open)
    }

    fn pair(settled: &str, open: &str) -> (String, String) {
        (settled.into(), open.into())
    }

    #[test]
    fn the_last_word_is_open() {
        assert_eq!(words("", " Ask"), pair("", "Ask"));
        assert_eq!(words(" Ask not", " Ask not"), pair("Ask", " not"));
        assert_eq!(words("Ask not", "Ask not what"), pair("Ask not", " what"));
        assert_eq!(words("Ask no", "Ask not what"), pair("Ask", " not what"));
        assert_eq!(words("Ask \n not ", "Ask not"), pair("Ask", " not"));
        assert_eq!(words("", ""), pair("", ""));
    }

    #[test]
    fn a_broken_promise_isnt_settled() {
        assert_eq!(
            words("Ask nod what", "Ask not what"),
            pair("Ask", " not what")
        );
        assert_eq!(words("Ask not what", "Ask"), pair("", "Ask"));
        assert_eq!(words("Ask not", "And not what"), pair("", "And not what"));
    }

    #[test]
    fn a_comma_more_unsettles_nothing() {
        assert_eq!(
            words("Over time as the", "Over time, As the new"),
            pair("Over time, As the", " new")
        );
        assert_eq!(
            words("Well now", "Well - now then"),
            pair("Well", " - now then")
        );
    }

    #[test]
    fn a_script_without_spaces_settles_too() {
        let long = "今日はとても良い天気ですので散歩に行きたいと思っています";
        assert!(long.chars().count() > LONGEST_WORD);
        assert_eq!(words(long, long), pair(long, ""));
        let more = format!("{long}が");
        assert_eq!(words(long, &more), pair(long, "が"));
        assert_eq!(words(long, &format!("{long} が")), pair(long, " が"));
    }

    #[test]
    fn earlier_words_stay_in_front() {
        let words = Words::new("Ask not", "Ask not what").after("And so.");
        assert_eq!(words.settled, "And so. Ask not");
        assert_eq!(words.open, " what");
        assert_eq!(Words::default().after("And so.").all(), "And so.");
        assert_eq!(Words::new("", "Ask").after("").all(), "Ask");
    }

    #[test]
    fn printing_them_doesnt_tell_what_was_said() {
        assert_eq!(
            format!("{:?}", Words::new("a secret", "a secret plan")),
            "Words(8 + 5)"
        );
    }
}
