//! `AppView`'s side of the Git integration: what only Postino knows. It gives [`GitModel`] the
//! open workspace and the settings, follows its [`GitEvent`]s into the collections and the tabs,
//! and answers the Git views through [`PostinoGitHost`].

use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::*;
use gpui_kit::*;
use postino_core::Method;
use postino_workspace::Node;
use rust_i18n::t;
use telaio_editor::EditorView;
use telaio_git::{Executable, PullMode, Repo};
use telaio_git_ui::{
    CustomDiffMode, GitSettings, GitSettingsEvent, HistoryLayout, WrittenSecretCheck,
};

use crate::state::git_diff::{environment_name, request_id, request_location};
use crate::state::settings::{GitCommitAction, GitDiffMode, GitPull, Settings, SettingsCategory};
use crate::theme::PaletteExt;
use crate::views::components::MethodBadge;

use super::super::root::AppView;
use super::request_diff::{RequestDiffView, has_request_mode};
use super::{BranchMenu, GitConfig, GitEvent, GitHost, GitModel, GitPanel};

/// The start of the message of the stashes Postino makes itself on "Stash and check out".
const AUTO_STASH_PREFIX: &str = "postino-auto:";

/// The ends of the names of Postino's secret files: the local environments.
const SECRET_SUFFIXES: &[&str] = &[".local.env"];

/// The `.gitignore` of a new repository: the local environments and the run history.
pub(crate) const GITIGNORE: &str = postino_workspace::GITIGNORE;

/// The size of the icons of the panel's rows.
const ICON_SIZE: f32 = 18.0;

/// The model's settings, from Postino's.
pub(crate) fn git_config(settings: &Settings) -> GitConfig {
    GitConfig {
        executable: match &settings.git_executable {
            Some(path) => Executable::Path(path.clone()),
            None => Executable::Auto,
        },
        fetch_automatically: settings.git_fetch_automatically,
        confirm_push: settings.git_confirm_push,
        confirm_discard: settings.git_confirm_discard,
        enter_pushes: settings.git_commit_action == GitCommitAction::CommitAndPush,
        // Request shows side by side the files that are not requests.
        diff_side_by_side: settings.git_diff_mode != GitDiffMode::Unified,
        diff_custom_view: settings.git_diff_mode == GitDiffMode::Request,
        auto_stash_prefix: AUTO_STASH_PREFIX,
        pull_mode: match settings.git_pull {
            GitPull::FollowConfig => PullMode::FollowConfig,
            GitPull::Merge => PullMode::Merge,
            GitPull::Rebase => PullMode::Rebase,
        },
        secret_suffixes: SECRET_SUFFIXES,
        block_secrets: settings.git_block_secrets,
        written_secret: Some(WrittenSecretCheck(holds_written_secret)),
        gitignore: GITIGNORE,
        ..GitConfig::default()
    }
}

/// Whether the file at `path` is a request with a secret written in it (#324), for the Git
/// panel's block. Anything else, or a request that cannot be read, holds none.
fn holds_written_secret(path: &Path) -> bool {
    if path
        .extension()
        .is_none_or(|extension| extension != "postino")
    {
        return false;
    }
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| postino_format::parse(&text).ok())
        .is_some_and(|request| !postino_core::secrets::literal_secrets(&request).is_empty())
}

/// The method of every request of the collections, by its id (its path in the workspace), for
/// the panel's rows.
pub(crate) fn request_methods(tree: &[Node]) -> HashMap<String, Method> {
    fn walk(nodes: &[Node], methods: &mut HashMap<String, Method>) {
        for node in nodes {
            match node {
                Node::Folder(folder) => walk(&folder.children, methods),
                Node::Request(request) => {
                    if let Some(method) = &request.method {
                        methods.insert(request.id.clone(), method.clone());
                    }
                }
            }
        }
    }
    let mut methods = HashMap::new();
    walk(tree, &mut methods);
    methods
}

