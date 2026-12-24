//! The title bar: the logo, "Postino", the workspace switcher, the search trigger, the
//! environment pill, the pending update (`views/update.rs`) and the settings gear. The Import menu
//! lives in the sidebar's header, next to "new folder". The window controls at the far right are drawn automatically by gpui-kit's
//! `TitleBar`, so nothing here adds them. The search trigger opens the command palette
//! (`views/command_palette.rs`); the settings gear opens Settings (`views/settings.rs`).

use std::path::Path;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::Button;
use gpui_kit::component::*;
use gpui_kit::prelude::*;
use gpui_kit::*;
use rust_i18n::t;

use crate::actions::OpenSwitcher;
use crate::state;
use crate::theme::Palette;
use crate::theme::PaletteExt;
use crate::theme::metrics::{ENV_PILL_HEIGHT, RADIUS_MD, SEARCH_TRIGGER_WIDTH, TITLE_BAR_HEIGHT};
use crate::views::components::NeutralButtonExt;
use telaio_ui::components::workspace_switcher::shown_path;
use telaio_ui::components::{
    SwitcherAction, SwitcherEvent, SwitcherGroup, SwitcherLocation, WorkspaceSwitcher,
    WorkspaceSwitcherState, copy_path, reveal_path,
};

use super::root::AppView;
use super::{new_workspace, sidebar};

