//! Who transcribes, and who does it if the first one can't. The desktop app
//! and the phone app each have a list of their own and go down it by the same
//! rules.
//!
//! Only whoever made the recording does this. A computer that is asked by
//! another one transcribes by itself and never looks at its own list.

use crate::{
    client::Link,
    protocol::{Machine, Status},
    request::{CancelToken, Problem},
};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

/// Someone who can transcribe.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum Who {
    /// The device this runs on.
    Here,
    /// A paired computer, by its id.
    Computer(String),
}

/// How [`Who::Here`] is written down. Ids are hexadecimal, so none is called
/// this.
const HERE: &str = "here";

impl From<String> for Who {
    fn from(text: String) -> Self {
        if text == HERE {
            Self::Here
        } else {
            Self::Computer(text)
        }
    }
}

impl From<Who> for String {
    fn from(who: Who) -> Self {
        match who {
            Who::Here => HERE.to_owned(),
            Who::Computer(id) => id,
        }
    }
}

impl Who {
    pub fn computer(&self) -> Option<&str> {
        match self {
            Self::Here => None,
            Self::Computer(id) => Some(id),
        }
    }
}

/// Whether someone could transcribe right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Able {
    No,
    /// It's off, but may come back at any moment.
    Off,
    /// It isn't known yet. It gets the chance, or others would step in
    /// whenever Yappr starts.
    Perhaps,
    Yes,
}

/// The same about a paired computer.
pub fn able(link: Link, status: &Status) -> Able {
    // A computer first says that it's there, and the rest a moment later. One
    // that has said the rest knows its hardware.
    let no_model = status.model.is_none() && status.machine != Machine::default();
    match link {
        Link::Connected if no_model => Able::No,
        Link::Connected => Able::Yes,
        Link::Connecting => Able::Perhaps,
        Link::Off => Able::Off,
        Link::Refused(_) | Link::WrongCertificate => Able::No,
    }
}

/// How fast a paired computer is with its model, in seconds of speech per
/// second.
pub fn speed(status: &Status) -> Option<f64> {
    let model = status.model.as_ref()?;
    status.machine.measured.get(model).copied()
}

/// Whose turn it is first. If nobody is there, someone who may be back before
/// the end of the recording.
pub fn first(order: &[Who], able: impl Fn(&Who) -> Able) -> Option<&Who> {
    let find = |fits: fn(Able) -> bool| order.iter().find(|w| fits(able(w)));
    find(|a| a >= Able::Perhaps)
        .or_else(|| find(|a| a == Able::Off))
        .or(order.first())
}

/// Loading a model, counted from when a computer was asked. It starts loading
/// when someone starts to speak, so most of it is over by the end.
const LOADING: Duration = Duration::from_secs(20);
/// For the last of the sound, for others in the queue and for the answer.
const ANSWERING: Duration = Duration::from_secs(8);
/// Work may take this many times as long as the speed says.
const TIMES_LONGER: f64 = 3.;
/// Without a measurement, it's taken to be only as fast as someone speaks.
const UNKNOWN: f64 = 1.;
/// Slower ones than this get as much time as if nobody else was there.
const SLOWEST: f64 = 0.3;

/// One recording on its way down the order. Everyone is asked once at most, so
/// it always ends, also with a recording that crashes whoever gets it.
pub struct Round {
    /// The current one last.
    asked: Vec<Who>,
    /// For the current one. The next one gets a new token.
    token: CancelToken,
    since: Instant,
    /// Why the others had no text.
    problems: Vec<String>,
    /// Asking anyone else would lead to the same.
    hopeless: bool,
}

impl Round {
    pub fn new(first: Who) -> Self {
        Self {
            asked: vec![first],
            token: CancelToken::new(),
            since: Instant::now(),
            problems: Vec::new(),
            hopeless: false,
        }
    }

    /// Whose turn it is.
    pub fn who(&self) -> &Who {
        self.asked.last().expect("someone was asked first")
    }

