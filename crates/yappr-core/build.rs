//! Lets this crate's own tests find `libtranscribe` where cargo built it.
//! The app itself gets its rpath from `crates/yappr/build.rs`.
//!
//! It also builds what runs the clean-up model, on the ggml that the speech
//! engine has built: against its headers, and linked to its library.
use std::env;

const RUNNER: &str = "src/clean_up/qwen.cpp";

fn main() {
    println!("cargo:rerun-if-env-changed=DEP_TRANSCRIBE_CPP_LIB_DIR");
    println!("cargo:rerun-if-env-changed=DEP_TRANSCRIBE_CPP_INCLUDE_DIR");
    println!("cargo:rerun-if-changed={RUNNER}");
    let mut runner = cc::Build::new();
    runner.cpp(true).std("c++17").file(RUNNER);
    if let Ok(dir) = env::var("DEP_TRANSCRIBE_CPP_INCLUDE_DIR") {
        runner.include(dir);
    }
    runner.compile("yappr-qwen");
    if let Ok(dir) = env::var("DEP_TRANSCRIBE_CPP_LIB_DIR") {
        println!("cargo:rustc-link-arg=-Wl,-rpath,{dir}");
        println!("cargo:rustc-link-search=native={dir}");
    }
    println!("cargo:rustc-link-lib=dylib=ggml");
    println!("cargo:rustc-link-lib=dylib=ggml-base");
}
