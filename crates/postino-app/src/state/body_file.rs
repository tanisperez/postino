//! The file a body sends (#51, #329): how a chosen file is written in the request, what the
//! Binary body's card says about it, and copying one into the workspace. No `gpui`.

use std::io;
use std::path::{Component, Path, PathBuf};

/// What is known of the file of a Binary body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileStatus {
    /// There is no such file, or it is a folder.
    Missing,
    /// It exists.
    Found {
        /// Its size in bytes.
        size: u64,
        /// Whether it is outside the workspace, so it does not travel with it.
        outside: bool,
    },
}

/// The path of a body file: a relative one starts at the workspace folder `root`, as when it is
/// sent (`postino-runner`).
pub fn full_path(path: &str, root: Option<&Path>) -> PathBuf {
    match root {
        Some(root) => root.join(path),
        None => PathBuf::from(path),
    }
}

/// How `file` is written in a request: relative to the workspace folder and with `/` when it is
/// inside, so it works on any machine and system, absolute otherwise.
pub fn stored_path(file: &Path, root: Option<&Path>) -> String {
    let inside = root.and_then(|root| {
        file.strip_prefix(root)
            .map(Path::to_path_buf)
            .ok()
            // The same folder by another name, such as a symbolic link.
            .or_else(|| {
                let file = dunce::canonicalize(file).ok()?;
                let root = dunce::canonicalize(root).ok()?;
                file.strip_prefix(root).map(Path::to_path_buf).ok()
            })
    });
    match inside {
        Some(relative) => relative
            .components()
            .filter_map(|part| match part {
                Component::Normal(name) => Some(name.to_string_lossy()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("/"),
        None => file.display().to_string(),
    }
}

/// The value of a Multipart field that sends the file at `stored` ([`stored_path`]).
pub fn multipart_file_value(stored: &str) -> String {
    // `@@` would be the text `@...`.
    if stored.starts_with('@') {
        format!("@./{stored}")
    } else {
        format!("@{stored}")
    }
}

/// Looks at the file at `path`. Reads the disk: call it off the UI thread.
pub fn check(path: &Path, root: Option<&Path>) -> FileStatus {
    let Ok(metadata) = std::fs::metadata(path) else {
        return FileStatus::Missing;
    };
    if metadata.is_dir() {
        return FileStatus::Missing;
    }
    let outside =
        root.is_some_and(
            |root| match (dunce::canonicalize(path), dunce::canonicalize(root)) {
                (Ok(path), Ok(root)) => !path.starts_with(root),
                _ => !path.starts_with(root),
            },
        );
    FileStatus::Found {
        size: metadata.len(),
        outside,
    }
}

/// Copies `file` into the folder of the request `request_id` (a workspace relative id), or into
/// `root` when that folder does not exist, and returns the copy. Never replaces a file: a taken
/// name gets a number.
pub fn copy_into_workspace(file: &Path, root: &Path, request_id: &str) -> io::Result<PathBuf> {
    let folder = Path::new(request_id)
        .parent()
        .map(|parent| root.join(parent))
        .filter(|folder| folder.is_dir())
        .unwrap_or_else(|| root.to_path_buf());
    let part = |part: Option<&std::ffi::OsStr>| {
        part.map(|part| part.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    let stem = part(file.file_stem());
    let extension = match part(file.extension()) {
        extension if extension.is_empty() => extension,
        extension => format!(".{extension}"),
    };
    let mut source = std::fs::File::open(file)?;
    let mut number = 1;
    loop {
        let name = if number == 1 {
            format!("{stem}{extension}")
        } else {
            format!("{stem}-{number}{extension}")
        };
        let target = folder.join(name);
        // `create_new` fails on an existing file, so nothing is ever overwritten.
        match std::fs::File::create_new(&target) {
            Ok(mut copy) => {
                if let Err(error) = io::copy(&mut source, &mut copy) {
                    drop(copy);
                    let _ = std::fs::remove_file(&target);
                    return Err(error);
                }
                return Ok(target);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => number += 1,
            Err(error) => return Err(error),
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    #[test]
    fn a_file_inside_the_workspace_is_stored_relative() {
        let dir = tempfile::tempdir().expect("dir");
        let root = dir.path();
        let file = root.join("img").join("a b.png");
        assert_eq!(stored_path(&file, Some(root)), "img/a b.png");
        let outside = Path::new("/no/such/a.png");
        assert_eq!(
            stored_path(outside, Some(root)),
            outside.display().to_string()
        );
        assert_eq!(stored_path(outside, None), outside.display().to_string());
        assert_eq!(full_path("img/a.png", Some(root)), root.join("img/a.png"));
    }

    #[test]
    fn a_multipart_value_never_becomes_an_escaped_at() {
        assert_eq!(multipart_file_value("a.png"), "@a.png");
        assert_eq!(multipart_file_value("@types/a.png"), "@./@types/a.png");
    }

    #[test]
    fn check_tells_missing_inside_and_outside() {
        let dir = tempfile::tempdir().expect("dir");
        let root = dir.path().join("workspace");
        std::fs::create_dir(&root).expect("root");
        std::fs::write(root.join("in.bin"), "123").expect("in");
        std::fs::write(dir.path().join("out.bin"), "1").expect("out");
        let status = |path: &str| check(&full_path(path, Some(&root)), Some(&root));
        assert_eq!(
            status("in.bin"),
            FileStatus::Found {
                size: 3,
                outside: false
            }
        );
        assert_eq!(
            status("../out.bin"),
            FileStatus::Found {
                size: 1,
                outside: true
            }
        );
        assert_eq!(status("nope.bin"), FileStatus::Missing);
        assert_eq!(status(""), FileStatus::Missing);
    }

    #[test]
    fn a_copy_goes_next_to_the_request_and_replaces_nothing() {
        let dir = tempfile::tempdir().expect("dir");
        let root = dir.path().join("workspace");
        std::fs::create_dir_all(root.join("users")).expect("root");
        let file = dir.path().join("a.png");
        std::fs::write(&file, "new").expect("file");
        std::fs::write(root.join("users/a.png"), "old").expect("taken");

        let copy = copy_into_workspace(&file, &root, "users/avatar.postino").expect("copy");
        assert_eq!(copy, root.join("users").join("a-2.png"));
        assert_eq!(std::fs::read_to_string(&copy).expect("read"), "new");
        assert_eq!(
            std::fs::read_to_string(root.join("users/a.png")).expect("read"),
            "old"
        );
        let copy = copy_into_workspace(&file, &root, "gone/x.postino").expect("copy");
        assert_eq!(copy, root.join("a.png"));
    }
}
