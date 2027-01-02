//! What `Phone.kt` calls. None of this may panic: that would take the whole
//! app down.

use crate::{PHONE, TYPING};
use jni::{
    JNIEnv,
    objects::{JByteArray, JClass, JFloatArray, JString},
    sys::{jboolean, jfloat, jfloatArray, jint, jlong, jstring},
};
use std::{
    path::Path,
    ptr::null_mut,
    sync::{
        Mutex, OnceLock, PoisonError,
        mpsc::{Receiver, channel},
    },
    time::Duration,
};
use yappr_dots::{Colours, Scene, Small};
use yappr_phone::{
    Cant, Phone, Place, To,
    shared::Sound,
    tile::{Held, Tap},
    typing::{
        Hand, List, Press, Typing,
        field::Field,
        keys,
        layout::{Page, Point},
        words_back,
    },
    voice::{self, End, Opened},
};

/// What happened and Kotlin hasn't heard of yet.
static EVENTS: OnceLock<Mutex<Receiver<String>>> = OnceLock::new();

fn phone() -> Option<&'static Phone> {
    PHONE.get()
}

fn place(number: jint) -> Place {
    match number {
        0 => Place::App,
        1 => Place::Keyboard,
        3 => Place::Tile,
        4 => Place::VoiceMethod,
        5 => Place::VoiceRequest,
        _ => Place::Bubble,
    }
}

fn text(env: &mut JNIEnv, string: &JString) -> Option<String> {
    env.get_string(string).ok().map(String::from)
}

fn string(env: &JNIEnv, text: Option<String>) -> jstring {
    text.and_then(|t| env.new_string(t).ok())
        .map_or(null_mut(), |s| s.into_raw())
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Phone_nativeOpen<'l>(
    mut env: JNIEnv<'l>,
    _: JClass<'l>,
    dir: JString<'l>,
    name: JString<'l>,
) -> jboolean {
    android_logger::init_once(
        android_logger::Config::default()
            .with_tag("yappr")
            .with_max_level(log::LevelFilter::Info),
    );
    let (Some(dir), Some(name)) = (text(&mut env, &dir), text(&mut env, &name)) else {
        return 0;
    };
    let Some(phone) = crate::open(Path::new(&dir), &name) else {
        return 0;
    };
    EVENTS.get_or_init(|| {
        let (sender, receiver) = channel();
        phone.watch(move |event| {
            if let Ok(json) = serde_json::to_string(event) {
                let _ = sender.send(json);
            }
        });
        Mutex::new(receiver)
    });
    1
}