    /// Goes into the request and comes back with the answer.
    pub fn token(&self) -> &CancelToken {
        &self.token
    }

    /// Whether an answer is the one that is waited for. One from someone who
    /// was given up on comes too late.
    pub fn is_waiting_for(&self, token: &CancelToken) -> bool {
        self.token.is(token)
    }

    /// Who comes next and could do it. The order is the one of right now, in
    /// case someone has changed it since the recording started.
    pub fn next(&self, order: &[Who], able: impl Fn(&Who) -> Able) -> Option<Who> {
        self.at_least(Able::Perhaps, order, able)
    }

    /// Whether giving up on the current one is worth it, because someone else
    /// is certainly there.
    pub fn has_another(&self, order: &[Who], able: impl Fn(&Who) -> Able) -> bool {
        self.at_least(Able::Yes, order, able).is_some()
    }

    fn at_least(&self, least: Able, order: &[Who], able: impl Fn(&Who) -> Able) -> Option<Who> {
        let mut left = order.iter().filter(|w| !self.asked.contains(w));
        left.find(|w| !self.hopeless && able(w) >= least).cloned()
    }

    /// From now on it's `who`'s turn. Nothing the one before says counts.
    pub fn pass_on(&mut self, who: Who) {
        self.token.cancel();
        self.token = CancelToken::new();
        self.since = Instant::now();
        self.asked.push(who);
    }

    /// The current one, called `name`, has no text.
    pub fn failed(&mut self, problem: &Problem, name: &str) {
        self.failed_because(problem, problem.explain(name));
    }

    /// The same if there is more to say about it.
    pub fn failed_because(&mut self, problem: &Problem, why: String) {
        self.problems.push(why);
        // What is too long for one is too long for the others as well.
        self.hopeless |= *problem == Problem::TooLong;
    }

    /// "desktop didn’t answer and the model on mini failed"
    pub fn problem(&self) -> Option<String> {
        let (last, others) = self.problems.split_last()?;
        Some(if others.is_empty() {
            last.clone()
        } else {
            format!("{} and {last}", others.join(", "))
        })
    }

    /// Whether more than one had the recording.
    pub fn went_on(&self) -> bool {
        self.asked.len() > 1
    }