impl AppView {
    /// Renders the whole title bar's content.
    pub(crate) fn render_title_bar(
        &mut self,
        weak: WeakEntity<Self>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = cx.palette();
        let mono_font = cx.theme().mono_font_family.clone();

        // gpui-kit's own default (34px) felt cramped; the window controls stretch with it.
        let update = self.render_update_button(cx).map(no_drag);
        let has_update = update.is_some();
        let bar = telaio_app::window::title_bar(window, cx)
            .h(px(TITLE_BAR_HEIGHT))
            .child(
                h_flex()
                    .size_full()
                    .items_center()
                    .gap_2()
                    .child(render_logo())
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Postino"))
                    .child(div().w(px(1.0)).h(px(16.0)).mx(px(4.0)).bg(palette.border))
                    .child(no_drag(self.render_workspace_switcher(&palette, cx)))
                    .child(div().flex_1())
                    .child(no_drag(self.render_env_picker(weak.clone(), cx)))
                    .children(update)
                    .child(no_drag(render_settings_gear(weak.clone(), &palette))),
            );

        // The search field is centered on the whole window, not in the gap between the side
        // groups: the environment pill changes width with the active environment's name, which
        // would otherwise move the field sideways. The overlay lives outside `TitleBar` because
        // the bar lays the window controls out beside its content, so centering inside the
        // content would be off by half of their width. The overlay has no handlers, so it does
        // not take mouse input away from the bar.
        div()
            .relative()
            .w_full()
            .flex_none()
            .child(bar)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    // The update button leaves less room at the right: in a narrow window the
                    // field shrinks, still centered, instead of going under the pill.
                    .when(has_update, |overlay| overlay.px(px(UPDATE_SIDE_RESERVE)))
                    .child(
                        div()
                            .occlude()
                            .w(px(SEARCH_TRIGGER_WIDTH))
                            .min_w_0()
                            .child(render_search_trigger(weak, &palette, mono_font)),
                    ),
            )
            .into_any_element()
    }

    /// Renders the workspace switcher: the folder icon, the open workspace's folder name (or a
    /// placeholder), a chevron, and telaio's switcher popover, the same as ted's (a filter, the
    /// open workspace with Copy path and Show in file manager, the recent workspaces, then Open
    /// folder and New workspace). Its data follows the view on every render, so a workspace
    /// removed with its X disappears while it stays open; telaio repaints only when it changed.
    fn render_workspace_switcher(&self, palette: &Palette, cx: &mut Context<Self>) -> AnyElement {
        self.sync_workspace_switcher(cx);
        let label = self
            .state
            .workspace
            .as_ref()
            .and_then(|workspace| workspace.root().file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| t!("shell.title_bar.no_workspace").into_owned());
        // The name and the whole path (with `~` for the home folder), and the shortcut.
        let tooltip = match &self.workspace_path {
            Some(path) => {
                let home = dirs::home_dir();
                format!("{label}\n{}", shown_path(path, true, home.as_deref()))
            }
            None => label.clone(),
        };

        let trigger = Button::new("workspace-switcher")
            .neutral_ghost(cx, palette.fg_muted)
            .h(px(ENV_PILL_HEIGHT))
            .px_2()
            .rounded(px(RADIUS_MD - 2.0))
            .text_color(palette.fg_muted)
            .icon(Icon::new(IconName::Folder).small())
            .label(label)
            .dropdown_caret(true)
            .tooltip_with_action(tooltip, &OpenSwitcher, None);
        WorkspaceSwitcher::new("workspace-switcher-popover", &self.workspace_switcher)
            .trigger(trigger)
            .into_any_element()
    }

    /// Gives the switcher the open workspace, the recent ones and the labels in the current
    /// language.
    fn sync_workspace_switcher(&self, cx: &mut App) {
        let current = self.workspace_path.clone();
        let location = current.clone().map(|path| SwitcherLocation {
            heading: t!("shell.title_bar.location").into_owned().into(),
            path,
            actions: vec![
                SwitcherAction::new(
                    COPY_PATH,
                    Lucide::Copy,
                    t!("shell.title_bar.copy_path").into_owned(),
                    "",
                ),
                SwitcherAction::new(
                    REVEAL,
                    Lucide::FolderSearch,
                    t!("shell.title_bar.reveal").into_owned(),
                    "",
                ),
            ],
        });
        let groups = vec![SwitcherGroup::folders(
            t!("shell.title_bar.recent").into_owned(),
            self.recent_workspaces.clone(),
        )];
        let footer = vec![
            SwitcherAction::new(
                OPEN_FOLDER,
                Lucide::FolderOpen,
                t!("common.open_folder").into_owned(),
                modifier_hint('O'),
            ),
            SwitcherAction::new(
                NEW_WORKSPACE,
                Lucide::FolderPlus,
                t!("common.new_workspace").into_owned(),
                "",
            ),
        ];
        self.workspace_switcher.update(cx, |switcher, cx| {
            switcher.set_placeholder(t!("shell.title_bar.filter_placeholder").into_owned());
            switcher.set_current(current, cx);
            switcher.set_location(location, cx);
            switcher.set_groups(groups, cx);
            switcher.set_footer(footer, cx);
        });
    }

    /// What the switcher asks for: open a recent workspace, forget one, or one of its actions.
    pub(crate) fn workspace_switcher_event(
        &mut self,
        _: &Entity<WorkspaceSwitcherState>,
        event: &SwitcherEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            SwitcherEvent::Open(path) => self.open_workspace_at(path, window, cx),
            SwitcherEvent::Forget(path) => self.forget_recent_workspace(path, cx),
            SwitcherEvent::Action(id) => match id.as_ref() {
                OPEN_FOLDER => sidebar::pick_workspace_folder(cx.weak_entity(), window, cx),
                NEW_WORKSPACE => {
                    new_workspace::open_new_workspace_dialog(cx.weak_entity(), window, cx)
                }
                COPY_PATH => {
                    if let Some(path) = &self.workspace_path {
                        copy_path(path.display().to_string(), window, cx);
                    }
                }
                REVEAL => {
                    if let Some(path) = &self.workspace_path {
                        reveal_path(path, true, cx);
                    }
                }
                _ => {}
            },
        }
    }

    /// Removes `path` from the recent workspace list, never from disk, and refreshes the list
    /// the switcher and the welcome tab show.
    fn forget_recent_workspace(&mut self, path: &Path, cx: &mut Context<Self>) {
        state::config::forget_workspace(path);
        self.recent_workspaces = state::config::recent_workspaces();
        log::debug!("removed a workspace from the recent list");
        cx.notify();
    }
}

/// The ids of the switcher's actions.
const COPY_PATH: &str = "copy-path";
const REVEAL: &str = "reveal";
const OPEN_FOLDER: &str = "open-folder";
const NEW_WORKSPACE: &str = "new-workspace";

/// Room kept at each side of the search field while the update button shows: the environment pill,
/// the button, the gear and the window controls.
const UPDATE_SIDE_RESERVE: f32 = 400.0;

