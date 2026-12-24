//! The in-app updater (#45): Postino's [`SETUP`] for telaio-app's `Updater`, which runs the
//! checks, the downloads and the installs (`views/update.rs` holds the glue), plus what the About
//! pane reads about this copy and the one decision that needs Postino's own state
//! ([`needs_restart_confirmation`]).
//!
//! The feature exists only in builds made with `POSTINO_UPDATER=github` (the release CI sets it
//! for macOS, Windows and Linux) on a platform `telaio-update` knows. On Linux, a copy the install
//! script installed in a prefix the user can write (`~/.local` by default) downloads and installs
//! updates like macOS and Windows (#234); the other manual installs (the tarball, the AppImage, a
//! script install under `/usr/local`) only announce new versions, and a package managed copy
//! (deb, rpm, Arch, Flatpak) shows nothing.

use std::path::{Path, PathBuf};

use telaio_app::update::UpdaterSetup;
use telaio_update::{Platform, UpdaterConfig, flow};

pub use telaio_update::flow::{CheckStatus, ManualUpdate, ReadyUpdate};

use super::TabsState;

/// Postino's updater: releases of `tanisperez/postino`, `POSTINO_UPDATE_URL` to test an update
/// between pre-releases (`docs/releasing.md`).
pub const UPDATER: UpdaterConfig = UpdaterConfig {
    owner: "tanisperez",
    repo: "postino",
    app_name: "Postino",
    dir_name: "postino",
    url_env: "POSTINO_UPDATE_URL",
    version: CURRENT_VERSION,
};

/// The running version, what a manifest is compared against.
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The command that installs Postino on Linux and, run again, updates it. The same as on the
/// website.
pub const INSTALL_COMMAND: &str = "curl -fsSL https://postino.tanis.codes/install.sh | bash";

/// What Postino tells telaio-app's `Updater`.
pub static SETUP: UpdaterSetup = UpdaterSetup {
    config: UPDATER,
    build_flag: option_env!("POSTINO_UPDATER"),
    install_command: INSTALL_COMMAND,
};

/// Whether this copy only announces new versions instead of downloading and installing them:
/// a portable Windows copy, or a Linux copy other than a script install in a writable prefix
/// ([`flow::announces_only`]). Reads the filesystem, so call it once.
pub fn announces_only(platform: Option<Platform>, exe: Option<&Path>) -> bool {
    flow::announces_only(&UPDATER, platform, exe)
}

/// Where updates are downloaded: `postino/updates` under the OS cache folder.
pub fn download_dir() -> Option<PathBuf> {
    UPDATER.download_dir()
}

/// Whether restarting would lose unsaved edits, so the user must confirm first.
pub fn needs_restart_confirmation(tabs: &TabsState) -> bool {
    tabs.open_tabs().iter().any(|tab| tab.dirty)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn restart_needs_confirmation_only_with_dirty_tabs() {
        let mut tabs = TabsState::default();
        assert!(!needs_restart_confirmation(&tabs));
        tabs.open("a.postino", postino_core::Request::default());
        assert!(!needs_restart_confirmation(&tabs));
        tabs.set_dirty(0, true);
        assert!(needs_restart_confirmation(&tabs));
    }

    #[test]
    fn the_manifest_is_postino_s_latest_release() {
        assert_eq!(
            UPDATER.latest_url(),
            "https://github.com/tanisperez/postino/releases/latest/download/latest.json"
        );
    }

    #[test]
    fn downloads_go_under_the_postino_cache_dir() {
        if let Some(dir) = download_dir() {
            assert!(dir.ends_with("postino/updates"));
        }
    }
}
