//! The command palette (`Ctrl K` / `Cmd K`, and the title bar's search trigger): a centered overlay listing every open request,
//! environment and built-in action, fuzzy-filtered as the user types.
//!
//! Built on telaio-ui's `CommandPalette` (gpui-component's `Command` with no matching of its
//! own, the search row and the hints bar): every item this module hands it is kept as given, already ranked and
//! grouped by `state::palette::fuzzy_filter` (telaio-ui's matcher). The palette's own `CommandState` entity is a real
//! child of the render tree (`Command::render` returns it), so gpui redraws it on its own whenever
//! the query changes; this module's content closure simply reads that query fresh on every repaint
//! (the same "re-read on every repaint" pattern `views/settings.rs` documents) and rebuilds the
//! filtered, grouped item list from it. Because we never use `Command::item`/`.items()` (only
//! `.group()`, always all three, even when a group ends up empty), a matched item's
//! `IndexPath.section` is always 0 for Requests, 1 for Environments, 2 for Actions, which is what
//! lets `on_confirm` map straight back into `PaletteItemKind` without any extra bookkeeping.

use crate::state::features::Feature;
use gpui_kit::component::command::{CommandGroup, CommandItem};
use gpui_kit::component::*;
use gpui_kit::prelude::*;
use gpui_kit::*;
use postino_core::Method;
use rust_i18n::t;

use crate::state::env_color::EnvColor;
use crate::state::openapi_import::SourceKind;
use crate::state::palette::{self, ActionId, PaletteItem, PaletteItemKind};
use crate::theme::Palette;
use crate::theme::{PaletteExt, PostinoColors};
use crate::views::components::MethodBadge;
use telaio_ui::components::command_palette::highlighted_with;
use telaio_ui::components::{CommandPalette, PaletteHandles, palette_list, palette_row};

use super::root::AppView;
use super::{new_workspace, sidebar};

/// The three group headings, in the fixed order they are always shown (`Requests` first even
/// when empty, matching `IndexPath.section` 0/1/2, see the module doc comment). Built on every
/// repaint, so they follow the current language.
fn group_labels() -> [String; 3] {
    [
        t!("common.requests").into_owned(),
        t!("shell.palette.environments").into_owned(),
        t!("shell.palette.actions").into_owned(),
    ]
}

impl AppView {
    /// Opens the command palette. A no-op when a dialog is already open, so `Ctrl K` and the
    /// title bar trigger never stack a second one (same guard as `open_settings`).
    pub(crate) fn open_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        let weak = cx.weak_entity();
        CommandPalette::new(t!("shell.title_bar.search_hint")).open(
            window,
            cx,
            move |handles, _window, cx| render_palette_content(weak.clone(), handles, cx),
        );
    }
}