/// Wraps an interactive title bar control so the mouse reaches it. `TitleBar` marks the whole bar
/// as a window drag area, and on Windows gpui answers `WM_NCHITTEST` with `HTCAPTION` for any
/// point whose hit test includes that area, so the system eats the clicks and hovers of every
/// control inside it. Occluding the control keeps the bar's area out of the hit test there.
fn no_drag(control: impl IntoElement) -> impl IntoElement {
    div().occlude().child(control)
}

/// The logo, 18 px (#312).
fn render_logo() -> impl IntoElement {
    super::logo::app_logo(18.0)
}

/// The `group` name of the search trigger, so its key hint follows the trigger's hover.
const SEARCH_TRIGGER_GROUP: &str = "title-bar-search-trigger";

/// The centered search trigger: opens the command palette (`views/command_palette.rs`). Its
/// border and its key hint's are `border_strong`, as ted's. Hovered, it takes an `accent` border
/// with a soft `accent` glow around it, both from the color theme, and its text steps up to
/// `fg_muted`; pressed, it takes the focused input look of the URL
/// bar (`accent` border and a 3 px `accent_subtle` ring), since releasing it focuses the palette's
/// search field.
fn render_search_trigger(
    weak: WeakEntity<AppView>,
    palette: &Palette,
    mono_font: SharedString,
) -> impl IntoElement {
    let border_strong = palette.border_strong;
    let fg_muted = palette.fg_muted;
    let accent = palette.accent;
    let accent_subtle = palette.accent_subtle;
    h_flex()
        .id("title-bar-search-trigger")
        .group(SEARCH_TRIGGER_GROUP)
        .w_full()
        .h(px(ENV_PILL_HEIGHT))
        .items_center()
        .gap_2()
        .px_2p5()
        .cursor_pointer()
        .rounded(px(RADIUS_MD - 1.0))
        .bg(palette.raised)
        .border_1()
        .border_color(border_strong)
        .text_color(palette.fg_subtle)
        .hover(move |style| {
            style
                .border_color(accent)
                .text_color(fg_muted)
                .shadow(search_glow(accent))
        })
        .active(move |style| {
            style.border_color(accent).shadow(vec![
                BoxShadow::new(px(0.0), px(0.0), accent_subtle).spread_radius(px(3.0)),
            ])
        })
        .child(Icon::new(IconName::Search).small())
        .child(
            div()
                .flex_1()
                .truncate()
                .child(t!("shell.title_bar.search_hint")),
        )
        .child(
            div()
                .font_family(mono_font)
                .text_size(px(11.0))
                .border_1()
                .border_color(border_strong)
                .rounded(px(4.0))
                .px(px(4.0))
                .child(modifier_hint('K')),
        )
        .on_click(move |_, window, cx| {
            let _ = weak.update(cx, |view, cx| view.open_command_palette(window, cx));
        })
}

/// The hover glow of the search trigger: a close and a wider layer of `accent`, centered on the
/// border, so the light fades out softly around it.
fn search_glow(accent: Hsla) -> Vec<BoxShadow> {
    vec![
        BoxShadow::new(px(0.0), px(0.0), accent.opacity(0.55)).blur_radius(px(5.0)),
        BoxShadow::new(px(0.0), px(0.0), accent.opacity(0.35)).blur_radius(px(15.0)),
    ]
}

/// The settings gear: opens the Settings modal (`views/settings.rs`).
fn render_settings_gear(weak: WeakEntity<AppView>, palette: &Palette) -> impl IntoElement {
    div()
        .id("title-bar-settings-gear")
        .size(px(ENV_PILL_HEIGHT))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .rounded(px(RADIUS_MD - 2.0))
        .text_color(palette.fg_muted)
        .hover(|style| style.bg(palette.hover))
        .active(|style| style.bg(palette.pressed))
        .child(Icon::new(IconName::Settings).with_size(px(16.0)))
        .on_click(move |_, window, cx| {
            let _ = weak.update(cx, |view, cx| view.open_settings(window, cx));
        })
}

/// `"Ctrl+<key>"` (`"Cmd+<key>"` on macOS): the key hints of the search trigger and the
/// switcher's "Open folder..." row.
fn modifier_hint(key: char) -> String {
    let modifier = if cfg!(target_os = "macos") {
        "Cmd"
    } else {
        "Ctrl"
    };
    format!("{modifier}+{key}")
}
