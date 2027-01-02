//! One program for everything: started without a command it is the app, and
//! with one it talks to the app that is already running.

mod background;
mod cli;
mod fakes;
mod serving;
mod session;
mod ui;

fn main() -> std::process::ExitCode {
    env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("warn,yappr=info,yappr_core=info"),
    )
    .format_timestamp(None)
    .init();
    cli::run(&std::env::args().skip(1).collect::<Vec<_>>())
}