/// Waits for the next event. Null means there will never be one.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Phone_nativeNextEvent<'l>(
    env: JNIEnv<'l>,
    _: JClass<'l>,
) -> jstring {
    let next = EVENTS.get().and_then(|events| {
        let events = events.lock().unwrap_or_else(PoisonError::into_inner);
        events.recv().ok()
    });
    string(&env, next)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Phone_nativeSnapshot<'l>(
    env: JNIEnv<'l>,
    _: JClass<'l>,
) -> jstring {
    let snapshot = phone().and_then(|p| serde_json::to_string(&p.snapshot()).ok());
    string(&env, snapshot)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Phone_nativeEnter<'l>(
    _: JNIEnv<'l>,
    _: JClass<'l>,
    at: jint,
) {
    if let Some(phone) = phone() {
        phone.enter(place(at));
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Phone_nativeLeave<'l>(
    _: JNIEnv<'l>,
    _: JClass<'l>,
    at: jint,
) {
    if let Some(phone) = phone() {
        phone.leave(place(at));
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Phone_nativeReconnect<'l>(
    _: JNIEnv<'l>,
    _: JClass<'l>,
) {
    if let Some(phone) = phone() {
        phone.reconnect();
    }
}

/// The recording's number. Without one it's 0, or -1 if there is another
/// recording.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Phone_nativeStart<'l>(
    _: JNIEnv<'l>,
    _: JClass<'l>,
    at: jint,
    to_computer: jboolean,
    private: jboolean,
) -> jlong {
    let to = if to_computer == 0 {
        To::Phone
    } else {
        To::Computer
    };
    match phone().map(|p| p.start(place(at), to, private != 0)) {
        Some(Ok(id)) => id as jlong,
        Some(Err(Cant::Recording)) => -1,
        _ => 0,
    }
}

/// What a tap on the tile does. Kotlin has the same list.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Phone_nativeTap<'l>(
    _: JNIEnv<'l>,
    _: JClass<'l>,
    locked: jboolean,
    microphone: jboolean,
    notifications: jboolean,
) -> jint {
    let held = Held {
        locked: locked != 0,
        microphone: microphone != 0,
        notifications: notifications != 0,
    };
    phone().map_or(Tap::App, |p| p.tap(held)) as jint
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Phone_nativeAudio<'l>(
    env: JNIEnv<'l>,
    _: JClass<'l>,
    id: jlong,
    pcm: JByteArray<'l>,
) {
    if let (Some(phone), Ok(pcm)) = (phone(), env.convert_byte_array(&pcm)) {
        phone.audio(id as u64, &pcm);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Phone_nativeStop<'l>(
    _: JNIEnv<'l>,
    _: JClass<'l>,
    id: jlong,
) {
    if let Some(phone) = phone() {
        phone.stop(id as u64);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Phone_nativeCancel<'l>(
    _: JNIEnv<'l>,
    _: JClass<'l>,
    id: jlong,
) {
    if let Some(phone) = phone() {
        phone.cancel(id as u64);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Phone_nativeTyped<'l>(
    _: JNIEnv<'l>,
    _: JClass<'l>,
    id: jlong,
) {
    if let Some(phone) = phone() {
        phone.typed(id as u64);
    }
}

/// Another app shares a recording. Its number, or 0 if there can't be one.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Phone_nativeShare<'l>(
    _: JNIEnv<'l>,
    _: JClass<'l>,
) -> jlong {
    phone().and_then(Phone::share).map_or(0, |id| id as jlong)
}

/// How long the file says it is. False if the rest isn't needed.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Phone_nativeSharedLength<'l>(
    _: JNIEnv<'l>,
    _: JClass<'l>,
    id: jlong,
    microseconds: jlong,
) -> jboolean {
    let length = Duration::from_micros(u64::try_from(microseconds).unwrap_or(0));
    phone()
        .is_some_and(|p| p.shared_length(id as u64, length))
        .into()
}

/// False if the rest isn't needed.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Phone_nativeSharedSound<'l>(
    env: JNIEnv<'l>,
    _: JClass<'l>,
    id: jlong,
    rate: jint,
    channels: jint,
    encoding: jint,
    pcm: JByteArray<'l>,
) -> jboolean {
    let number = |n: jint| u32::try_from(n).unwrap_or(0);
    let sound = Sound {
        rate: number(rate),
        channels: number(channels),
        encoding: number(encoding),
    };
    match (phone(), env.convert_byte_array(&pcm)) {
        (Some(phone), Ok(pcm)) => phone.shared_sound(id as u64, sound, &pcm).into(),
        _ => 0,
    }
}

/// Waits for a computer, so never on the main thread.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Phone_nativeShared<'l>(
    _: JNIEnv<'l>,
    _: JClass<'l>,
    id: jlong,
    whole: jboolean,
) {
    if let Some(phone) = phone() {
        phone.shared(id as u64, whole != 0);
    }
}

/// How many levels there have been, for smooth movement between them.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Phone_nativeLevels<'l>(
    _: JNIEnv<'l>,
    _: JClass<'l>,
) -> jlong {
    phone().map_or(0, |p| p.levels().recent().0 as jlong)
}

/// How loud it is right now, from 0 to 1, for the glow around the bubble.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Phone_nativeLoudness<'l>(
    _: JNIEnv<'l>,
    _: JClass<'l>,
) -> jfloat {
    let levels = phone().map(|p| p.levels().recent().1).unwrap_or_default();
    // 0.05 is a quiet room.
    levels.first().map_or(0., |l| (l - 0.05).clamp(0., 1.))
}

fn floats(env: &JNIEnv, values: &[f32]) -> jfloatArray {
    let Ok(array) = env.new_float_array(values.len() as jint) else {
        return null_mut();
    };
    match env.set_float_array_region(&array, 0, values) {
        Ok(()) => array.into_raw(),
        Err(_) => null_mut(),
    }
}

