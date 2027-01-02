//! The phone app around `yappr-phone`, which decides everything. The screens
//! reach it through the commands here, the keyboard and the bubble through
//! `android.rs`. All of them share one [`Phone`], because Android runs them in
//! one process.

use serde::Serialize;
use std::{
    path::Path,
    sync::{Mutex, OnceLock, PoisonError},
};
use tauri::{AppHandle, Emitter, Manager};
use yappr_link::{
    client::PairError,
    languages::{self, Language},
    order::Who,
    protocol::Refusal,
};
use yappr_phone::{
    Event, Phone, Settings, Snapshot, history::Entry, shared::Shown, taught::Word, typing::Typing,
};

#[cfg(target_os = "android")]
mod android;

/// Opens it the first time, whoever comes first.
fn open(dir: &Path, name: &str) -> Option<&'static Phone> {
    static OPENING: Mutex<()> = Mutex::new(());
    let _one_at_a_time = OPENING.lock().unwrap_or_else(PoisonError::into_inner);
    if PHONE.get().is_none() {
        match Phone::open(dir, name) {
            Ok(phone) => {
                let _ = TYPING.set(Typing::open(dir));
                know_words(&phone);
                let same = phone.clone();
                phone.watch(move |event| {
                    if *event == Event::Words {
                        know_words(&same);
                    }
                });
                let _ = PHONE.set(phone);
            }
            Err(e) => log::error!("Yappr can't start: {e:#}"),
        }
    }
    PHONE.get()
}

/// The keyboard suggests the words someone added and never corrects them.
fn know_words(phone: &Phone) {
    if let Some(typing) = TYPING.get() {
        typing.set_taught(phone.words().into_iter().map(|w| w.text).collect());
    }
}

fn add_word(phone: &Phone, word: &str) -> bool {
    if let Some(typing) = TYPING.get() {
        typing.allow(word.trim());
    }
    phone.teach(word)
}

static PHONE: OnceLock<Phone> = OnceLock::new();
/// The keyboard's part that knows words. It's there as soon as the phone is.
static TYPING: OnceLock<Typing> = OnceLock::new();

type Result<T> = std::result::Result<T, String>;

fn phone() -> Result<&'static Phone> {
    PHONE.get().ok_or_else(|| "storage".to_owned())
}

#[tauri::command]
fn snapshot() -> Result<Snapshot> {
    Ok(phone()?.snapshot())
}

/// The screens have words for these.
fn code(e: PairError) -> &'static str {
    match e {
        PairError::NotACode => "not-a-code",
        PairError::Unreachable => "unreachable",
        PairError::WrongCertificate => "wrong-computer",
        PairError::Refused(Refusal::BadCode) => "used-code",
        PairError::Refused(Refusal::TooManyAttempts) => "too-many",
        PairError::Refused(Refusal::YouAreTooOld) => "phone-too-old",
        PairError::Refused(Refusal::IAmTooOld) => "computer-too-old",
        PairError::Refused(_) => "refused",
    }
}

#[tauri::command]
async fn pair(text: String) -> Result<()> {
    let phone = phone()?;
    // It waits for the network, which Tauri's own threads mustn't do.
    let paired = tauri::async_runtime::spawn_blocking(move || phone.pair(&text));
    let result = paired.await.map_err(|_| "unreachable".to_owned())?;
    result.map_err(|e| code(e).to_owned())
}

#[tauri::command]
fn unpair(id: String) -> Result<()> {
    phone()?.unpair(&id);
    Ok(())
}

#[tauri::command]
fn choose(id: String) -> Result<()> {
    phone()?.choose(&id);
    Ok(())
}

#[tauri::command]
fn sort(order: Vec<Who>) -> Result<()> {
    phone()?.sort(order);
    Ok(())
}

#[tauri::command]
fn reconnect() -> Result<()> {
    phone()?.reconnect();
    Ok(())
}

#[tauri::command]
fn change_settings(settings: Settings) -> Result<()> {
    phone()?.change_settings(|s| {
        // These are only changed by `choose` and `sort`. The screens may still
        // show the ones before.
        let (computer, order) = (s.computer.take(), s.order.take());
        let keyboard = std::mem::take(&mut s.keyboard);
        *s = Settings {
            computer,
            order,
            ..settings
        };
        s.keyboard.keep_from(&keyboard);
    });
    Ok(())
}

#[tauri::command]
fn history() -> Result<Vec<Entry>> {
    Ok(phone()?.history())
}

/// Not on the window's thread: half an hour of sound takes a moment to read.
#[tauri::command(async)]
fn again(id: u64) -> Result<()> {
    phone()?.again(id).map_err(|e| format!("{e:?}"))
}

#[tauri::command]
fn delete(id: u64) -> Result<()> {
    phone()?.delete(id);
    Ok(())
}

#[tauri::command]
fn clear_history() -> Result<()> {
    phone()?.clear_history();
    Ok(())
}

/// What another app shared, while its page is open.
#[tauri::command]
fn shown() -> Result<Option<Shown>> {
    Ok(phone()?.shown())
}

#[tauri::command]
fn close_shown(id: u64) -> Result<()> {
    phone()?.close_shown(id);
    Ok(())
}

/// The own words the keyboard learned, and which follow each other.
#[tauri::command]
fn forget_words() -> Result<()> {
    let typing = TYPING.get().ok_or("storage")?;
    typing.forget().map_err(|e| {
        log::error!("{e:#}");
        "storage".to_owned()
    })
}

/// Those someone added on purpose, here or on a computer.
#[tauri::command]
fn words() -> Result<Vec<Word>> {
    Ok(phone()?.words())
}

/// False if it can't be a word.
#[tauri::command]
fn teach(word: String) -> Result<bool> {
    Ok(add_word(phone()?, &word))
}

#[tauri::command]
fn unteach(word: String) -> Result<()> {
    phone()?.unteach(&word);
    Ok(())
}

#[derive(Serialize)]
struct Loudness {
    count: u64,
    levels: Vec<f32>,
}

/// How loud it was lately, newest first, for the dots.
#[tauri::command]
fn levels() -> Result<Loudness> {
    let (count, levels) = phone()?.levels().recent();
    Ok(Loudness { count, levels })
}

/// Every language, those most people look for first.
#[tauri::command]
fn languages() -> Vec<Language> {
    let common = languages::COMMON.iter().filter_map(|c| languages::find(c));
    let rest = languages::all()
        .iter()
        .filter(|l| !languages::COMMON.contains(&l.code));
    common.chain(rest).copied().collect()
}

fn listen(app: AppHandle) {
    // On Android `MainActivity.kt` was first. This is for working on the
    // screens on a computer.
    if let Ok(dir) = app.path().app_data_dir() {
        open(&dir.join("yappr"), "phone");
    }
    if let Some(phone) = PHONE.get() {
        phone.watch(move |event| {
            let _ = app.emit("phone", event);
        });
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    // The scanner only exists on phones.
    #[cfg(mobile)]
    let builder = builder.plugin(tauri_plugin_barcode_scanner::init());
    builder
        .setup(|app| {
            listen(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            snapshot,
            pair,
            unpair,
            choose,
            sort,
            reconnect,
            change_settings,
            history,
            again,
            delete,
            clear_history,
            shown,
            close_shown,
            forget_words,
            words,
            teach,
            unteach,
            levels,
            languages,
        ])
        .run(tauri::generate_context!())
        .expect("the app can be started");
}
