//! Where everything lives, following the XDG directories.

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};
pub use yappr_link::files::{private_dir, write_private};

/// One installation's folders. Tests make their own.
#[derive(Debug, Clone)]
pub struct Paths {
    pub config: PathBuf,
    pub data: PathBuf,
    pub state: PathBuf,
    pub runtime: PathBuf,
}

impl Paths {
    pub fn from_env() -> Result<Self> {
        let home = PathBuf::from(std::env::var_os("HOME").context("HOME isn't set")?);
        let dir = |variable: &str, default: &str| {
            std::env::var_os(variable)
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .unwrap_or_else(|| home.join(default))
                .join("yappr")
        };
        let runtime = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| {
                // A login without a session manager. Only this user's folder
                // will do: a shared one would let others reach the socket.
                PathBuf::from(format!("/run/user/{}", unsafe { libc::getuid() }))
            });
        Ok(Self {
            config: dir("XDG_CONFIG_HOME", ".config"),
            data: dir("XDG_DATA_HOME", ".local/share"),
            state: dir("XDG_STATE_HOME", ".local/state"),
            runtime,
        })
    }

    /// Everything below one folder.
    pub fn under(root: &Path) -> Self {
        Self {
            config: root.join("config"),
            data: root.join("data"),
            state: root.join("state"),
            runtime: root.join("run"),
        }
    }

    pub fn create(&self) -> Result<()> {
        for dir in [
            &self.config,
            &self.data,
            &self.state,
            &self.models(),
            &self.recordings(),
        ] {
            private_dir(dir)?;
        }
        Ok(())
    }

    pub fn settings(&self) -> PathBuf {
        self.config.join("settings.toml")
    }
    /// Where the user puts plugins.
    pub fn plugins(&self) -> PathBuf {
        self.config.join("plugins")
    }
    pub fn database(&self) -> PathBuf {
        self.data.join("yappr.db")
    }
    pub fn recordings(&self) -> PathBuf {
        self.data.join("recordings")
    }
    pub fn models(&self) -> PathBuf {
        self.data.join("models")
    }
    /// This computer's certificate and the credentials for paired ones.
    pub fn identity(&self) -> PathBuf {
        self.data.join("identity")
    }
    pub fn socket(&self) -> PathBuf {
        self.runtime.join("yappr-1.sock")
    }
    pub fn lock(&self) -> PathBuf {
        self.runtime.join("yappr-1.lock")
    }
    /// The old app's socket, to notice that it is still running.
    pub fn old_socket(&self) -> PathBuf {
        self.runtime.join("yappr.sock")
    }
    /// Where the old app kept its settings, newest place first.
    pub fn old_settings(&self) -> [PathBuf; 2] {
        [
            self.state.join("config.toml"),
            self.config.join("config.toml"),
        ]
    }
}

#[cfg(test)]
pub mod testing {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A folder that disappears with the test.
    pub struct Temp(pub PathBuf);

    impl Temp {
        #[allow(clippy::new_without_default)]
        pub fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("yappr-test-{}-{n}", std::process::id()));
            private_dir(&dir).unwrap();
            Self(dir)
        }

        pub fn paths(&self) -> Paths {
            let paths = Paths::under(&self.0);
            paths.create().unwrap();
            paths
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};

    #[test]
    fn files_and_folders_are_private() {
        let temp = testing::Temp::new();
        let paths = temp.paths();
        write_private(&paths.settings(), b"x").unwrap();
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&paths.settings()), 0o600);
        assert_eq!(mode(&paths.recordings()), 0o700);
        assert_eq!(fs::read_dir(&paths.config).unwrap().count(), 1);
    }
}
