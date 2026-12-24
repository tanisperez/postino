//! The in-app updater's glue (#45): telaio-app's `Updater` runs the checks (one delayed at
//! startup, then periodically while the setting is on), the downloads, the restart confirmation
//! and the installation; Postino follows it and gives it the setting and the unsaved tabs.

use gpui_kit::prelude::*;
use gpui_kit::*;
use telaio_app::update::Updater;
use telaio_ui::components::NoticeButton;

use crate::state::update::{SETUP, needs_restart_confirmation};

use super::root::AppView;

impl AppView {
    /// The updater of this window, following the `check_updates` setting. The window repaints
    /// when it changes, for the button of the title bar and an open Settings, "About".
    pub(crate) fn new_updater(check_updates: bool, cx: &mut Context<Self>) -> Entity<Updater> {
        let updater = cx.new(|cx| Updater::new(&SETUP, check_updates, cx));
        cx.observe(&updater, |_, _, cx| cx.notify()).detach();
        updater
    }

    /// Whether this copy has the in-app updater. Cheap.
    pub(crate) fn updater_enabled(&self, cx: &App) -> bool {
        self.updater.read(cx).enabled()
    }

    /// Copies the install command, for a script install under a prefix that needs root.
    pub(crate) fn copy_update_command(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.updater
            .update(cx, |updater, cx| updater.copy_install_command(window, cx));
    }

    /// The command palette's and About's "Check for updates": runs the check whatever the
    /// setting says and reports the result in a notification.
    pub(crate) fn check_for_updates_manually(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.updater
            .update(cx, |updater, cx| updater.check_manually(window, cx));
    }

    /// The pending update, at the right of the title bar (#325), `None` while none was found. Its
    /// menu restarts to update or opens the release notes.
    pub(crate) fn render_update_button(&self, cx: &App) -> Option<NoticeButton> {
        let unsaved = needs_restart_confirmation(&self.state.tabs);
        telaio_app::update::title_bar_button(&self.updater, unsaved, None, cx)
    }

    /// The "restart" click of Settings, About: confirms first when a tab has unsaved changes, then installs.
    pub(crate) fn request_update_restart(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let unsaved = needs_restart_confirmation(&self.state.tabs);
        self.updater.update(cx, |updater, cx| {
            updater.request_restart(unsaved, window, cx)
        });
    }
}