/// Reads the palette's current query, rebuilds the ranked, grouped item list from it, and
/// renders the `Command`.
fn render_palette_content(
    weak: WeakEntity<AppView>,
    handles: &PaletteHandles,
    cx: &mut App,
) -> AnyElement {
    let Some(view) = weak.upgrade() else {
        return div().into_any_element();
    };
    let all_items = build_all_items(&view, cx);
    let query = handles.query(cx).to_string();
    let ranked = palette::fuzzy_filter(&query, &all_items);

    // One ranked, ordered list of (item, matched char indices) per group, in `group_labels`'
    // fixed order, keeping each match's relative rank inside its own group.
    let mut sections: [Vec<(PaletteItem, Vec<usize>)>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    for (index, _score, matched) in ranked {
        let item = all_items[index].clone();
        let section = match item.kind {
            PaletteItemKind::Request(_) => 0,
            PaletteItemKind::Environment(_) => 1,
            PaletteItemKind::Action(_) | PaletteItemKind::OpenApiUpdate { .. } => 2,
        };
        sections[section].push((item, matched));
    }

    let active_environment = view.read(cx).state.active_environment.clone();
    let env_colors = view.read(cx).state.env_colors.clone();
    let palette = cx.palette();

    // Captured by `on_confirm` below, in the same order and shape as the groups pushed onto
    // `Command`, so `IndexPath{section, row}` maps straight back to a `PaletteItemKind` (see the
    // module doc comment).
    let confirm_kinds: Vec<Vec<PaletteItemKind>> = sections
        .iter()
        .map(|group| group.iter().map(|(item, _)| item.kind.clone()).collect())
        .collect();

    let mut command = palette_list(handles, cx);

    for (group_items, heading) in sections.iter().zip(group_labels()) {
        let mut group = CommandGroup::new().label(heading);
        for (item, matched) in group_items {
            let item = item.clone();
            let matched = matched.clone();
            let is_active_environment = matches!(
                &item.kind,
                PaletteItemKind::Environment(name) if name.as_deref() == active_environment.as_deref()
            );
            let env_color = match &item.kind {
                PaletteItemKind::Environment(Some(name)) => Some(env_colors.color(name)),
                _ => None,
            };
            let row_palette = palette.clone();
            group = group.item(CommandItem::new().child(move |_, cx| {
                render_item_row(
                    &item,
                    &matched,
                    is_active_environment,
                    env_color,
                    &row_palette,
                    cx,
                )
            }));
        }
        command = command.group(group);
    }

    command
        .on_confirm(move |index_path, window, cx| {
            let Some(kind) = confirm_kinds
                .get(index_path.section)
                .and_then(|group| group.get(index_path.row))
                .cloned()
            else {
                return;
            };
            window.close_dialog(cx);
            execute_palette_item(weak.clone(), kind, window, cx);
        })
        .into_any_element()
}

/// Builds the full, unranked item list: every request in the open workspace, every environment
/// (plus "No environment"), and every built-in action.
fn build_all_items(view: &Entity<AppView>, cx: &mut App) -> Vec<PaletteItem> {
    let read = view.read(cx);
    let requests = read
        .state
        .workspace
        .as_ref()
        .map(|workspace| palette::request_items(workspace.tree()))
        .unwrap_or_default();
    // From the Environments panel rows, never the folder: this runs on every repaint.
    let environments: Vec<String> = read.env_rows.iter().map(|row| row.name.clone()).collect();
    let mut items = requests;
    items.extend(palette::environment_items(&environments));
    let load_tests = read.feature_on(Feature::LoadTests);
    items.extend(
        palette::action_items(read.updater_enabled(cx))
            .into_iter()
            .filter(|item| {
                load_tests
                    || item.kind != palette::PaletteItemKind::Action(palette::ActionId::NewLoadTest)
            }),
    );
    items.extend(palette::openapi_update_items(&read.openapi_collections));
    let git_state = &read.git.read(cx).state;
    let git = match (
        &git_state.availability,
        &git_state.repo,
        read.state.workspace.is_some(),
    ) {
        (_, _, false) | (telaio_git_ui::state::GitAvailability::Detecting, _, _) => {
            palette::GitPalette::Unavailable
        }
        (telaio_git_ui::state::GitAvailability::Missing(_), _, _) => {
            palette::GitPalette::Unavailable
        }
        (_, telaio_git_ui::state::RepoState::NotARepo, _) => palette::GitPalette::NotARepo,
        (_, telaio_git_ui::state::RepoState::Repo { .. }, _) => palette::GitPalette::Repo,
        _ => palette::GitPalette::Unavailable,
    };
    // Off, Git lists no action (#316).
    let git = if read.feature_on(Feature::Git) {
        git
    } else {
        palette::GitPalette::Unavailable
    };
    items.extend(palette::git_action_items(git));
    items
}

/// Renders one row's content: a leading marker (method text for a request, a dot/ring/check for
/// an environment, an icon for an action), the label with its matched characters highlighted in
/// `accent_text`, and the shortcut hint on the right.
fn render_item_row(
    item: &PaletteItem,
    matched: &[usize],
    is_active_environment: bool,
    env_color: Option<EnvColor>,
    palette: &Palette,
    cx: &App,
) -> AnyElement {
    palette_row(
        render_leading(item, is_active_environment, env_color, palette),
        highlighted_with(&item.label, matched, palette.accent_text),
        item.shortcut.clone().map(SharedString::from),
        cx,
    )
}

/// The leading marker of one row, per `item.kind`. `env_color` is the color of a named
/// environment's row.
fn render_leading(
    item: &PaletteItem,
    is_active_environment: bool,
    env_color: Option<EnvColor>,
    palette: &Palette,
) -> AnyElement {
    match &item.kind {
        // The sidebar tree's colored badge, at its natural width: a fixed 34px column wrapped
        // `DELETE` and `OPTIONS` onto two lines. `detail` holds the method's own text, and
        // parsing it back is lossless (a custom method is kept verbatim).
        PaletteItemKind::Request(_) => match item.detail.as_deref().map(str::parse::<Method>) {
            Some(Ok(method)) => MethodBadge::inline(method).into_any_element(),
            _ => div().into_any_element(),
        },
        PaletteItemKind::Environment(_) => {
            let mut leading = div().flex_none().w(px(14.0)).flex().justify_center();
            leading = if is_active_environment {
                leading.child(
                    Icon::new(IconName::Check)
                        .small()
                        .text_color(palette.accent_text),
                )
            } else {
                match env_color {
                    Some(color) => leading.child(
                        div()
                            .size(px(7.0))
                            .rounded_full()
                            .bg(palette.env_color(color)),
                    ),
                    None => leading.child(
                        div()
                            .size(px(7.0))
                            .rounded_full()
                            .border_1()
                            .border_color(palette.fg_subtle),
                    ),
                }
            };
            leading.into_any_element()
        }
        PaletteItemKind::Action(action) => div()
            .flex_none()
            .w(px(14.0))
            .flex()
            .justify_center()
            .child(
                Icon::new(action_icon(*action))
                    .small()
                    .text_color(palette.fg_muted),
            )
            .into_any_element(),
        PaletteItemKind::OpenApiUpdate { .. } => div()
            .flex_none()
            .w(px(14.0))
            .flex()
            .justify_center()
            .child(
                Icon::new(gpui_kit::assets::IconName::RefreshCw)
                    .small()
                    .text_color(palette.fg_muted),
            )
            .into_any_element(),
    }
}

/// The icon shown for a built-in action's row.
fn action_icon(action: ActionId) -> gpui_kit::assets::IconName {
    use gpui_kit::assets::IconName as Lucide;
    match action {
        ActionId::Send => Lucide::SendHorizontal,
        ActionId::Save => Lucide::Save,
        ActionId::NewRequest => Lucide::Plus,
        ActionId::NewFolder => Lucide::FolderPlus,
        ActionId::RefreshCollections => Lucide::RefreshCw,
        ActionId::ImportOpenApi => Lucide::FileCode,
        ActionId::ImportOpenApiUrl => Lucide::Link,
        ActionId::ImportCollection | ActionId::ImportEnvironment | ActionId::UpdateFromPostman => {
            Lucide::Download
        }
        ActionId::ImportBruno | ActionId::UpdateFromBruno => Lucide::FolderInput,
        ActionId::OpenSettings => Lucide::Settings,
        ActionId::OpenShortcuts => Lucide::Keyboard,
        ActionId::NewWorkspace => Lucide::FolderPlus,
        ActionId::OpenWorkspace => Lucide::Folder,
        ActionId::SwitchWorkspace => Lucide::FolderClock,
        ActionId::ShowWhatsNew => Lucide::Sparkles,
        ActionId::NewLoadTest => Lucide::Gauge,
        ActionId::ToggleTheme => Lucide::Palette,
        ActionId::CheckForUpdates => Lucide::RefreshCw,
        ActionId::GitCommit | ActionId::GitCommitAndPush => Lucide::GitCommitHorizontal,
        ActionId::GitPush => Lucide::ArrowUp,
        ActionId::GitPull => Lucide::ArrowDown,
        ActionId::GitFetch => Lucide::RefreshCw,
        ActionId::GitNewBranch => Lucide::GitBranchPlus,
        ActionId::GitCheckoutBranch => Lucide::GitBranch,
        ActionId::GitShowLog => Lucide::GitGraph,
        ActionId::GitInit => Lucide::GitBranch,
    }
}

/// Executes a confirmed item: opens a request, switches environment, or runs a built-in action.
fn execute_palette_item(
    weak: WeakEntity<AppView>,
    kind: PaletteItemKind,
    window: &mut Window,
    cx: &mut App,
) {
    match kind {
        PaletteItemKind::Request(id) => {
            let _ = weak.update(cx, |view, cx| view.open_request(id, cx));
        }
        PaletteItemKind::Environment(name) => {
            let _ = weak.update(cx, |view, cx| view.select_environment(name, cx));
        }
        PaletteItemKind::Action(action) => execute_action(weak, action, window, cx),
        PaletteItemKind::OpenApiUpdate { source, .. } => {
            super::openapi_import::open_openapi_update(weak, &source, window, cx);
        }
    }
}

/// Runs one [`ActionId`], reusing the same entry points the title bar, sidebar and command
/// palette all share.
fn execute_action(weak: WeakEntity<AppView>, action: ActionId, window: &mut Window, cx: &mut App) {
    match action {
        ActionId::Send => {
            let _ = weak.update(cx, |view, cx| view.send_active_tab(cx));
        }
        ActionId::Save => {
            let _ = weak.update(cx, |view, cx| view.save_active_tab(cx));
        }
        ActionId::NewRequest => sidebar::open_new_request_dialog(weak, None, window, cx),
        ActionId::NewFolder => sidebar::open_new_folder_dialog(weak, None, window, cx),
        ActionId::RefreshCollections => {
            let _ = weak.update(cx, |view, cx| view.refresh_collections(cx));
        }
        ActionId::ImportOpenApi => {
            super::openapi_import::open_openapi_wizard(weak, SourceKind::File, window, cx);
        }
        ActionId::ImportOpenApiUrl => {
            super::openapi_import::open_openapi_wizard(weak, SourceKind::Url, window, cx);
        }
        ActionId::ImportCollection => {
            super::openapi_import::open_postman_wizard(weak, window, cx);
        }
        ActionId::ImportEnvironment | ActionId::UpdateFromPostman => {
            super::openapi_import::open_postman_wizard(weak, window, cx);
        }
        ActionId::ImportBruno | ActionId::UpdateFromBruno => {
            super::openapi_import::open_bruno_wizard(weak, window, cx);
        }
        ActionId::OpenSettings => {
            let _ = weak.update(cx, |view, cx| view.open_settings(window, cx));
        }
        ActionId::OpenShortcuts => {
            let _ = weak.update(cx, |view, cx| view.open_shortcuts(window, cx));
        }
        ActionId::NewWorkspace => new_workspace::open_new_workspace_dialog(weak, window, cx),
        ActionId::OpenWorkspace => sidebar::pick_workspace_folder(weak, window, cx),
        ActionId::SwitchWorkspace => {
            let _ = weak.update(cx, |view, cx| {
                view.workspace_switcher
                    .update(cx, |switcher, cx| switcher.open(window, cx))
            });
        }
        ActionId::ShowWhatsNew => {
            let _ = weak.update(cx, |view, cx| view.open_whats_new_tab(window, cx));
        }
        ActionId::NewLoadTest => {
            let _ = weak.update(cx, |view, cx| view.open_new_load_test_tab(cx));
        }
        ActionId::ToggleTheme => {
            let _ = weak.update(cx, |view, cx| view.toggle_theme(window, cx));
        }
        ActionId::CheckForUpdates => {
            let _ = weak.update(cx, |view, cx| view.check_for_updates_manually(window, cx));
        }
        ActionId::GitCommit | ActionId::GitCommitAndPush => {
            let push = action == ActionId::GitCommitAndPush;
            let _ = weak.update(cx, |view, cx| view.commit_from_palette(push, window, cx));
        }
        ActionId::GitPush => {
            let _ = weak.update(cx, |view, cx| {
                view.git.update(cx, |git, cx| {
                    let confirm = git.config().confirm_push;
                    git.start_push(confirm, window, cx)
                })
            });
        }
        ActionId::GitPull => {
            let _ = weak.update(cx, |view, cx| {
                view.git.update(cx, |git, cx| git.pull(false, window, cx))
            });
        }
        ActionId::GitFetch => {
            let _ = weak.update(cx, |view, cx| {
                view.git.update(cx, |git, cx| git.fetch(false, window, cx))
            });
        }
        ActionId::GitNewBranch => {
            let _ = weak.update(cx, |view, cx| {
                view.git.update(cx, |git, cx| {
                    git.new_branch_dialog(None, String::new(), window, cx)
                })
            });
        }
        ActionId::GitCheckoutBranch => {
            let _ = weak.update(cx, |view, cx| {
                let menu = view.branch_menu.read(cx).menu().clone();
                menu.update(cx, |menu, cx| menu.open(window, cx));
                cx.notify();
            });
        }
        ActionId::GitShowLog => {
            let _ = weak.update(cx, |view, cx| view.open_git_history(window, cx));
        }
        ActionId::GitInit => {
            let _ = weak.update(cx, |view, cx| {
                view.git
                    .update(cx, |git, cx| git.init_repository(window, cx))
            });
        }
    }
}