/// The large display. `part` is how much of a sixteenth of a second has passed
/// since the last level.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Phone_nativeDots<'l>(
    env: JNIEnv<'l>,
    _: JClass<'l>,
    scene: jint,
    frame: jfloat,
    part: jfloat,
    colours: JFloatArray<'l>,
) -> jfloatArray {
    let mut given = [0.; 15];
    if env.get_float_array_region(&colours, 0, &mut given).is_err() {
        // Kotlin sees the exception that is waiting now.
        return null_mut();
    }
    let levels = phone().map(|p| p.levels().recent().1).unwrap_or_default();
    let colours = Colours::from_flat(&given);
    let dots = yappr_dots::flat(Scene::from_number(scene), frame, part, &levels, &colours);
    floats(&env, &dots)
}

/// The radius of every dot of the small one.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Phone_nativeSmallDots<'l>(
    env: JNIEnv<'l>,
    _: JClass<'l>,
    state: jint,
    frame: jfloat,
    part: jfloat,
) -> jfloatArray {
    let levels = phone().map(|p| p.levels().recent().1).unwrap_or_default();
    let dots = yappr_dots::flat_small(Small::from_number(state), frame, part, &levels);
    floats(&env, &dots)
}

// The keys. `Typing.kt` has the other side of these.

fn typing() -> Option<&'static Typing> {
    TYPING.get()
}

fn json(env: &JNIEnv, value: Option<impl serde::Serialize>) -> jstring {
    string(env, value.and_then(|v| serde_json::to_string(&v).ok()))
}

fn points(env: &JNIEnv, flat: &JFloatArray) -> Option<Vec<Point>> {
    let length = env.get_array_length(flat).ok()?;
    let mut values = vec![0.; usize::try_from(length).ok()?];
    env.get_float_array_region(flat, 0, &mut values).ok()?;
    Some(values.as_chunks().0.iter().map(|&[x, y]| (x, y)).collect())
}

/// What the phone speaks, such as `de-DE,en-US`. Only counts until someone
/// chooses.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Typing_nativeSpeak<'l>(
    mut env: JNIEnv<'l>,
    _: JClass<'l>,
    languages: JString<'l>,
) {
    let (Some(phone), Some(languages)) = (phone(), text(&mut env, &languages)) else {
        return;
    };
    let languages: Vec<String> = languages.split(',').map(str::to_owned).collect();
    let mut settings = phone.snapshot().settings.keyboard;
    let before = settings.clone();
    settings.speak(&languages);
    if settings != before {
        phone.change_settings(|s| s.keyboard.speak(&languages));
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Typing_nativeChoices<'l>(
    env: JNIEnv<'l>,
    _: JClass<'l>,
) -> jstring {
    let choices = phone().map(|p| p.snapshot().settings.keyboard.choices());
    json(&env, choices)
}

/// `code` is that of a choice.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Typing_nativeChoose<'l>(
    mut env: JNIEnv<'l>,
    _: JClass<'l>,
    code: JString<'l>,
) {
    if let (Some(phone), Some(code)) = (phone(), text(&mut env, &code)) {
        phone.change_settings(|s| s.keyboard.choose(&code));
    }
}

/// The keys get narrow for one thumb, or wide again.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Typing_nativeOneHanded<'l>(
    _: JNIEnv<'l>,
    _: JClass<'l>,
    on: jboolean,
    left: jboolean,
) {
    if let Some(phone) = phone() {
        phone.change_settings(|s| {
            s.keyboard.one_handed = on != 0;
            s.keyboard.hand = if left == 0 { Hand::Right } else { Hand::Left };
        });
    }
}

/// What kind of field it is, from the numbers of its `EditorInfo`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Typing_nativeField<'l>(
    env: JNIEnv<'l>,
    _: JClass<'l>,
    input: jint,
    options: jint,
) -> jstring {
    json(
        &env,
        Some(Field::from_android(input as u32, options as u32)),
    )
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Typing_nativeKeys<'l>(
    env: JNIEnv<'l>,
    _: JClass<'l>,
    input: jint,
    options: jint,
    page: jint,
) -> jstring {
    let field = Field::from_android(input as u32, options as u32);
    let layout = phone().map(|p| {
        let settings = p.snapshot().settings.keyboard;
        keys(field, Page::from_number(page), &settings)
    });
    json(&env, layout)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Typing_nativeBegin<'l>(
    mut env: JNIEnv<'l>,
    _: JClass<'l>,
    input: jint,
    options: jint,
    app: JString<'l>,
    before: JString<'l>,
) -> jstring {
    let app = text(&mut env, &app).unwrap_or_default();
    let before = text(&mut env, &before).unwrap_or_default();
    let field = Field::from_android(input as u32, options as u32);
    let now = typing().zip(phone()).map(|(typing, phone)| {
        typing.goes_into(&app);
        typing.begin(field, &phone.snapshot().settings.keyboard, &before)
    });
    json(&env, now)
}

