//! The Git integration (milestone 0.5.0, the same as ted's since #315). The model and the views
//! are telaio-git-ui's (`GitModel`, `GitPanel`, `DiffView`, `HistoryView`, `BranchMenu`,
//! `GitSettings`): `AppView` holds one model, gives it the workspace and the settings and follows
//! its events (`host.rs`), and keeps the diff and history tabs (`tabs.rs`). Postino adds its
//! secret files, its `.gitignore`, the method of each request in the panel and the Request mode of
//! the comparer (`request_diff.rs`).

mod host;
mod request_diff;
mod tabs;

pub(crate) use host::{GITIGNORE, git_config, request_methods};
pub(crate) use request_diff::RequestDiffView;
pub(crate) use telaio_git_ui::{
    BranchMenu, DiffView, GitConfig, GitEvent, GitHost, GitModel, GitPanel, HistoryView,
};
