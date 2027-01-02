//! The other process: it has the model, reads a text from each line of its
//! input and writes what the model makes of it. It ends with its input, so it
//! never outlives the app.

use super::{process::Reply, qwen::Qwen, tokens::Tokens};
use crate::engine;
use anyhow::{Context, Result, bail};
use std::{
    io::{BufRead, Write},
    path::Path,
};
use transcribe_cpp::{Backend, BackendMask};

/// What the model is told. A shorter version of what it was trained with did
/// as well in English and better in German, see docs/decisions.md.
const TASK: &str = "\
You clean up raw speech-to-text transcripts into written text that says exactly what the speaker meant.
Rules:
- Remove fillers (um, uh, ähm, äh) and repeated words. Keep the speaker's other words.
- When the speaker restarts or corrects themselves, keep only what they landed on.
- Fix the grammar, spelling, casing and punctuation. Do not reword a sentence that is already correct.
- Keep the language, every name and every number as they are.
- Do not add or drop content, change the meaning, answer, translate or summarize. Already-clean text comes back unchanged.
Output only the cleaned text.
";

/// Room for the task, a piece of text and its answer. More would only take
/// memory: a longer text comes in pieces.
const CONTEXT: usize = 1024;

/// How many tokens are guessed at once. Most of an answer is what was said, and
/// checking a guess is much faster than making up one token after the other.
const GUESSED: usize = 5;

/// How far ahead the answer may have jumped in what was said.
const JUMP: usize = 40;

pub fn run(model: &Path) -> Result<()> {
    keep_out_of_the_way();
    // Without the graphics modules: their memory is for the speech model, and
    // a broken driver can't get in the way.
    transcribe_cpp::init_backends_with(None::<&Path>, BackendMask::for_backend(Backend::Cpu))
        .context("the module for this processor can't be loaded")?;
    let mut cleaner = Cleaner::new(model)?;
    say(&Reply::Ready)?;
    for line in std::io::stdin().lock().lines() {
        let text: String = serde_json::from_str(&line?)?;
        say(&match cleaner.clean(&text) {
            Ok(text) => Reply::Text(text),
            Err(e) => Reply::Problem(format!("{e:#}")),
        })?;
    }
    Ok(())
}

fn say(reply: &Reply) -> Result<()> {
    let mut out = std::io::stdout().lock();
    serde_json::to_writer(&mut out, reply)?;
    out.write_all(b"\n")?;
    Ok(out.flush()?)
}

/// When memory runs out, this process goes first and not the app or whatever
/// the text is for. And if it crashes, what was said isn't written to a disk.
fn keep_out_of_the_way() {
    let _ = std::fs::write("/proc/self/oom_score_adj", "900");
    let none = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // It only reads the struct.
    unsafe { libc::setrlimit(libc::RLIMIT_CORE, &none) };
}

struct Cleaner {
    model: Qwen,
    tokens: Tokens,
    /// How much of what it has read is the task, which never changes.
    task: usize,
    between: Vec<i32>,
    end: i32,
}

impl Cleaner {
    fn new(path: &Path) -> Result<Self> {
        let mut model = Qwen::open(path, engine::threads(), CONTEXT)?;
        let tokens = model.tokens();
        let mark = |name| tokens.mark(name).with_context(|| format!("no {name}"));
        let (start, end) = (mark("<|im_start|>")?, mark("<|im_end|>")?);
        let mut task = vec![start];
        task.extend(tokens.of(&format!("system\n{TASK}")));
        task.push(end);
        task.extend(tokens.of("\n"));
        task.push(start);
        task.extend(tokens.of("user\n"));
        // It could think first. The empty thought says that it's done with that.
        let mut between = vec![end];
        between.extend(tokens.of("\n"));
        between.push(start);
        between.extend(tokens.of("assistant\n"));
        between.push(mark("<think>")?);
        between.extend(tokens.of("\n\n"));
        between.push(mark("</think>")?);
        between.extend(tokens.of("\n\n"));
        model.read(&task, 1)?;
        Ok(Self {
            task: model.has_read(),
            model,
            tokens,
            between,
            end,
        })
    }

    fn clean(&mut self, text: &str) -> Result<String> {
        self.model.forget_after(self.task);
        let mut said = self.tokens.of(text.trim());
        // An answer that goes on for longer isn't the text any more.
        let most = said.len() + said.len() / 3 + 16;
        if said.len() + self.between.len() + most + GUESSED > self.model.room() {
            bail!("the text is too long");
        }
        let question = [&said[..], &self.between].concat();
        let mut next = self.model.read(&question, 1)?[0];
        said.push(self.end);

        let mut answer = Vec::new();
        let mut at = 0;
        while next != self.end {
            answer.push(next);
            if answer.len() > most {
                bail!("the answer doesn't end");
            }
            // Where the answer goes on in what was said.
            let ahead = &said[at..said.len().min(at + JUMP)];
            let found = ahead.iter().position(|t| *t == next);
            let guess = match found {
                Some(n) => {
                    at += n + 1;
                    &said[at..said.len().min(at + GUESSED)]
                }
                None => &[],
            };
            let before = self.model.has_read();
            let batch = [&[next], guess].concat();
            let likely = self.model.read(&batch, batch.len())?;
            let right = guess.iter().zip(&likely).take_while(|(g, l)| g == l);
            let right = right.count();
            at += right;
            self.model.forget_after(before + 1 + right);
            // The end may have been guessed as well.
            if let Some(end) = guess[..right].iter().position(|t| *t == self.end) {
                answer.extend_from_slice(&guess[..end]);
                break;
            }
            answer.extend_from_slice(&guess[..right]);
            next = likely[right];
        }
        Ok(self.tokens.text(&answer))
    }
}