impl AppView {
    /// The model of this window, following its events, its panel and its branch menu.
    pub(crate) fn new_git_model(
        config: GitConfig,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (
        Entity<GitModel>,
        Entity<GitPanel>,
        Rc<dyn GitHost>,
        Entity<BranchMenu>,
    ) {
        let git = cx.new(|cx| GitModel::new(config, window, cx));
        cx.observe(&git, |_, _, cx| cx.notify()).detach();
        cx.subscribe_in(&git, window, |view, _, event, window, cx| {
            view.git_event(*event, window, cx)
        })
        .detach();
        let host: Rc<dyn GitHost> = Rc::new(PostinoGitHost(cx.weak_entity()));
        let panel = cx.new(|cx| GitPanel::new(git.clone(), host.clone(), cx));
        let shortcuts = telaio_git_ui::BranchMenuShortcuts {
            pull: None,
            push: None,
            new_branch: None,
        };
        let branch_menu = {
            let (git, host) = (git.clone(), host.clone());
            cx.new(|cx| BranchMenu::new(git, host, shortcuts, window, cx))
        };
        (git, panel, host, branch_menu)
    }

    fn git_event(&mut self, event: GitEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            GitEvent::StatusChanged => {
                self.reload_git_diff(cx);
                self.update_git_history(cx);
            }
            // The panel, the branch menu and the comparer follow the model by themselves.
            GitEvent::MarksChanged
            | GitEvent::IgnoredDirsChanged
            | GitEvent::BranchesChanged
            | GitEvent::SelectionChanged => {}
            GitEvent::HeadMoved => {
                self.reload_workspace_from_disk("a checkout or a pull", cx);
                self.refresh_git_branch();
            }
            GitEvent::FilesWritten => self.reload_workspace_from_disk("a git write", cx),
        }
        let _ = window;
    }

    /// The open workspace's folder, for the model.
    fn git_folder(&self) -> Option<&Path> {
        if !self.feature_on(crate::state::features::Feature::Git) {
            return None;
        }
        self.state
            .workspace
            .as_ref()
            .map(|workspace| workspace.root())
    }

