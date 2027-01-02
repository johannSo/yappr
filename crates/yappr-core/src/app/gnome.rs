//! The hub's part about GNOME. On every other desktop none of this runs.

use super::{Do, Event, Hub, spawn};
use crate::{
    desktop,
    gnome::{
        self, News, Shortcut, State, Typing,
        memory::Memory,
        notify,
        shortcut::{Key, Order, Pressed, Wanted},
    },
    insert::Environment,
    ipc::{Answer, Command},
    settings::Press,
    view::Notice,
};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

/// There from the moment GNOME is.
pub struct Gnome {
    environment: Environment,
    memory: Memory,
    /// To the thread that listens for the key.
    orders: Option<UnboundedSender<Order>>,
    looking: bool,
    /// The window system can't show the pill.
    no_pill: bool,
}

impl Hub {
    pub(super) fn desktop_appeared(&mut self, environment: &Environment) {
        if !desktop::is_gnome(environment) {
            self.gnome = None;
            self.view.gnome = None;
            return;
        }
        self.gnome = Some(Gnome {
            environment: environment.clone(),
            memory: Memory::new(&self.paths),
            orders: None,
            looking: false,
            no_pill: false,
        });
        self.view.gnome = Some(State::default());
        self.listen_for_key(false);
        self.look_at_gnome();
    }

    fn listen_for_key(&mut self, ask: bool) {
        let Some(gnome) = &mut self.gnome else { return };
        let (tx, orders) = unbounded_channel();
        gnome.orders = Some(tx);
        let (environment, memory) = (gnome.environment.clone(), gnome.memory.clone());
        let dictation = &self.view.settings.dictation;
        let talk = dictation.combination().to_string();
        let cancel = dictation.cancel_combination().to_string();
        let events = self.events.clone();
        spawn("shortcut", move || {
            let wanted = Wanted {
                talk: &talk,
                cancel: &cancel,
            };
            gnome::shortcut::listen(&environment, &memory, wanted, ask, orders, &|news| {
                let _ = events.send(Event::Gnome(news));
            });
        });
    }

    /// Asks GNOME for the key, or shows its window for changing it.
    pub(super) fn set_up_key(&mut self) {
        let Some(gnome) = &self.gnome else { return };
        let running = gnome.orders.as_ref().filter(|o| !o.is_closed());
        match running {
            Some(orders) => {
                if matches!(self.gnome_shortcut(), Some(Shortcut::On { .. })) {
                    let _ = orders.send(Order::Change);
                }
            }
            None => self.listen_for_key(true),
        }
    }

    fn gnome_shortcut(&self) -> Option<&Shortcut> {
        self.view.gnome.as_ref().map(|g| &g.shortcut)
    }

    pub(super) fn allow_typing(&mut self) {
        let (Some(gnome), Some(state)) = (&self.gnome, &mut self.view.gnome) else {
            return;
        };
        if state.typing == Typing::Asking {
            return;
        }
        state.typing = Typing::Asking;
        let (environment, memory) = (gnome.environment.clone(), gnome.memory.clone());
        let events = self.events.clone();
        spawn("ask for the keyboard", move || {
            // Whoever clicks this has changed their mind.
            memory.change(|k| k.no_keyboard = false);
            let _ = events.send(Event::Gnome(gnome::ask_for_keyboard(&environment, &memory)));
        });
    }

    pub(super) fn look_at_gnome(&mut self) {
        let (Some(gnome), Some(state)) = (&mut self.gnome, &self.view.gnome) else {
            return;
        };
        if gnome.looking || state.typing == Typing::Asking {
            return;
        }
        gnome.looking = true;
        let (environment, memory) = (gnome.environment.clone(), gnome.memory.clone());
        let events = self.events.clone();
        spawn("look at GNOME", move || {
            let _ = events.send(Event::Gnome(gnome::look(&environment, &memory)));
        });
    }

    pub(super) fn gnome_said(&mut self, news: News) {
        let (Some(gnome), Some(state)) = (&mut self.gnome, &mut self.view.gnome) else {
            return;
        };
        match news {
            News::Shortcut(shortcut) => state.shortcut = shortcut,
            News::Looked { fields, typing } => {
                gnome.looking = false;
                state.fields = fields;
                state.typing = typing;
            }
            News::Key(pressed) => {
                if let Some(command) = command(pressed, self.view.settings.dictation.press) {
                    self.command(command, Answer::nobody());
                }
            }
        }
    }

    pub(super) fn no_pill(&mut self) {
        if let Some(gnome) = &mut self.gnome {
            gnome.no_pill = true;
        }
    }

    /// Says what has gone wrong where there is no pill to say it.
    pub(super) fn notify(&self, notice: &Notice) {
        let Some(gnome) = self.gnome.as_ref().filter(|g| g.no_pill) else {
            return;
        };
        if !self.view.settings.dictation.overlay {
            return;
        }
        let Some((title, words, retry)) = words(notice) else {
            return;
        };
        let (environment, events) = (gnome.environment.clone(), self.events.clone());
        spawn("notification", move || {
            if notify::show(&environment, &title, words, retry.is_some())
                && let Some(entry) = retry
            {
                let _ = events.send(Event::Do(Do::RetryAndInsert { entry }));
            }
        });
    }
}

fn command(pressed: Pressed, press: Press) -> Option<Command> {
    match (pressed.key, pressed.down, press) {
        (Key::Talk, true, Press::Hold) => Some(Command::Start),
        (Key::Talk, false, Press::Hold) => Some(Command::Stop),
        (Key::Talk, true, Press::Once) => Some(Command::Toggle),
        (Key::Cancel, true, _) => Some(Command::Cancel),
        _ => None,
    }
}

/// A title, a line below it, and the entry that can be tried again.
fn words(notice: &Notice) -> Option<(String, &'static str, Option<i64>)> {
    match notice {
        // Nothing is wrong.
        Notice::Using(_) | Notice::OnClipboard => None,
        Notice::Copied => Some((
            "Copied instead".into(),
            "Your text is on the clipboard. Paste it where you want it.",
            None,
        )),
        Notice::Microphone => Some(("Mic disconnected".into(), "", None)),
        Notice::Plugin(trouble, more) => {
            Some((trouble.tell(*more), "Your text went on without it.", None))
        }
        Notice::Failed { entry, reason } => {
            Some((reason.clone(), "", (*entry != 0).then_some(*entry)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holding_and_pressing_send_different_commands() {
        let talk = |down| Pressed {
            key: Key::Talk,
            down,
        };
        assert_eq!(command(talk(true), Press::Hold), Some(Command::Start));
        assert_eq!(command(talk(false), Press::Hold), Some(Command::Stop));
        assert_eq!(command(talk(true), Press::Once), Some(Command::Toggle));
        assert_eq!(command(talk(false), Press::Once), None);
        let cancel = |down| Pressed {
            key: Key::Cancel,
            down,
        };
        for press in [Press::Hold, Press::Once] {
            assert_eq!(command(cancel(true), press), Some(Command::Cancel));
            assert_eq!(command(cancel(false), press), None);
        }
    }

    #[test]
    fn only_problems_become_notifications() {
        assert_eq!(words(&Notice::Using(None)), None);
        assert_eq!(words(&Notice::Copied).unwrap().0, "Copied instead");
        let failed = |entry| Notice::Failed {
            entry,
            reason: "Desktop is off".into(),
        };
        assert_eq!(words(&failed(3)).unwrap().2, Some(3));
        assert_eq!(words(&failed(0)).unwrap().2, None);
    }
}
