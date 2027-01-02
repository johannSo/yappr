//! Everything in Yappr that has no user interface.

pub mod app;
pub mod catalog;
pub mod clock;
pub mod combination;
pub mod desktop;
pub mod dictation;
pub mod download;
pub mod engine;
pub mod gnome;
pub mod grading;
pub mod handy;
pub mod history;
pub mod insert;
pub mod ipc;
mod keeper;
pub mod live;
pub mod machine;
pub mod media;
pub mod net;
pub mod paths;
pub mod player;
pub mod recommend;
pub mod recorder;
pub mod repetition;
pub mod report;
pub mod service;
pub mod settings;
pub mod setup;
pub mod shortcuts;
pub mod subprocess;
pub mod tray;
pub mod update;
pub mod view;
pub mod vocab;
pub mod worker;

pub use yappr_link::{audio, hex, languages, order, recording, version};
