//! The Request mode of the comparer (design 2c, kept in "Git 1.5.0", decision 2A): the change of a
//! `.postino` file grouped by part of the request (headers, body, scripts), with the unchanged
//! parts in one line. telaio-git-ui's `DiffView` shows it as a third mode through
//! [`telaio_git_ui::GitHost::custom_diff_view`]; the request diff itself is `postino-format`'s.

use gpui_kit::component::*;
use gpui_kit::prelude::*;
use gpui_kit::*;
use postino_format::{DiffRowKind, RequestDiff, RequestPart, RowNote, diff_requests};
use rust_i18n::t;
use telaio_git::{FileVersion, Repo};

use crate::state::locale::plural;
use crate::theme::{Palette, PaletteExt};

/// Whether a file of the repository has the Request mode: a request.
pub(crate) fn has_request_mode(repo_path: &str) -> bool {
    repo_path.ends_with(".postino")
}

/// The Request view of one file, read on the background executor.
pub(crate) struct RequestDiffView {
    repo: Repo,
    repo_path: String,
    /// The commit whose change it shows, `None` for `HEAD` against the file on disk.
    commit: Option<String>,
    /// The last read, `None` while the first one runs.
    diff: Option<Result<RequestDiff, String>>,
    task: Option<Task<()>>,
}

impl RequestDiffView {
    pub(crate) fn new(
        repo: Repo,
        repo_path: String,
        commit: Option<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self {
            repo,
            repo_path,
            commit,
            diff: None,
            task: None,
        };
        view.reload(cx);
        view
    }

    /// Whether it shows the change of `repo_path` in `commit`.
    pub(crate) fn shows(&self, repo_path: &str, commit: Option<&str>) -> bool {
        self.repo_path == repo_path && self.commit.as_deref() == commit
    }

    /// Reads both sides again and compares them; the last result stays until the new one comes.
    pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
        let (repo, repo_path, commit) = (
            self.repo.clone(),
            self.repo_path.clone(),
            self.commit.clone(),
        );
        self.task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { request_diff(&repo, &repo_path, commit.as_deref()) })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.diff = Some(result);
                cx.notify();
            });
        }));
    }
}

/// The request diff of `repo_path` between `HEAD` and the file on disk, or between a commit's
/// parent and the commit, or why it cannot be made (a side that does not parse).
fn request_diff(repo: &Repo, repo_path: &str, commit: Option<&str>) -> Result<RequestDiff, String> {
    let (old, new) = match commit {
        Some(oid) => {
            // A root commit has no parent: the file is new.
            let old = repo
                .file_at(repo_path, &FileVersion::Commit(format!("{oid}^")))
                .unwrap_or(None);
            let new = repo
                .file_at(repo_path, &FileVersion::Commit(oid.to_string()))
                .map_err(|error| error.to_string())?;
            (old, new)
        }
        None => {
            let old = repo
                .file_at(repo_path, &FileVersion::Head)
                .map_err(|error| error.to_string())?;
            (
                old,
                std::fs::read_to_string(repo.root().join(repo_path)).ok(),
            )
        }
    };
    diff_requests(old.as_deref(), new.as_deref()).map_err(|error| error.to_string())
}

impl Render for RequestDiffView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = cx.palette();
        match &self.diff {
            None => div().size_full().into_any_element(),
            Some(Err(error)) => div()
                .size_full()
                .p(px(16.0))
                .text_size(px(12.5))
                .text_color(palette.fg_muted)
                .child(t!("git.request.unreadable", error = error.as_str()).into_owned())
                .into_any_element(),
            Some(Ok(diff)) => render_request_diff(diff, &palette, cx),
        }
    }
}

/// The label of a part of a request.
fn part_label(part: RequestPart) -> String {
    match part {
        RequestPart::Request => t!("git.request.request"),
        RequestPart::Headers => t!("git.request.headers"),
        RequestPart::Query => t!("git.request.query"),
        RequestPart::Auth => t!("git.request.auth"),
        RequestPart::Body => t!("git.request.body"),
        RequestPart::PreScript => t!("git.request.pre_script"),
        RequestPart::PostScript => t!("git.request.post_script"),
        RequestPart::Docs => t!("git.request.docs"),
    }
    .into_owned()
}

/// The short note at the end of a row.
fn note_label(note: RowNote) -> String {
    match note {
        RowNote::NewHeader => t!("git.request.new_header"),
        RowNote::RemovedHeader => t!("git.request.removed_header"),
        RowNote::ChangedHeader => t!("git.request.changed_header"),
        RowNote::NewField => t!("git.request.new_field"),
        RowNote::RemovedField => t!("git.request.removed_field"),
        RowNote::ChangedField => t!("git.request.changed_field"),
    }
    .into_owned()
}

/// One block per changed part, its rows, and the unchanged parts in one line.
fn render_request_diff(diff: &RequestDiff, palette: &Palette, cx: &App) -> AnyElement {
    let mono = cx.theme().mono_font_family.clone();
    let mut column = v_flex().gap(px(14.0)).p(px(16.0));
    for part in &diff.changed {
        let mut counts = Vec::new();
        for (count, key) in [
            (part.summary.changed, "git.request.changed"),
            (part.summary.added, "git.request.added"),
            (part.summary.removed, "git.request.removed"),
        ] {
            if count > 0 {
                counts.push(plural(key, count));
            }
        }
        let rows = part.rows.iter().map(|row| {
            let (sign, color, background) = match row.kind {
                DiffRowKind::Added => ("+", palette.success, palette.success.opacity(0.09)),
                DiffRowKind::Removed => ("\u{2212}", palette.danger, palette.danger.opacity(0.09)),
                DiffRowKind::Unchanged => (" ", palette.fg_subtle, palette.bg.opacity(0.0)),
            };
            h_flex()
                .min_h(px(22.0))
                .px(px(10.0))
                .gap(px(10.0))
                .items_center()
                .bg(background)
                .font_family(mono.clone())
                .text_size(px(12.0))
                .child(div().w(px(10.0)).flex_none().text_color(color).child(sign))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(palette.fg)
                        .child(row.text.clone()),
                )
                .children(row.note.map(|note| {
                    div()
                        .flex_none()
                        .text_size(px(11.0))
                        .text_color(palette.fg_subtle)
                        .child(note_label(note))
                }))
        });
        column = column.child(
            v_flex()
                .rounded(px(8.0))
                .border_1()
                .border_color(palette.border)
                .overflow_hidden()
                .child(
                    h_flex()
                        .px(px(12.0))
                        .py(px(8.0))
                        .gap(px(8.0))
                        .bg(palette.surface)
                        .border_b_1()
                        .border_color(palette.border)
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .child(part_label(part.part)),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(palette.fg_subtle)
                                .child(counts.join(", ")),
                        ),
                )
                .child(v_flex().py(px(4.0)).children(rows)),
        );
    }
    if !diff.unchanged.is_empty() {
        let names: Vec<String> = diff
            .unchanged
            .iter()
            .map(|part| part_label(*part))
            .collect();
        column = column.child(
            div()
                .text_size(px(12.0))
                .text_color(palette.fg_subtle)
                .child(t!("git.request.unchanged", parts = names.join(", "))),
        );
    }
    div()
        .id("git-request-diff")
        .size_full()
        .overflow_y_scroll()
        .child(column)
        .into_any_element()
}
