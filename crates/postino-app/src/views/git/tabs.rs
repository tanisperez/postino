//! `AppView`'s side of the Git views: the diff tab (telaio-git-ui's `DiffView`) and the history
//! tab (`HistoryView`). There is one of each; the tabs bar holds their plain state
//! (`state::git_diff`, `state::git_log`) and `AppView` the views.

use std::collections::HashSet;

use gpui_kit::prelude::*;
use gpui_kit::*;
use telaio_git_ui::layout::neighbour;
use telaio_git_ui::state::{ChangeRowKind, change_rows};

use crate::state::git_diff::{self, DiffTab};
use crate::state::git_log;

use super::super::root::AppView;
use super::{DiffView, HistoryView};

impl AppView {
    /// The diff view while its tab is open.
    fn open_diff_view(&self) -> Option<&Entity<DiffView>> {
        self.state.tabs.index_of(git_diff::TAB_ID)?;
        self.git_diff.as_ref()
    }

    /// Saves the comparer's right side when it has unsaved changes, before the diff tab shows
    /// another file or closes: the diff tab has no unsaved state of its own.
    pub(crate) fn flush_diff_editor(&mut self, cx: &mut Context<Self>) {
        let editor = self
            .open_diff_view()
            .and_then(|diff| diff.read(cx).comparer.clone())
            .map(|comparer| comparer.read(cx).right().clone());
        if let Some(editor) = editor
            && editor.read(cx).state.has_unsaved()
        {
            self.save_diff_editor(editor, cx);
        }
    }

    /// Shows `diff`'s file in the diff tab, opening it or reusing it.
    fn show_diff_tab(&mut self, path: String, diff: Entity<DiffView>, cx: &mut Context<Self>) {
        let title = diff.read(cx).title();
        self.git_diff = Some(diff);
        self.state.tabs.open_diff(DiffTab::new(path, title));
        cx.notify();
    }

    /// Shows the diff of a changed file in the diff tab, opening it or reusing it.
    pub(crate) fn open_git_diff(
        &mut self,
        repo_path: String,
        path: String,
        letter: char,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = self.git.read(cx).state.repo().cloned() else {
            return;
        };
        self.flush_diff_editor(cx);
        if let Some(diff) = self.open_diff_view().cloned() {
            diff.update(cx, |diff, cx| {
                diff.show(repo, repo_path, path.clone(), letter, cx)
            });
            self.show_diff_tab(path, diff, cx);
            return;
        }
        let (host, git) = (self.git_host.clone(), self.git.downgrade());
        let diff = cx.new(|cx| DiffView::new(repo, repo_path, path.clone(), letter, host, git, cx));
        self.show_diff_tab(path, diff, cx);
    }

    /// Shows the change of `repo_path` in commit `oid` in the diff tab, read only (`F4` from the
    /// history), opening the tab or reusing it.
    pub(crate) fn open_commit_diff(
        &mut self,
        oid: String,
        repo_path: String,
        letter: char,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = self.git.read(cx).state.repo().cloned() else {
            return;
        };
        self.flush_diff_editor(cx);
        let path = repo_path.clone();
        if let Some(diff) = self.open_diff_view().cloned() {
            diff.update(cx, |diff, cx| {
                diff.show_commit(repo, oid, repo_path, letter, cx)
            });
            self.show_diff_tab(path, diff, cx);
            return;
        }
        let (host, git) = (self.git_host.clone(), self.git.downgrade());
        let diff = cx.new(|cx| DiffView::for_commit(repo, oid, repo_path, letter, host, git, cx));
        self.show_diff_tab(path, diff, cx);
    }

    /// Shows the history tab, opening it when needed.
    pub(crate) fn open_git_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((repo, head)) = self
            .git
            .read(cx)
            .state
            .status()
            .map(|(repo, status)| (repo.clone(), status.head_oid.clone()))
        else {
            return;
        };
        let (was_open, _) = self.state.tabs.open_log();
        if !was_open || self.git_history.is_none() {
            let layout = self.history_layout;
            let (host, git) = (self.git_host.clone(), self.git.downgrade());
            self.git_history =
                Some(cx.new(|cx| HistoryView::new(repo, head, host, git, layout, window, cx)));
        }
        cx.notify();
    }

    /// Tells the history tab where `HEAD` is now: it reads the log again when it moved.
    pub(crate) fn update_git_history(&mut self, cx: &mut Context<Self>) {
        let head = self
            .git
            .read(cx)
            .state
            .status()
            .and_then(|(_, status)| status.head_oid.clone());
        if self.state.tabs.index_of(git_log::TAB_ID).is_some()
            && let Some(history) = &self.git_history
        {
            history.update(cx, |history, cx| history.head_changed(head, cx));
        }
    }

    /// Reads the diff tab's file again, after a status change.
    pub(crate) fn reload_git_diff(&mut self, cx: &mut Context<Self>) {
        if let Some(diff) = self.open_diff_view().cloned()
            && !diff.read(cx).is_commit()
        {
            diff.update(cx, |diff, cx| diff.reload(cx));
        }
    }

    /// `F7` past the last block, or `Shift+F7` before the first: the diff of the next or previous
    /// changed file in the Git panel's order, folded folders included, landing on its first block
    /// (or its last, going back). Nothing past the first or last file.
    pub(crate) fn open_neighbour_diff(
        &mut self,
        repo_path: &str,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let git = &self.git.read(cx).state;
        let Some((repo, status)) = git.status() else {
            return;
        };
        let files: Vec<(String, String, char)> = change_rows(
            status,
            repo.prefix(),
            &HashSet::new(),
            git.flat,
            &git.selection,
        )
        .into_iter()
        .filter_map(|row| match row.kind {
            ChangeRowKind::File { letter, .. } => {
                let repo_path = row.repo_paths.first()?.clone();
                Some((repo_path, row.path, letter))
            }
            _ => None,
        })
        .collect();
        let Some(current) = files.iter().position(|(path, _, _)| path == repo_path) else {
            return;
        };
        let Some((repo_path, path, letter)) = neighbour(&files, current, forward).cloned() else {
            return;
        };
        if !forward && let Some(diff) = self.open_diff_view() {
            diff.update(cx, |diff, _| diff.land_on_last());
        }
        // The panel follows: its row is brought into sight while the focus stays in the diff.
        if let Some(index) = self
            .git
            .read(cx)
            .state
            .rows
            .iter()
            .position(|row| row.repo_paths.first() == Some(&repo_path))
        {
            self.git_panel.read(cx).scroll_to(index);
        }
        self.open_git_diff(repo_path, path, letter, window, cx);
    }

    /// The file of the active tab when it is a diff of the work tree, by its path in the
    /// repository.
    pub(crate) fn active_diff_path(&self, cx: &App) -> Option<String> {
        self.state.tabs.active()?.diff()?;
        self.git_diff
            .as_ref()?
            .read(cx)
            .working_repo_path()
            .map(str::to_string)
    }

    /// The diff tab's content.
    pub(crate) fn render_diff_tab(&self) -> AnyElement {
        match &self.git_diff {
            Some(diff) => div().size_full().child(diff.clone()).into_any_element(),
            None => div().size_full().into_any_element(),
        }
    }

    /// The history tab's content.
    pub(crate) fn render_log_tab(&self) -> AnyElement {
        match &self.git_history {
            Some(history) => div().size_full().child(history.clone()).into_any_element(),
            None => div().size_full().into_any_element(),
        }
    }
}
