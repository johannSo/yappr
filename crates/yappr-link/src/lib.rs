//! What the desktop app and the phone app share: how two devices find, trust
//! and talk to each other, and what a recording is. No engine, no window.

pub mod audio;
pub mod client;
pub mod code;
pub mod files;
pub mod languages;
pub mod levels;
pub mod order;
pub mod paired;
pub mod protocol;
pub mod recording;
pub mod request;
pub mod tls;

/// This version of Yappr. Tests of the updater can pretend to be another one,
/// but not in a finished build.
pub fn version() -> &'static str {
    #[cfg(debug_assertions)]
    {
        static PRETENDED: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
        let pretended = PRETENDED.get_or_init(|| std::env::var("YAPPR_TEST_VERSION").ok());
        if let Some(version) = pretended {
            return version;
        }
    }
    env!("CARGO_PKG_VERSION")
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The threads all connections share.
pub fn runtime() -> std::io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("network")
        .enable_all()
        .build()
}
