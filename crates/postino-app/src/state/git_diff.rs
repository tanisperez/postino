//! The diff tab of the Git integration: which file it shows, and where "Open file" (F4) goes
//! for Postino's own files. The comparer itself is telaio-git-ui's `DiffView`, which
//! `views/git/tabs.rs` keeps next to this plain data.

use crate::state::ui_tabs::RequestTab;

/// The id of the diff tab. There is one: clicking another changed file reuses it, like a
/// preview.
pub const TAB_ID: &str = "git:diff";

/// What a diff tab shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffTab {
    /// The file, relative to the workspace: its tab's full name and, for a request, its id.
    pub path: String,
    /// The tab's title, from the comparer ("login.postino (changes)").
    pub title: String,
}

impl DiffTab {
    pub fn new(path: String, title: String) -> Self {
        DiffTab { path, title }
    }

    /// The tab's label.
    pub fn label(&self) -> &str {
        &self.title
    }
}

/// The request id of `path` (relative to the workspace) when it is a `.postino` request, for
/// "Open file".
pub fn request_id(path: &str) -> Option<&str> {
    path.ends_with(".postino").then_some(path)
}

/// The environment `path` holds when it is `environments/<name>.env` (or its
/// `<name>.local.env`), for "Open file".
pub fn environment_name(path: &str) -> Option<&str> {
    let file = path.strip_prefix("environments/")?;
    if file.contains('/') {
        return None;
    }
    let stem = file.strip_suffix(".env")?;
    let name = stem.strip_suffix(".local").unwrap_or(stem);
    (!name.is_empty()).then_some(name)
}

/// Where a line of a `.postino` file is edited in the request editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestLocation {
    /// The tab of the request editor, `None` for the request line (the URL bar).
    pub tab: Option<RequestTab>,
    /// The 0 based line inside the tab's code editor (Body as text, Pre, Post, Docs).
    pub row: Option<u32>,
}

/// Where line `line` (0 based) of the `.postino` file made of `lines` is in the request editor:
/// the header block is the Headers tab, a section is its tab, and a line of a section that is
/// edited as text is also its row in that editor (format.md, sections 3 to 5).
pub fn request_location<'a>(
    lines: impl IntoIterator<Item = &'a str>,
    line: usize,
) -> RequestLocation {
    // Before the request line, then the header block, then sections.
    let mut seen_request_line = false;
    let mut in_headers = false;
    let mut location = RequestLocation {
        tab: None,
        row: None,
    };
    // The open section: its tab, whether it is text, and the index of its marker.
    let mut section: Option<(Option<RequestTab>, bool, usize)> = None;
    for (index, text) in lines.into_iter().enumerate().take(line + 1) {
        if let Some(marker) = text.strip_prefix("::: ") {
            let mut words = marker.split_whitespace();
            let (tab, is_text) = match (words.next(), words.next()) {
                (Some("query"), _) => (Some(RequestTab::Params), false),
                (Some("auth"), _) => (Some(RequestTab::Auth), false),
                (Some("body"), kind) => (
                    Some(RequestTab::Body),
                    !matches!(kind, Some("form" | "multipart" | "binary")),
                ),
                (Some("pre"), _) => (Some(RequestTab::Pre), true),
                (Some("post"), _) => (Some(RequestTab::Post), true),
                (Some("docs"), _) => (Some(RequestTab::Docs), true),
                _ => (None, false),
            };
            section = Some((tab, is_text, index));
            in_headers = false;
        }
        location = match section {
            Some((tab, is_text, marker)) => RequestLocation {
                tab,
                row: is_text.then(|| index.saturating_sub(marker + 1) as u32),
            },
            None if !seen_request_line => {
                seen_request_line = !text.trim().is_empty();
                in_headers = seen_request_line;
                RequestLocation {
                    tab: None,
                    row: None,
                }
            }
            None => {
                in_headers = in_headers && !text.trim().is_empty();
                RequestLocation {
                    tab: in_headers.then_some(RequestTab::Headers),
                    row: None,
                }
            }
        };
    }
    location
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    #[test]
    fn requests_are_postino_files() {
        assert_eq!(request_id("auth/login.postino"), Some("auth/login.postino"));
        assert_eq!(request_id(".gitignore"), None);
    }

    #[test]
    fn environment_files_name_their_environment() {
        assert_eq!(environment_name("environments/dev.env"), Some("dev"));
        assert_eq!(environment_name("environments/dev.local.env"), Some("dev"));
        assert_eq!(environment_name("environments/x/dev.env"), None);
        assert_eq!(environment_name("dev.env"), None);
        assert_eq!(environment_name("environments/.order"), None);
    }

    #[test]
    fn locates_lines_of_a_request() {
        let file = "POST {{base}}/login\nAccept: */*\n# X-Debug: 1\n\n::: query\nverbose = true\n\n\
                    ::: body json\n{\n  \"user\": \"a\"\n}\n\n::: body form\na = 1\n\n::: post\n\
                    test(\"ok\")\n::: unknown\nx";
        let at = |line: usize| request_location(file.lines(), line);
        let location = |tab, row| RequestLocation { tab, row };
        assert_eq!(at(0), location(None, None));
        assert_eq!(at(1), location(Some(RequestTab::Headers), None));
        assert_eq!(at(2), location(Some(RequestTab::Headers), None));
        assert_eq!(at(3), location(None, None));
        assert_eq!(at(5), location(Some(RequestTab::Params), None));
        assert_eq!(at(7), location(Some(RequestTab::Body), Some(0)));
        assert_eq!(at(9), location(Some(RequestTab::Body), Some(1)));
        assert_eq!(at(13), location(Some(RequestTab::Body), None));
        assert_eq!(at(16), location(Some(RequestTab::Post), Some(0)));
        assert_eq!(at(18), location(None, None));
        // Past the end: the last line's place.
        assert_eq!(at(99), location(None, None));
    }

    #[test]
    fn a_header_block_ends_at_a_marker_without_a_blank_line() {
        let file = "GET x\nA: 1\n::: pre\nlog()";
        assert_eq!(
            request_location(file.lines(), 3),
            RequestLocation {
                tab: Some(RequestTab::Pre),
                row: Some(0),
            }
        );
    }
}