/// The file with a list that is missing to suggest words, or to look for emoji.
/// Null if there is none.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Typing_nativeNeeds<'l>(
    env: JNIEnv<'l>,
    _: JClass<'l>,
    emoji: jboolean,
) -> jstring {
    let list = typing().and_then(|t| {
        if emoji == 0 {
            t.needs()
        } else {
            t.needs_emoji()
        }
    });
    string(&env, list.map(List::file))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Typing_nativeRead<'l>(
    mut env: JNIEnv<'l>,
    _: JClass<'l>,
    file: JString<'l>,
    list: JByteArray<'l>,
) {
    let file = text(&mut env, &file).and_then(|f| List::from_file(&f));
    // If that fails it's an empty one, or the keyboard would ask forever.
    let list = env.convert_byte_array(&list).unwrap_or_default();
    if let (Some(typing), Some(file)) = (typing(), file) {
        typing.read(file, &String::from_utf8_lossy(&list));
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Typing_nativeSearchEmoji<'l>(
    mut env: JNIEnv<'l>,
    _: JClass<'l>,
    query: JString<'l>,
) -> jstring {
    let query = text(&mut env, &query);
    json(&env, typing().zip(query).map(|(t, q)| t.search_emoji(&q)))
}

/// `what` is the same number as in `Typing.kt`. A place below 0 is none. The
/// field may not have said what is before the cursor.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Typing_nativePress<'l>(
    mut env: JNIEnv<'l>,
    _: JClass<'l>,
    what: jint,
    key: JString<'l>,
    x: jfloat,
    y: jfloat,
    before: JString<'l>,
    time: jlong,
) -> jstring {
    let before = text(&mut env, &before);
    let press = match what {
        1 => Press::Space,
        2 => Press::Enter,
        3 => Press::Delete,
        4 => Press::Shift,
        _ => {
            let key = text(&mut env, &key).unwrap_or_default();
            Press::Type(key, (x >= 0.).then_some((x, y)))
        }
    };
    let time = u64::try_from(time).unwrap_or_default();
    json(
        &env,
        typing().map(|t| t.press(press, before.as_deref(), time)),
    )
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Typing_nativePick<'l>(
    mut env: JNIEnv<'l>,
    _: JClass<'l>,
    word: JString<'l>,
    before: JString<'l>,
) -> jstring {
    let before = text(&mut env, &before);
    let word = text(&mut env, &word);
    json(
        &env,
        typing()
            .zip(word)
            .map(|(t, w)| t.pick(&w, before.as_deref())),
    )
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Typing_nativeInsert<'l>(
    mut env: JNIEnv<'l>,
    _: JClass<'l>,
    spoken: JString<'l>,
) -> jstring {
    let spoken = text(&mut env, &spoken);
    json(&env, typing().zip(spoken).map(|(t, s)| t.insert(&s)))
}

/// `path` has the columns and rows a finger came by, in turns.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Typing_nativeGlide<'l>(
    mut env: JNIEnv<'l>,
    _: JClass<'l>,
    path: JFloatArray<'l>,
    before: JString<'l>,
) -> jstring {
    let before = text(&mut env, &before);
    let path = points(&env, &path);
    json(
        &env,
        typing()
            .zip(path)
            .map(|(t, p)| t.glide(&p, before.as_deref())),
    )
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Typing_nativeMoved<'l>(
    mut env: JNIEnv<'l>,
    _: JClass<'l>,
    before: JString<'l>,
    selected: JString<'l>,
    after: JString<'l>,
    resume: jboolean,
) -> jstring {
    let before = text(&mut env, &before).unwrap_or_default();
    let selected = text(&mut env, &selected).unwrap_or_default();
    let after = text(&mut env, &after).unwrap_or_default();
    json(
        &env,
        typing().map(|t| t.moved(&before, &selected, &after, resume != 0)),
    )
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Typing_nativeFinish<'l>(
    env: JNIEnv<'l>,
    _: JClass<'l>,
) -> jstring {
    json(&env, typing().map(Typing::finish))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Typing_nativeSuggestions<'l>(
    env: JNIEnv<'l>,
    _: JClass<'l>,
) -> jstring {
    json(&env, typing().map(Typing::suggestions))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Typing_nativeSave<'l>(
    _: JNIEnv<'l>,
    _: JClass<'l>,
) {
    if let Some(typing) = typing() {
        typing.save();
    }
}