    /// Makes the Git page of the Settings modal, when it opens.
    pub(crate) fn create_git_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let git = self.git.clone();
        let page = cx.new(|cx| GitSettings::new(git, "Postino", window, cx));
        cx.subscribe_in(&page, window, |view, _, event, window, cx| match event {
            GitSettingsEvent::Changed(config) => {
                let settings = &mut view.state.settings;
                settings.git_executable = match &config.executable {
                    Executable::Auto => None,
                    Executable::Path(path) => Some(path.clone()),
                };
                settings.git_fetch_automatically = config.fetch_automatically;
                settings.git_confirm_push = config.confirm_push;
                settings.git_confirm_discard = config.confirm_discard;
                settings.git_commit_action = if config.enter_pushes {
                    GitCommitAction::CommitAndPush
                } else {
                    GitCommitAction::Commit
                };
                settings.git_pull = match config.pull_mode {
                    PullMode::FollowConfig => GitPull::FollowConfig,
                    PullMode::Merge => GitPull::Merge,
                    PullMode::Rebase => GitPull::Rebase,
                };
                settings.git_block_secrets = config.block_secrets;
                view.apply_git_settings(window, cx);
            }
            GitSettingsEvent::Detect => view.detect_git(cx),
        })
        .detach();
        self.git_settings = Some(page);
    }

    /// Saves the settings and gives the model the new ones.
    pub(crate) fn apply_git_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let config = git_config(&self.state.settings);
        self.git.update(cx, |git, _| git.set_config(config));
        self.apply_settings_live(window, cx);
    }

    /// Detects git again (at startup and when its setting changes), then discovers the open
    /// workspace's repository.
    pub(crate) fn detect_git(&mut self, cx: &mut Context<Self>) {
        if !self.feature_on(crate::state::features::Feature::Git) {
            return;
        }
        let config = git_config(&self.state.settings);
        let folder = self.git_folder().map(Path::to_path_buf);
        self.git.update(cx, |git, cx| {
            git.set_config(config);
            git.set_folder_quietly(folder);
            git.detect(cx);
        });
    }

    /// The open workspace changed: shows its repository.
    pub(crate) fn discover_git_repo(&mut self, cx: &mut Context<Self>) {
        if !self.feature_on(crate::state::features::Feature::Git) {
            return;
        }
        let config = git_config(&self.state.settings);
        let folder = self.git_folder().map(Path::to_path_buf);
        self.git.update(cx, |git, cx| {
            git.set_config(config);
            git.set_folder(folder, cx);
        });
    }

    /// Reads `git status` again, after Postino wrote files of the workspace.
    pub(crate) fn refresh_git_status(&mut self, cx: &mut Context<Self>) {
        if !self.feature_on(crate::state::features::Feature::Git) {
            return;
        }
        self.git.update(cx, |git, cx| git.refresh_status(cx));
    }

    /// The palette's Commit: commits when the message and the checked files allow it, otherwise
    /// shows the Source Control panel with the focus in the message.
    pub(crate) fn commit_from_palette(
        &mut self,
        push: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let git = self.git.read(cx);
        let commit = &git.state.commit;
        let message = git.commit_input.read(cx).value().to_string();
        let ready = telaio_git_ui::sync::can_commit(
            &message,
            commit.counts,
            commit.amend,
            git.state.sync.running.is_some(),
        ) && !git.secrets_block();
        let writable = telaio_git_ui::sync::can_write_message(commit.counts, commit.amend);
        if ready {
            self.git.update(cx, |git, cx| git.commit(push, window, cx));
            return;
        }
        let section = crate::state::navigation::NavSection::SourceControl;
        if !self.nav.is_active(section) {
            self.nav.click(section);
        }
        // With nothing checked the message box is disabled, so there is nothing to focus.
        if writable {
            let input = self.git.read(cx).commit_input.clone();
            input.update(cx, |input, cx| input.focus(window, cx));
        }
        cx.notify();
    }

    /// Opens Settings on its Git category.
    pub(crate) fn open_git_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_category = SettingsCategory::Git;
        self.open_settings(window, cx);
    }

    /// Opens a changed file of the panel or the comparer: a request in its tab, at the part of
    /// line `line` (0 based) when given; an environment in its tab; anything else with the
    /// system's application.
    fn open_changed_file(&mut self, path: &str, line: Option<usize>, cx: &mut Context<Self>) {
        let Some(root) = self.git_folder().map(Path::to_path_buf) else {
            return;
        };
        if let Some(id) = request_id(path) {
            let location = line.and_then(|line| {
                let text = std::fs::read_to_string(root.join(path)).ok()?;
                Some(request_location(text.lines(), line))
            });
            self.open_request(id.to_string(), cx);
            if let Some(location) = location
                && let Some(tab) = location.tab
            {
                self.active_request_tab = tab;
                self.request_editor.reveal_line = location.row.map(|row| (id.to_string(), row));
            }
        } else if let Some(name) = environment_name(path) {
            self.open_environment_tab(name.to_string(), cx);
        } else {
            cx.open_with_system(&root.join(path));
        }
        cx.notify();
    }

    /// "Move to variables" of the Git panel (#324): opens the first request of `paths`
    /// (repository relative) on its Auth tab, with "Move to a variable" for its secret, which
    /// offers to change the other requests with the same value too.
    fn fix_written_secrets(
        &mut self,
        paths: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prefix = self
            .git
            .read(cx)
            .state
            .status()
            .map(|(repo, _)| repo.prefix().to_string())
            .unwrap_or_default();
        let Some(id) = paths.iter().find_map(|path| {
            let id = if prefix.is_empty() {
                path.as_str()
            } else {
                path.strip_prefix(&format!("{prefix}/"))?
            };
            request_id(id).map(str::to_string)
        }) else {
            return;
        };
        let Some(secret) = self
            .state
            .workspace
            .as_ref()
            .and_then(|workspace| workspace.load_request(&id).ok())
            .and_then(|request| {
                postino_core::secrets::literal_secrets(&request)
                    .into_iter()
                    .next()
            })
        else {
            return;
        };
        self.open_request(id.clone(), cx);
        self.active_request_tab = crate::state::ui_tabs::RequestTab::Auth;
        self.open_move_secret_dialog(id, secret.field, secret.value, window, cx);
    }

    /// Writes the comparer's right side to its file on the background executor, then reads the
    /// workspace and the status again.
    pub(crate) fn save_diff_editor(&mut self, editor: Entity<EditorView>, cx: &mut Context<Self>) {
        let state = &editor.read(cx).state;
        let Some(path) = state.path.clone() else {
            return;
        };
        if state.read_only {
            return;
        }
        let (text, checkpoint) = editor.update(cx, |editor, _| {
            let state = &mut editor.state;
            (state.buffer.rope().to_string(), state.history.checkpoint())
        });
        cx.spawn(async move |this, cx| {
            let writing = path.clone();
            let result = cx
                .background_spawn(async move {
                    postino_workspace::atomic_write(&writing, &text)?;
                    Ok::<_, postino_workspace::WorkspaceError>(
                        std::fs::metadata(&writing)
                            .and_then(|meta| meta.modified())
                            .ok(),
                    )
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                match result {
                    Ok(modified) => {
                        log::info!("saved a file from the comparer");
                        editor.update(cx, |editor, cx| {
                            editor.state.history.set_saved(checkpoint);
                            editor.state.disk_modified = modified;
                            cx.notify();
                        });
                        view.reload_workspace_from_disk("saving from the comparer", cx);
                        view.git
                            .update(cx, |git, cx| git.refresh_status_after_write(cx));
                    }
                    Err(error) => {
                        log::warn!("cannot save a file from the comparer: {error}");
                        view.workspace_error = Some(error.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// Postino's answers to the Git views.
struct PostinoGitHost(WeakEntity<AppView>);

impl GitHost for PostinoGitHost {
    fn open_diff(
        &self,
        repo_path: String,
        path: String,
        letter: char,
        window: &mut Window,
        cx: &mut App,
    ) {
        let _ = self.0.update(cx, |view, cx| {
            view.open_git_diff(repo_path, path, letter, window, cx)
        });
    }

    fn open_history(&self, window: &mut Window, cx: &mut App) {
        let _ = self
            .0
            .update(cx, |view, cx| view.open_git_history(window, cx));
    }

    fn open_commit_diff(
        &self,
        oid: String,
        repo_path: String,
        letter: char,
        window: &mut Window,
        cx: &mut App,
    ) {
        let _ = self.0.update(cx, |view, cx| {
            view.open_commit_diff(oid, repo_path, letter, window, cx)
        });
    }

    fn open_neighbour_diff(
        &self,
        repo_path: &str,
        forward: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let _ = self.0.update(cx, |view, cx| {
            view.open_neighbour_diff(repo_path, forward, window, cx)
        });
    }

    fn open_file_at(&self, path: &str, line: Option<usize>, _window: &mut Window, cx: &mut App) {
        let _ = self
            .0
            .update(cx, |view, cx| view.open_changed_file(path, line, cx));
    }

    fn set_diff_side_by_side(&self, on: bool, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |view, cx| {
            view.state.settings.git_diff_mode = if on {
                GitDiffMode::Split
            } else {
                GitDiffMode::Unified
            };
            view.apply_git_settings(window, cx);
        });
    }

    fn set_diff_custom_view(&self, on: bool, window: &mut Window, cx: &mut App) {
        let _ = self.0.update(cx, |view, cx| {
            let settings = &mut view.state.settings;
            if on {
                settings.git_diff_mode = GitDiffMode::Request;
            } else if settings.git_diff_mode == GitDiffMode::Request {
                settings.git_diff_mode = GitDiffMode::Split;
            }
            view.apply_git_settings(window, cx);
        });
    }

    fn custom_diff_mode(&self, repo_path: &str) -> Option<CustomDiffMode> {
        has_request_mode(repo_path).then(|| CustomDiffMode {
            icon: IconName::FileText,
            label: t!("git.diff.request_mode").into_owned().into(),
        })
    }

    fn custom_diff_view(
        &self,
        repo: &Repo,
        repo_path: &str,
        commit: Option<&str>,
        cx: &mut App,
    ) -> Option<AnyView> {
        let view = self.0.upgrade()?;
        let current = view.read(cx).request_diff.clone();
        let request = match current {
            Some(request) if request.read(cx).shows(repo_path, commit) => {
                request.update(cx, |request, cx| request.reload(cx));
                request
            }
            _ => {
                let (repo, repo_path, commit) = (
                    repo.clone(),
                    repo_path.to_string(),
                    commit.map(str::to_string),
                );
                let request = cx.new(|cx| RequestDiffView::new(repo, repo_path, commit, cx));
                view.update(cx, |view, _| view.request_diff = Some(request.clone()));
                request
            }
        };
        Some(request.into())
    }

    fn save_editor(&self, editor: Entity<EditorView>, _window: &mut Window, cx: &mut App) {
        let _ = self
            .0
            .update(cx, |view, cx| view.save_diff_editor(editor, cx));
    }

    /// Kept for the next history tab and, off the main thread, for the next run.
    fn history_layout_changed(&self, layout: HistoryLayout, cx: &mut App) {
        let _ = self.0.update(cx, |view, _| view.history_layout = layout);
        cx.background_spawn(async move { crate::state::window::save_history(layout) })
            .detach();
    }

    fn open_settings(&self, window: &mut Window, cx: &mut App) {
        let _ = self
            .0
            .update(cx, |view, cx| view.open_git_settings(window, cx));
    }

    fn fix_written_secrets_label(&self) -> Option<SharedString> {
        Some(t!("request.move_secret.action_many").into_owned().into())
    }

    fn fix_written_secrets(&self, paths: Vec<String>, window: &mut Window, cx: &mut App) {
        let _ = self
            .0
            .update(cx, |view, cx| view.fix_written_secrets(&paths, window, cx));
    }

    fn active_diff_path(&self, cx: &App) -> Option<String> {
        self.0.upgrade()?.read(cx).active_diff_path(cx)
    }

    /// A request's method instead of an icon, as in the collections (design "Git 1.5.0", 1a).
    fn file_icon(&self, path: &str, cx: &App) -> AnyElement {
        let method = self
            .0
            .upgrade()
            .and_then(|view| view.read(cx).request_methods.get(path).cloned());
        match method {
            Some(method) => div()
                .h(px(ICON_SIZE))
                .flex()
                .items_center()
                .child(MethodBadge::inline(method))
                .into_any_element(),
            None => Icon::new(IconName::File)
                .size(px(ICON_SIZE))
                .text_color(cx.palette().fg_muted)
                .into_any_element(),
        }
    }
}
