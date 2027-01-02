//! The rules of dictating: what each command and each event leads to.
//!
//! No audio, models, network or windows in here. [`Machine::handle`] takes one
//! input and returns what the app has to do about it, in order. Whoever runs
//! the machine feeds it from a single queue, so commands take effect in the
//! order they were given.
//!
//! Talking again while the last dictation is still being transcribed starts a
//! new recording straight away. The texts are inserted in the order they were
//! spoken.

use crate::spoken;
use std::collections::VecDeque;
use std::time::Duration;

/// Shorter recordings are an accidental tap.
pub const SHORTEST: Duration = Duration::from_millis(300);

/// One dictation, from pressing the key to the text at the cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Id(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Recording,
    Transcribing,
    Inserting,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    Start,
    Stop,
    Toggle,
    Cancel,
    /// Transcribe and insert an earlier recording that failed.
    Again,
    /// The longest allowed recording was reached.
    LimitReached(Id),
    /// The microphone is gone, or never opened.
    MicrophoneFailed(Id),
    /// The microphone has been closed and this much was captured.
    Captured {
        id: Id,
        length: Duration,
    },
    /// `None`: nobody spoke.
    Transcribed {
        id: Id,
        text: Option<String>,
    },
    TranscriptionFailed(Id),
    /// The text is in the focused app, or on the clipboard instead.
    Inserted(Id),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Open the microphone, and get the transcription ready meanwhile.
    Record(Id),
    /// Close the microphone and answer with [`Input::Captured`].
    FinishRecording(Id),
    /// Close the microphone and forget the audio.
    DiscardRecording(Id),
    Transcribe(Id),
    CancelTranscription(Id),
    Insert {
        id: Id,
        text: String,
    },
    /// The recording was too short, or silent. Forget it.
    Drop(Id),
    /// Nothing could be transcribed. Keep the audio and say so.
    Fail(Id),
    ReportMicrophone(Id),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Stage {
    /// The microphone is closing.
    Finishing,
    Transcribing,
    /// Transcribed, but an earlier dictation goes first.
    Waiting(String),
    Inserting,
}

#[derive(Debug, Default)]
pub struct Machine {
    next: u64,
    recording: Option<Id>,
    /// Finished recordings, oldest first.
    jobs: VecDeque<(Id, Stage)>,
}

impl Machine {
    pub fn new() -> Self {
        Self::default()
    }

    /// What to show. Recording wins, because that's what the user is doing.
    pub fn phase(&self) -> Phase {
        if self.recording.is_some() {
            return Phase::Recording;
        }
        match self.jobs.front() {
            None => Phase::Idle,
            Some((_, Stage::Inserting)) => Phase::Inserting,
            Some(_) => Phase::Transcribing,
        }
    }

    pub fn is_idle(&self) -> bool {
        self.phase() == Phase::Idle
    }

    pub fn handle(&mut self, input: Input) -> Vec<Action> {
        match input {
            Input::Start => self.start(),
            Input::Stop => self.stop(),
            Input::Toggle if self.recording.is_some() => self.stop(),
            Input::Toggle => self.start(),
            Input::Cancel => self.cancel(),
            Input::Again => {
                self.next += 1;
                let id = Id(self.next);
                self.jobs.push_back((id, Stage::Transcribing));
                vec![Action::Transcribe(id)]
            }
            Input::LimitReached(id) if self.recording == Some(id) => self.stop(),
            Input::MicrophoneFailed(id) if self.recording == Some(id) => {
                let mut actions = vec![Action::ReportMicrophone(id)];
                actions.extend(self.stop());
                actions
            }
            Input::Captured { id, length } => self.captured(id, length),
            Input::Transcribed { id, text } => self.transcribed(id, text),
            Input::TranscriptionFailed(id) if self.stage(id) == Some(&Stage::Transcribing) => {
                self.finish(id, Some(Action::Fail(id)))
            }
            Input::Inserted(id) if self.stage(id) == Some(&Stage::Inserting) => {
                self.finish(id, None)
            }
            // Late news about something already cancelled or finished.
            Input::LimitReached(_)
            | Input::MicrophoneFailed(_)
            | Input::TranscriptionFailed(_)
            | Input::Inserted(_) => Vec::new(),
        }
    }

    fn start(&mut self) -> Vec<Action> {
        if self.recording.is_some() {
            return Vec::new();
        }
        self.next += 1;
        let id = Id(self.next);
        self.recording = Some(id);
        vec![Action::Record(id)]
    }

    fn stop(&mut self) -> Vec<Action> {
        let Some(id) = self.recording.take() else {
            return Vec::new();
        };
        self.jobs.push_back((id, Stage::Finishing));
        vec![Action::FinishRecording(id)]
    }