/// For the words before the cursor, how many characters to delete for one, for
/// two and so on.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Typing_nativeWordsBack<'l>(
    mut env: JNIEnv<'l>,
    _: JClass<'l>,
    before: JString<'l>,
) -> jstring {
    let before = text(&mut env, &before);
    json(&env, before.map(|b| words_back(&b)))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Typing_nativeNeverSuggest<'l>(
    mut env: JNIEnv<'l>,
    _: JClass<'l>,
    word: JString<'l>,
) -> jstring {
    let word = text(&mut env, &word);
    json(&env, typing().zip(word).map(|(t, w)| t.never_suggest(&w)))
}

/// Adds a word, here and on the computers. It waits for the disk.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Typing_nativeTeach<'l>(
    mut env: JNIEnv<'l>,
    _: JClass<'l>,
    word: JString<'l>,
) {
    if let (Some(phone), Some(word)) = (phone(), text(&mut env, &word)) {
        crate::add_word(phone, &word);
    }
}

/// Whether what was copied is kept at all.
fn keeps_clips() -> Option<&'static Typing> {
    let on = phone()?.snapshot().settings.keyboard.clipboard;
    typing().filter(|_| on)
}

/// `now` is the time in milliseconds. False if it isn't kept.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Typing_nativeCopied<'l>(
    mut env: JNIEnv<'l>,
    _: JClass<'l>,
    copied: JString<'l>,
    now: jlong,
) -> jboolean {
    let copied = text(&mut env, &copied);
    let kept = keeps_clips()
        .zip(copied)
        .is_some_and(|(t, c)| t.copied(&c, now.unsigned_abs()));
    kept.into()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Typing_nativeClips<'l>(
    env: JNIEnv<'l>,
    _: JClass<'l>,
    now: jlong,
) -> jstring {
    json(&env, keeps_clips().map(|t| t.clips(now.unsigned_abs())))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Typing_nativePinClip<'l>(
    mut env: JNIEnv<'l>,
    _: JClass<'l>,
    clip: JString<'l>,
    on: jboolean,
    now: jlong,
) {
    if let Some((typing, clip)) = typing().zip(text(&mut env, &clip)) {
        typing.pin_clip(&clip, on != 0, now.unsigned_abs());
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Typing_nativeDeleteClip<'l>(
    mut env: JNIEnv<'l>,
    _: JClass<'l>,
    clip: JString<'l>,
) {
    if let Some((typing, clip)) = typing().zip(text(&mut env, &clip)) {
        typing.delete_clip(&clip);
    }
}

// Speaking for another keyboard or app. `Voice.kt` has the other side of these.

/// What happens first when someone tapped a microphone there.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Voice_nativeFirst<'l>(
    env: JNIEnv<'l>,
    _: JClass<'l>,
    microphone: jboolean,
    password: jboolean,
    wanted: jboolean,
    trusted: jboolean,
) -> jstring {
    let opened = Opened {
        microphone: microphone != 0,
        password: password != 0,
        wanted: wanted != 0,
        trusted: trusted != 0,
    };
    json(&env, phone().map(|p| p.voice(opened)))
}

/// How to go back after this end, which has the name it has in Rust.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Voice_nativeBack<'l>(
    mut env: JNIEnv<'l>,
    _: JClass<'l>,
    end: JString<'l>,
) -> jstring {
    let end = text(&mut env, &end)
        .and_then(|end| serde_json::from_value::<End>(serde_json::Value::String(end)).ok());
    json(&env, phone().zip(end).map(|(p, end)| p.back(end)))
}

/// How the microphone button of this keyboard finds Yappr.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_johannso_yappr_Voice_nativeReaches<'l>(
    mut env: JNIEnv<'l>,
    _: JClass<'l>,
    package: JString<'l>,
) -> jstring {
    let package = text(&mut env, &package);
    json(&env, package.map(|p| voice::reaches(&p)))
}
