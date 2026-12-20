//! Secrets written as is in a request (#324): a bearer token, a Basic password, an API key or an
//! `Authorization` header whose value has no `{{ }}` marker. If the folder goes to a
//! repository, the secret goes with it; a variable in a `.local.env`, which Git ignores, does
//! not.

use crate::{Auth, Request};

/// The field of a request a [`LiteralSecret`] is written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SecretField {
    /// The token of `::: auth bearer`.
    BearerToken,
    /// The password of `::: auth basic`.
    BasicPassword,
    /// The value of `::: auth apikey`.
    ApiKeyValue,
    /// The credentials of an `Authorization` header, after its scheme (`Bearer`, `Basic`, ...)
    /// when it has one.
    AuthorizationHeader,
}

impl SecretField {
    /// What it is, in English, for the console: `bearer token`, `Basic password`, `API key` or
    /// `Authorization header`.
    #[must_use]
    pub fn describe(self) -> &'static str {
        match self {
            SecretField::BearerToken => "bearer token",
            SecretField::BasicPassword => "Basic password",
            SecretField::ApiKeyValue => "API key",
            SecretField::AuthorizationHeader => "Authorization header",
        }
    }

    /// The name offered for the variable that takes its place.
    #[must_use]
    pub fn default_variable(self) -> &'static str {
        match self {
            SecretField::BearerToken | SecretField::AuthorizationHeader => "token",
            SecretField::BasicPassword => "password",
            SecretField::ApiKeyValue => "apiKey",
        }
    }
}

/// A secret written in a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiteralSecret {
    /// Where it is.
    pub field: SecretField,
    /// The secret itself, as written.
    pub value: String,
}

/// Whether `value` is written as is: not empty and without any `{{` marker.
#[must_use]
pub fn is_literal(value: &str) -> bool {
    !value.trim().is_empty() && !value.contains("{{")
}

/// The secrets written as is in `request`, in the order of [`SecretField`]: its auth first,
/// then each `Authorization` header, enabled or not, since a disabled one is in the file too.
#[must_use]
pub fn literal_secrets(request: &Request) -> Vec<LiteralSecret> {
    let mut found = Vec::new();
    let auth = match &request.auth {
        Auth::Bearer { token } => Some((SecretField::BearerToken, token)),
        Auth::Basic { password, .. } => Some((SecretField::BasicPassword, password)),
        Auth::ApiKey { value, .. } => Some((SecretField::ApiKeyValue, value)),
        Auth::None | Auth::OAuth2 { .. } => None,
    };
    if let Some((field, value)) = auth
        && is_literal(value)
    {
        found.push(LiteralSecret {
            field,
            value: value.clone(),
        });
    }
    for header in &request.headers {
        if header.key.eq_ignore_ascii_case("authorization") {
            let credentials = split_scheme(&header.value).1;
            if is_literal(credentials) {
                found.push(LiteralSecret {
                    field: SecretField::AuthorizationHeader,
                    value: credentials.to_string(),
                });
            }
        }
    }
    found
}

/// Puts `{{variable}}` in place of every secret of `field` in `request` whose value is `value`.
/// An `Authorization` header keeps its scheme: `Bearer abc` becomes `Bearer {{token}}`. Returns
/// whether anything changed.
pub fn replace_secret(
    request: &mut Request,
    field: SecretField,
    value: &str,
    variable: &str,
) -> bool {
    let marker = format!("{{{{{variable}}}}}");
    let mut changed = false;
    let mut swap = |slot: &mut String| {
        if slot == value {
            *slot = marker.clone();
            changed = true;
        }
    };
    match (field, &mut request.auth) {
        (SecretField::BearerToken, Auth::Bearer { token }) => swap(token),
        (SecretField::BasicPassword, Auth::Basic { password, .. }) => swap(password),
        (SecretField::ApiKeyValue, Auth::ApiKey { value, .. }) => swap(value),
        (SecretField::AuthorizationHeader, _) => {
            for header in &mut request.headers {
                if !header.key.eq_ignore_ascii_case("authorization") {
                    continue;
                }
                let (scheme, credentials) = split_scheme(&header.value);
                if credentials == value {
                    header.value = match scheme {
                        Some(scheme) => format!("{scheme} {marker}"),
                        None => marker.clone(),
                    };
                    changed = true;
                }
            }
        }
        _ => {}
    }
    changed
}

/// Splits an `Authorization` value into its scheme, a single word of letters such as `Bearer`,
/// and its credentials. A value without a scheme is all credentials.
fn split_scheme(value: &str) -> (Option<&str>, &str) {
    let value = value.trim();
    match value.split_once(' ') {
        Some((scheme, credentials))
            if !scheme.is_empty() && scheme.chars().all(|c| c.is_ascii_alphabetic()) =>
        {
            (Some(scheme), credentials.trim())
        }
        _ => (None, value),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ApiKeyLocation, KeyValue};
    use pretty_assertions::assert_eq;

    fn bearer(token: &str) -> Request {
        Request {
            auth: Auth::Bearer {
                token: token.to_string(),
            },
            ..Request::default()
        }
    }

    #[test]
    fn a_written_token_is_found_and_a_variable_is_not() {
        assert_eq!(
            literal_secrets(&bearer("eyJhbGci")),
            vec![LiteralSecret {
                field: SecretField::BearerToken,
                value: "eyJhbGci".to_string(),
            }]
        );
        assert!(literal_secrets(&bearer("{{token}}")).is_empty());
        assert!(literal_secrets(&bearer("  ")).is_empty());
        // Partly a variable is not written as is.
        assert!(literal_secrets(&bearer("abc{{suffix}}")).is_empty());
    }

    #[test]
    fn basic_api_key_and_authorization_headers_are_watched() {
        let request = Request {
            auth: Auth::Basic {
                username: "admin".to_string(),
                password: "hunter2".to_string(),
            },
            headers: vec![
                KeyValue::new("authorization", "Bearer abc"),
                KeyValue::new("Authorization", "Bearer {{token}}"),
                KeyValue::new("X-Other", "secret"),
            ],
            ..Request::default()
        };
        let fields: Vec<(SecretField, String)> = literal_secrets(&request)
            .into_iter()
            .map(|secret| (secret.field, secret.value))
            .collect();
        assert_eq!(
            fields,
            [
                (SecretField::BasicPassword, "hunter2".to_string()),
                (SecretField::AuthorizationHeader, "abc".to_string()),
            ]
        );
        let api_key = Request {
            auth: Auth::ApiKey {
                name: "X-API-Key".to_string(),
                value: "k-123".to_string(),
                location: ApiKeyLocation::Header,
            },
            ..Request::default()
        };
        assert_eq!(literal_secrets(&api_key)[0].field, SecretField::ApiKeyValue);
    }

    #[test]
    fn replacing_puts_the_variable_and_keeps_the_scheme() {
        let mut request = bearer("abc");
        request
            .headers
            .push(KeyValue::new("Authorization", "Bearer abc"));
        assert!(replace_secret(
            &mut request,
            SecretField::BearerToken,
            "abc",
            "token"
        ));
        assert!(replace_secret(
            &mut request,
            SecretField::AuthorizationHeader,
            "abc",
            "token"
        ));
        assert_eq!(
            request.auth,
            Auth::Bearer {
                token: "{{token}}".to_string()
            }
        );
        assert_eq!(request.headers[0].value, "Bearer {{token}}");
        assert!(literal_secrets(&request).is_empty());
        // Another value is left alone.
        assert!(!replace_secret(
            &mut bearer("xyz"),
            SecretField::BearerToken,
            "abc",
            "token"
        ));
    }
}