    /// Cancels what is being recorded; otherwise everything not yet at the
    /// cursor. Text already being inserted is left to finish.
    fn cancel(&mut self) -> Vec<Action> {
        if let Some(id) = self.recording.take() {
            return vec![Action::DiscardRecording(id)];
        }
        let mut actions = Vec::new();
        self.jobs.retain(|(id, stage)| match stage {
            Stage::Inserting => true,
            Stage::Finishing => {
                actions.push(Action::DiscardRecording(*id));
                false
            }
            Stage::Transcribing | Stage::Waiting(_) => {
                actions.push(Action::CancelTranscription(*id));
                false
            }
        });
        actions
    }

    fn captured(&mut self, id: Id, length: Duration) -> Vec<Action> {
        if self.stage(id) != Some(&Stage::Finishing) {
            return Vec::new();
        }
        if length < SHORTEST {
            return self.finish(id, Some(Action::Drop(id)));
        }
        self.set_stage(id, Stage::Transcribing);
        vec![Action::Transcribe(id)]
    }

    fn transcribed(&mut self, id: Id, text: Option<String>) -> Vec<Action> {
        // Only the first answer counts, so a retry or a late reply can never
        // insert the same dictation twice.
        if self.stage(id) != Some(&Stage::Transcribing) {
            return Vec::new();
        }
        match text.filter(|t| !spoken::is_blank(t)) {
            None => self.finish(id, Some(Action::Drop(id))),
            Some(text) => {
                self.set_stage(id, Stage::Waiting(text));
                self.insert_next().into_iter().collect()
            }
        }
    }

    /// Takes `id` off the list and lets the next one through.
    fn finish(&mut self, id: Id, action: Option<Action>) -> Vec<Action> {
        self.jobs.retain(|(job, _)| *job != id);
        action.into_iter().chain(self.insert_next()).collect()
    }

    fn insert_next(&mut self) -> Option<Action> {
        let (id, stage) = self.jobs.front_mut()?;
        let Stage::Waiting(text) = stage else {
            return None;
        };
        let text = std::mem::take(text);
        *stage = Stage::Inserting;
        Some(Action::Insert { id: *id, text })
    }

    fn stage(&self, id: Id) -> Option<&Stage> {
        self.jobs.iter().find(|(job, _)| *job == id).map(|(_, s)| s)
    }

