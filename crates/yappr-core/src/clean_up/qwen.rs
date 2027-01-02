//! The language model itself, see `qwen.cpp`.

use super::tokens::Tokens;
use anyhow::{Context, Result, bail};
use std::{
    ffi::{CStr, CString, c_char, c_int},
    os::unix::ffi::OsStrExt,
    path::Path,
    ptr::NonNull,
};

#[repr(C)]
struct Native {
    _private: [u8; 0],
}

unsafe extern "C" {
    fn yappr_qwen_open(
        path: *const c_char,
        threads: c_int,
        context: c_int,
        why: *mut c_char,
        room: usize,
    ) -> *mut Native;
    fn yappr_qwen_close(model: *mut Native);
    fn yappr_qwen_words(model: *const Native, merges: bool) -> usize;
    fn yappr_qwen_word(model: *const Native, merges: bool, i: usize) -> *const c_char;
    fn yappr_qwen_read(
        model: *mut Native,
        tokens: *const i32,
        count: c_int,
        past: c_int,
        wanted: c_int,
        next: *mut i32,
    ) -> bool;
}

pub struct Qwen {
    native: NonNull<Native>,
    /// What it has read so far.
    read: Vec<i32>,
    context: usize,
}

impl Drop for Qwen {
    fn drop(&mut self) {
        // It came from `yappr_qwen_open` and nobody else has it.
        unsafe { yappr_qwen_close(self.native.as_ptr()) };
    }
}

impl Qwen {
    /// ggml's module for this processor has to be loaded already.
    pub fn open(path: &Path, threads: i32, context: usize) -> Result<Self> {
        let path = CString::new(path.as_os_str().as_bytes())?;
        let mut why = [0; 200];
        // `why` ends in a zero, because `snprintf` writes at most its length.
        let native = unsafe {
            yappr_qwen_open(
                path.as_ptr(),
                threads,
                context.try_into()?,
                why.as_mut_ptr(),
                why.len(),
            )
        };
        let Some(native) = NonNull::new(native) else {
            let why = unsafe { CStr::from_ptr(why.as_ptr()) };
            bail!("the model can't be used: {}", why.to_string_lossy());
        };
        Ok(Self {
            native,
            read: Vec::new(),
            context,
        })
    }

    pub fn tokens(&self) -> Tokens {
        let list = |merges| {
            let native = self.native.as_ptr();
            let count = unsafe { yappr_qwen_words(native, merges) };
            // The model's file keeps them for as long as it's open.
            (0..count).map(move |i| unsafe {
                CStr::from_ptr(yappr_qwen_word(native, merges, i))
                    .to_string_lossy()
                    .into_owned()
            })
        };
        Tokens::new(list(false).collect(), list(true))
    }

    /// Goes back to the first `count` tokens.
    pub fn forget_after(&mut self, count: usize) {
        self.read.truncate(count);
    }

    pub fn has_read(&self) -> usize {
        self.read.len()
    }

    pub fn room(&self) -> usize {
        self.context - self.read.len()
    }

    /// Reads on, and gives the likeliest token after each of the last
    /// `wanted`.
    pub fn read(&mut self, tokens: &[i32], wanted: usize) -> Result<Vec<i32>> {
        if wanted > tokens.len() || tokens.len() > self.room() {
            bail!("the text is too long");
        }
        let mut next = vec![0; wanted];
        let done = unsafe {
            yappr_qwen_read(
                self.native.as_ptr(),
                tokens.as_ptr(),
                tokens.len().try_into()?,
                self.read.len().try_into()?,
                wanted.try_into().context("too many tokens")?,
                next.as_mut_ptr(),
            )
        };
        if !done {
            bail!("the model couldn't be computed");
        }
        self.read.extend_from_slice(tokens);
        Ok(next)
    }
}