    /// When to stop waiting for the current one while someone else is there.
    /// Without anyone else there is nothing to gain, and it gets the time the
    /// connection or the engine allows.
    ///
    /// `speed` is what was measured with its model.
    pub fn due(&self, finished: Instant, length: Duration, speed: Option<f64>) -> Instant {
        let speed = speed.unwrap_or(UNKNOWN).max(SLOWEST);
        // Even a slow network carries sound ten times as fast as it's spoken.
        let work = length.mul_f64(TIMES_LONGER / speed) + length / 10;
        (self.since + LOADING).max(finished + ANSWERING) + work
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Refusal;

    fn computer(id: &str) -> Who {
        Who::Computer(id.into())
    }

    fn row() -> [Who; 3] {
        [computer("a"), computer("b"), Who::Here]
    }

    #[test]
    fn the_list_is_plain_text() {
        let text = serde_json::to_string(&row()).unwrap();
        assert_eq!(text, r#"["a","b","here"]"#);
        assert_eq!(serde_json::from_str::<Vec<Who>>(&text).unwrap(), row());
    }

    #[test]
    fn the_first_one_that_could_do_it_is_asked() {
        let who = |a, b, here| {
            let able = move |w: &Who| match w.computer() {
                Some("a") => a,
                Some(_) => b,
                None => here,
            };
            first(&row(), able).cloned().unwrap()
        };
        use Able::{No, Off, Perhaps, Yes};
        assert_eq!(who(Yes, Yes, Yes), computer("a"));
        assert_eq!(who(Perhaps, Yes, Yes), computer("a"));
        assert_eq!(who(Off, Yes, Yes), computer("b"));
        assert_eq!(who(No, Off, Yes), Who::Here);
        // Nobody could. One that is off may be back in time.
        assert_eq!(who(No, Off, No), computer("b"));
        assert_eq!(who(No, No, No), computer("a"));
        assert_eq!(first(&[], |_| Yes), None);
    }

    #[test]
    fn everyone_is_asked_once_and_the_one_before_is_cancelled() {
        let mut round = Round::new(computer("a"));
        let before = round.token().clone();
        let all = |_: &Who| Able::Yes;
        assert_eq!(round.next(&row(), all), Some(computer("b")));
        round.pass_on(computer("b"));
        assert!(before.is_cancelled() && !round.is_waiting_for(&before));
        assert!(round.is_waiting_for(&round.token().clone()));
        // The order was turned around meanwhile.
        let mut turned = row();
        turned.reverse();
        assert_eq!(round.next(&turned, all), Some(Who::Here));
        round.pass_on(Who::Here);
        assert_eq!(round.next(&row(), all), None);
    }

    #[test]
    fn one_that_is_still_connecting_is_no_reason_to_give_up() {
        let round = Round::new(computer("a"));
        let able = |_: &Who| Able::Perhaps;
        assert!(round.next(&row(), able).is_some());
        assert!(!round.has_another(&row(), able));
    }

    #[test]
    fn what_went_wrong_is_told_in_one_sentence() {
        let mut round = Round::new(computer("a"));
        assert_eq!(round.problem(), None);
        round.failed(&Problem::Unreachable, "a");
        assert_eq!(round.problem().unwrap(), "a didn’t answer");
        round.failed(&Problem::NoModel, "b");
        round.failed(&Problem::Failed, "this laptop");
        assert_eq!(
            round.problem().unwrap(),
            "a didn’t answer, b has no model yet and the model on this laptop failed"
        );
    }

    #[test]
    fn a_recording_that_is_too_long_goes_to_nobody_else() {
        let mut round = Round::new(computer("a"));
        round.failed(&Problem::TooLong, "a");
        assert_eq!(round.next(&row(), |_| Able::Yes), None);
        assert!(!round.has_another(&row(), |_| Able::Yes));
    }

    #[test]
    fn slow_computers_get_more_time() {
        let round = Round::new(Who::Here);
        let wait = |spoken: u64, speed| {
            let length = Duration::from_secs(spoken);
            let finished = round.since + length;
            (round.due(finished, length, speed) - finished).as_secs()
        };
        // A short sentence: the model may still be loading.
        assert_eq!(wait(5, Some(30.)), 16);
        // Twenty seconds in, it's ready.
        assert_eq!(wait(20, Some(30.)), 12);
        assert_eq!(wait(300, Some(30.)), 68);
        // Barely faster than speech, and unknown.
        assert_eq!(wait(20, Some(1.5)), 50);
        assert_eq!(wait(20, None), 70);
        // No worse than what the connection allows, which is 60 seconds more.
        assert!(wait(300, Some(0.01)) >= 3000);
    }

    #[test]
    fn a_connection_says_whether_someone_could_do_it() {
        let mut status = Status::default();
        assert_eq!(able(Link::Connected, &status), Able::Yes);
        status.machine.measured.insert("whisper".into(), 12.);
        assert_eq!(able(Link::Connected, &status), Able::No);
        assert_eq!(speed(&status), None);
        status.model = Some("whisper".into());
        assert_eq!(able(Link::Connected, &status), Able::Yes);
        assert_eq!(speed(&status), Some(12.));
        assert_eq!(able(Link::Connecting, &status), Able::Perhaps);
        assert_eq!(able(Link::Off, &status), Able::Off);
        assert_eq!(able(Link::WrongCertificate, &status), Able::No);
        let refused = Link::Refused(Refusal::NotPaired);
        assert_eq!(able(refused, &status), Able::No);
    }
}
