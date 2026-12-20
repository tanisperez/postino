//! Plain logic behind "Move to a variable" (#324): a secret written in a request goes to a
//! variable of an environment's `.local.env`, which Git ignores, and `{{name}}` takes its place.
//! `views/move_secret.rs` carries it out.

use postino_core::Request;
use postino_core::secrets::{SecretField, literal_secrets, replace_secret};
use postino_workspace::{Node, Workspace};

/// Every field a secret can be written in.
const FIELDS: [SecretField; 4] = [
    SecretField::BearerToken,
    SecretField::BasicPassword,
    SecretField::ApiKeyValue,
    SecretField::AuthorizationHeader,
];

/// Puts `{{variable}}` wherever `request` has `value` written as a secret, in any field.
/// Returns whether anything changed.
pub fn replace_everywhere(request: &mut Request, value: &str, variable: &str) -> bool {
    let mut changed = false;
    for field in FIELDS {
        changed |= replace_secret(request, field, value, variable);
    }
    changed
}

/// Whether `request` has `value` written as a secret.
pub fn has_secret(request: &Request, value: &str) -> bool {
    literal_secrets(request)
        .iter()
        .any(|secret| secret.value == value)
}

/// The ids of the workspace's requests, other than `except`, with `value` written as a secret,
/// in sidebar order. A request that cannot be read is skipped.
pub fn requests_with_secret(workspace: &Workspace, value: &str, except: &str) -> Vec<String> {
    fn walk(nodes: &[Node], out: &mut Vec<String>) {
        for node in nodes {
            match node {
                Node::Folder(folder) => walk(&folder.children, out),
                Node::Request(request) => out.push(request.id.clone()),
            }
        }
    }
    let mut ids = Vec::new();
    walk(workspace.tree(), &mut ids);
    ids.into_iter()
        .filter(|id| id != except)
        .filter(|id| {
            workspace
                .load_request(id)
                .is_ok_and(|request| has_secret(&request, value))
        })
        .collect()
}

/// Whether `name` can be a variable name: not empty, letters, digits, `_`, `-` and `.` only, so
/// it reads back from a `.env` file and from a `{{ }}` marker.
pub fn is_valid_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

/// The key the `.postino` file writes `field` under, for the preview: `token = `, `password = `,
/// `value = ` or `Authorization: `.
pub fn file_key(field: SecretField) -> &'static str {
    match field {
        SecretField::BearerToken => "token = ",
        SecretField::BasicPassword => "password = ",
        SecretField::ApiKeyValue => "value = ",
        SecretField::AuthorizationHeader => "Authorization: ",
    }
}

/// The first 20 characters of `value`, with `…` when it is longer, so the preview does not show
/// a whole secret.
pub fn shortened(value: &str) -> String {
    const SHOWN: usize = 20;
    if value.chars().count() > SHOWN {
        format!("{}\u{2026}", value.chars().take(SHOWN).collect::<String>())
    } else {
        value.to_string()
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use postino_core::{Auth, KeyValue};
    use pretty_assertions::assert_eq;

    #[test]
    fn every_field_with_the_value_is_replaced() {
        let mut request = Request {
            auth: Auth::Bearer {
                token: "abc".to_string(),
            },
            headers: vec![KeyValue::new("Authorization", "Bearer abc")],
            ..Request::default()
        };
        assert!(has_secret(&request, "abc"));
        assert!(replace_everywhere(&mut request, "abc", "token"));
        assert!(!has_secret(&request, "abc"));
        assert_eq!(request.headers[0].value, "Bearer {{token}}");
        assert!(!replace_everywhere(&mut request, "abc", "token"));
    }

    #[test]
    fn the_other_requests_with_the_same_secret_are_found() {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path();
        std::fs::create_dir_all(root.join("saga")).expect("folder");
        let bearer =
            |token: &str| format!("GET https://api/x\n\n::: auth bearer\ntoken = {token}\n");
        std::fs::write(root.join("saga/a.postino"), bearer("abc")).expect("a");
        std::fs::write(root.join("saga/b.postino"), bearer("abc")).expect("b");
        std::fs::write(root.join("saga/c.postino"), bearer("other")).expect("c");
        std::fs::write(
            root.join("d.postino"),
            "GET https://api/x\nAuthorization: Bearer abc\n",
        )
        .expect("d");
        let workspace = Workspace::open(root).expect("workspace");
        assert_eq!(
            requests_with_secret(&workspace, "abc", "saga/a.postino"),
            ["saga/b.postino", "d.postino"]
        );
    }

    #[test]
    fn names_and_previews() {
        assert!(is_valid_name("token"));
        assert!(is_valid_name("api_key-2.dev"));
        assert!(!is_valid_name(""));
        assert!(!is_valid_name("my token"));
        assert!(!is_valid_name("{{x}}"));
        assert_eq!(shortened("short"), "short");
        assert_eq!(
            shortened("eyJhbGciOiJSUzI1NiIsInR5cCI6"),
            "eyJhbGciOiJSUzI1NiIs\u{2026}"
        );
        assert_eq!(file_key(SecretField::BearerToken), "token = ");
    }
}