    fn set_stage(&mut self, id: Id, stage: Stage) {
        if let Some((_, s)) = self.jobs.iter_mut().find(|(job, _)| *job == id) {
            *s = stage;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: Duration = Duration::from_secs(3);
    const A: Id = Id(1);
    const B: Id = Id(2);

    fn captured(id: Id) -> Input {
        Input::Captured { id, length: LONG }
    }

    fn transcribed(id: Id, text: &str) -> Input {
        Input::Transcribed {
            id,
            text: Some(text.into()),
        }
    }

    fn insert(id: Id, text: &str) -> Action {
        Action::Insert {
            id,
            text: text.into(),
        }
    }

    /// Runs `inputs` and returns the machine with everything it asked for.
    fn after(inputs: impl IntoIterator<Item = Input>) -> (Machine, Vec<Action>) {
        let mut machine = Machine::new();
        let actions = inputs.into_iter().flat_map(|i| machine.handle(i)).collect();
        (machine, actions)
    }

    #[test]
    fn a_dictation_goes_from_key_to_cursor() {
        let mut m = Machine::new();
        assert_eq!(m.phase(), Phase::Idle);
        assert_eq!(m.handle(Input::Start), [Action::Record(A)]);
        assert_eq!(m.phase(), Phase::Recording);
        assert_eq!(m.handle(Input::Stop), [Action::FinishRecording(A)]);
        assert_eq!(m.phase(), Phase::Transcribing);
        assert_eq!(m.handle(captured(A)), [Action::Transcribe(A)]);
        assert_eq!(m.handle(transcribed(A, "Hi.")), [insert(A, "Hi.")]);
        assert_eq!(m.phase(), Phase::Inserting);
        assert_eq!(m.handle(Input::Inserted(A)), []);
        assert_eq!(m.phase(), Phase::Idle);
    }

    #[test]
    fn a_fast_tap_never_leaves_the_microphone_on() {
        let (mut m, actions) = after([Input::Start, Input::Stop]);
        assert_eq!(actions, [Action::Record(A), Action::FinishRecording(A)]);
        let length = Duration::from_millis(299);
        assert_eq!(
            m.handle(Input::Captured { id: A, length }),
            [Action::Drop(A)]
        );
        assert!(m.is_idle());
    }

    #[test]
    fn exactly_the_shortest_length_is_transcribed() {
        let (mut m, _) = after([Input::Start, Input::Stop]);
        let input = Input::Captured {
            id: A,
            length: SHORTEST,
        };
        assert_eq!(m.handle(input), [Action::Transcribe(A)]);
    }

    #[test]
    fn repeated_start_and_stray_stop_do_nothing() {
        let (mut m, _) = after([Input::Start]);
        assert_eq!(m.handle(Input::Start), []);
        assert_eq!(m.phase(), Phase::Recording);
        let (mut m, actions) = after([Input::Stop, Input::Cancel]);
        assert_eq!(actions, []);
        assert_eq!(m.handle(Input::Start), [Action::Record(A)]);
    }

    #[test]
    fn toggle_starts_and_stops() {
        let (m, actions) = after([Input::Toggle, Input::Toggle]);
        assert_eq!(actions, [Action::Record(A), Action::FinishRecording(A)]);
        assert_eq!(m.phase(), Phase::Transcribing);
    }

    #[test]
    fn cancelling_a_recording_discards_it() {
        let (mut m, actions) = after([Input::Start, Input::Cancel]);
        assert_eq!(actions, [Action::Record(A), Action::DiscardRecording(A)]);
        assert!(m.is_idle());
        // The key is released after cancelling.
        assert_eq!(m.handle(Input::Stop), []);
        assert_eq!(m.handle(captured(A)), []);
    }

    #[test]
    fn cancelling_while_the_microphone_closes_discards_the_recording() {
        let (mut m, _) = after([Input::Start, Input::Stop]);
        assert_eq!(m.handle(Input::Cancel), [Action::DiscardRecording(A)]);
        assert_eq!(m.handle(captured(A)), []);
        assert!(m.is_idle());
    }

    #[test]
    fn cancelling_a_transcription_ignores_its_late_answer() {
        let (mut m, _) = after([Input::Start, Input::Stop, captured(A)]);
        assert_eq!(m.handle(Input::Cancel), [Action::CancelTranscription(A)]);
        assert_eq!(m.handle(transcribed(A, "too late")), []);
        assert_eq!(m.handle(Input::TranscriptionFailed(A)), []);
        assert!(m.is_idle());
    }

    #[test]
    fn text_on_its_way_to_the_cursor_cannot_be_cancelled() {
        let (mut m, _) = after([Input::Start, Input::Stop, captured(A), transcribed(A, "x")]);
        assert_eq!(m.handle(Input::Cancel), []);
        assert_eq!(m.phase(), Phase::Inserting);
    }

    #[test]
    fn the_same_answer_twice_is_inserted_once() {
        let (mut m, _) = after([Input::Start, Input::Stop, captured(A)]);
        assert_eq!(m.handle(transcribed(A, "once")), [insert(A, "once")]);
        assert_eq!(m.handle(transcribed(A, "once")), []);
        assert_eq!(m.handle(Input::Inserted(A)), []);
        assert_eq!(m.handle(transcribed(A, "once")), []);
        assert!(m.is_idle());
    }

    #[test]
    fn silence_inserts_nothing() {
        for text in [None, Some("  ".to_owned())] {
            let (mut m, _) = after([Input::Start, Input::Stop, captured(A)]);
            assert_eq!(
                m.handle(Input::Transcribed { id: A, text }),
                [Action::Drop(A)]
            );
            assert!(m.is_idle());
        }
    }

    #[test]
    fn a_line_break_alone_is_inserted() {
        let (mut m, _) = after([Input::Start, Input::Stop, captured(A)]);
        let text = "\n".to_owned();
        assert_eq!(
            m.handle(Input::Transcribed {
                id: A,
                text: Some(text.clone())
            }),
            [Action::Insert { id: A, text }]
        );
    }

    #[test]
    fn a_failed_transcription_keeps_the_recording() {
        let (mut m, _) = after([Input::Start, Input::Stop, captured(A)]);
        assert_eq!(m.handle(Input::TranscriptionFailed(A)), [Action::Fail(A)]);
        assert!(m.is_idle());
    }

    #[test]
    fn losing_the_microphone_keeps_what_was_said() {
        let (mut m, _) = after([Input::Start]);
        assert_eq!(
            m.handle(Input::MicrophoneFailed(A)),
            [Action::ReportMicrophone(A), Action::FinishRecording(A)]
        );
        assert_eq!(m.handle(captured(A)), [Action::Transcribe(A)]);
        // The key is still held and released later.
        assert_eq!(m.handle(Input::Stop), []);
    }

    #[test]
    fn a_microphone_that_never_opened_leaves_nothing_behind() {
        let (mut m, _) = after([Input::Start, Input::MicrophoneFailed(A)]);
        let length = Duration::ZERO;
        assert_eq!(
            m.handle(Input::Captured { id: A, length }),
            [Action::Drop(A)]
        );
        assert!(m.is_idle());
    }

    #[test]
    fn the_limit_transcribes_and_only_stops_its_own_recording() {
        let (mut m, _) = after([Input::Start]);
        assert_eq!(m.handle(Input::LimitReached(Id(99))), []);
        assert_eq!(
            m.handle(Input::LimitReached(A)),
            [Action::FinishRecording(A)]
        );
        assert_eq!(m.handle(captured(A)), [Action::Transcribe(A)]);
    }

    #[test]
    fn talking_again_while_transcribing_keeps_the_order() {
        let (mut m, _) = after([Input::Start, Input::Stop, captured(A)]);
        assert_eq!(m.handle(Input::Start), [Action::Record(B)]);
        assert_eq!(m.phase(), Phase::Recording);
        m.handle(Input::Stop);
        assert_eq!(m.handle(captured(B)), [Action::Transcribe(B)]);
        // The second is ready first, and waits.
        assert_eq!(m.handle(transcribed(B, "second")), []);
        assert_eq!(m.handle(transcribed(A, "first")), [insert(A, "first")]);
        assert_eq!(m.handle(Input::Inserted(A)), [insert(B, "second")]);
        assert_eq!(m.handle(Input::Inserted(B)), []);
        assert!(m.is_idle());
    }

    #[test]
    fn a_waiting_text_goes_through_when_the_one_before_it_fails_or_is_silent() {
        for (input, first) in [
            (Input::TranscriptionFailed(A), Action::Fail(A)),
            (Input::Transcribed { id: A, text: None }, Action::Drop(A)),
        ] {
            let (mut m, _) = after([
                Input::Start,
                Input::Stop,
                captured(A),
                Input::Start,
                Input::Stop,
                captured(B),
                transcribed(B, "second"),
            ]);
            assert_eq!(m.handle(input), [first, insert(B, "second")]);
        }
    }

    #[test]
    fn cancelling_a_new_recording_leaves_the_earlier_one_alone() {
        let (mut m, _) = after([Input::Start, Input::Stop, captured(A), Input::Start]);
        assert_eq!(m.handle(Input::Cancel), [Action::DiscardRecording(B)]);
        assert_eq!(
            m.handle(transcribed(A, "still here")),
            [insert(A, "still here")]
        );
    }

    /// Every sequence of four commands and events, checked for the promises
    /// that matter most.
    #[test]
    fn no_sequence_leaves_the_microphone_open_or_inserts_twice() {
        let step = |n: usize, id: Id| match n {
            0 => Input::Start,
            1 => Input::Stop,
            2 => Input::Toggle,
            3 => Input::Cancel,
            4 => Input::MicrophoneFailed(id),
            5 => Input::LimitReached(id),
            6 => captured(id),
            7 => transcribed(id, "t"),
            8 => Input::TranscriptionFailed(id),
            _ => Input::Inserted(id),
        };
        for code in 0..20usize.pow(4) {
            let mut machine = Machine::new();
            let (mut open, mut inserted) = (None, Vec::new());
            let ids = (0..4).map(|p| code / 20usize.pow(p) % 20);
            for input in ids.map(|n| step(n / 2, if n % 2 == 0 { A } else { B })) {
                for action in machine.handle(input) {
                    match action {
                        Action::Record(id) => assert_eq!(open.replace(id), None),
                        Action::FinishRecording(id) => assert_eq!(open.take(), Some(id)),
                        Action::DiscardRecording(id) if open == Some(id) => open = None,
                        Action::Insert { id, .. } => {
                            assert!(!inserted.contains(&id));
                            inserted.push(id);
                        }
                        _ => {}
                    }
                }
                assert_eq!(open.is_some(), machine.phase() == Phase::Recording);
            }
            machine.handle(Input::Stop);
            assert_ne!(machine.phase(), Phase::Recording);
        }
    }

    #[test]
    fn a_failed_recording_can_be_tried_again_and_is_inserted_once() {
        let mut m = Machine::new();
        let actions = m.handle(Input::Again);
        let [Action::Transcribe(id)] = actions[..] else {
            panic!("{actions:?}");
        };
        assert_eq!(m.phase(), Phase::Transcribing);
        let text = || Some("hi".to_owned());
        assert_eq!(
            m.handle(Input::Transcribed { id, text: text() }),
            [Action::Insert {
                id,
                text: "hi".into()
            }]
        );
        assert_eq!(m.handle(Input::Transcribed { id, text: text() }), []);
        m.handle(Input::Inserted(id));
        assert!(m.is_idle());
    }
}
