//! The What's new tab (#189): telaio-app's `WhatsNewView`, with the notes embedded in the binary
//! (`state::whats_new::NOTES`). It is built the first time the tab opens and kept for the
//! session, so the Markdown is parsed once. Its "Show after an update" checkbox and Settings
//! share the `show_whats_new` setting.

use gpui_kit::*;
use telaio_app::whats_new::{WhatsNewEvent, WhatsNewView};

use crate::state::whats_new::NOTES;

use super::root::AppView;

impl AppView {
    /// Opens the What's new tab, or brings it to the front. Also the command palette's "Show
    /// what's new" action and the About pane's button.
    pub(crate) fn open_whats_new_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.whats_new.is_none() {
            let show = self.state.settings.show_whats_new;
            let view = cx.new(|cx| WhatsNewView::new(&postino_cli::IDENTITY, NOTES, show, cx));
            cx.subscribe_in(&view, window, |this, _, event, window, cx| match event {
                WhatsNewEvent::ShowAfterUpdate(on) => this.set_show_whats_new(*on, window, cx),
            })
            .detach();
            self.whats_new = Some(view);
        }
        self.state.tabs.open_whats_new();
        log::debug!("opened the what's new tab");
        cx.notify();
    }

    /// Renders the active What's new tab.
    pub(crate) fn render_whats_new(&self) -> AnyElement {
        match &self.whats_new {
            Some(view) => view.clone().into_any_element(),
            None => div().into_any_element(),
        }
    }

    /// The checkbox of the What's new tab follows the setting, also when Settings changes it.
    pub(crate) fn follow_show_whats_new(&mut self, cx: &mut Context<Self>) {
        let on = self.state.settings.show_whats_new;
        if let Some(view) = &self.whats_new {
            view.update(cx, |view, cx| view.set_show_after_update(on, cx));
        }
    }
}
