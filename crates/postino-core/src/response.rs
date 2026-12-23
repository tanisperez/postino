//! Types produced by sending a request: the resolved request actually sent, the response
//! received, and the outcome of post-response scripts.

use std::time::{Duration, SystemTime};

use crate::method::Method;

/// A single header or form field after interpolation, with disabled entries already removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedField {
    /// The field name, after interpolation.
    pub name: String,
    /// The field value, after interpolation.
    pub value: String,
}

/// The body of a [`ResolvedRequest`], after interpolation.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ResolvedBody {
    /// No body.
    #[default]
    None,
    /// A body ready to send, already encoded to bytes (for example a JSON string, or an
    /// urlencoded form).
    Bytes(Vec<u8>),
    /// The path of a file whose contents are the body, not read. Only in a preview (the code
    /// snippets name the file): a request that is sent has its contents in [`Self::Bytes`]. A boxed
    /// `str` keeps the enum as small as its `Vec`.
    File(Box<str>),
}

/// A [`crate::Request`] after variable interpolation: only enabled headers and query entries,
/// the query string appended to the URL, everything resolved to plain values. This is what
/// `postino-http` actually sends.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ResolvedRequest {
    /// The HTTP method.
    pub method: Method,
    /// The final URL, including the appended, interpolated query string.
    pub url: String,
    /// The headers to send, interpolated, disabled entries removed.
    pub headers: Vec<ResolvedField>,
    /// The body to send.
    pub body: ResolvedBody,
}

/// An HTTP response, as received.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    /// The HTTP status code.
    pub status: u16,
    /// The response headers, in the order received.
    pub headers: Vec<ResolvedField>,
    /// The raw response body.
    pub body: Vec<u8>,
    /// Total time spent sending the request and receiving the response.
    pub time: Duration,
    /// The response body size in bytes, equal to `body.len()`.
    pub size: usize,
    /// Set when the server's TLS certificate could not be verified and the request was sent
    /// anyway without verification. Holds the reason only, such as `certificate expired`, in
    /// English: each caller adds its own frame, translated in the app.
    pub tls_warning: Option<String>,
    /// Set when the server only offers outdated TLS (RSA key exchange, CBC cipher suites, TLS 1.0
    /// or 1.1) and the request went through the system TLS library instead of rustls.
    pub legacy_tls: bool,
    /// How `time` splits into the phases of the request (#310). `None` where no phases were
    /// measured, such as a response a script or a test made up. Boxed: most
    /// copies of a response never look at it.
    pub timings: Option<Box<Timings>>,
}

/// The phases of sending a request, in the order they happen (#310). Their sum is the
/// response's `time`. `dns`, `connect` and `tls` are `None` when the phase did not happen: a
/// reused connection skips all three, plain HTTP skips `tls`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Timings {
    /// Resolving the host name to addresses.
    pub dns: Option<Duration>,
    /// Opening the TCP connection, every address tried included.
    pub connect: Option<Duration>,
    /// The TLS handshake.
    pub tls: Option<Duration>,
    /// From the connection being ready to the response head: sending the request and the
    /// server's work, plus any redirect followed.
    pub wait: Duration,
    /// Reading the body.
    pub download: Duration,
    /// The request went on a connection a previous request had opened (keep-alive).
    pub reused: bool,
    /// The address the connection went to, such as `127.0.0.1:8080`, when known.
    pub address: Option<String>,
    /// The addresses tried before the one that answered, and why each was left.
    pub skipped: Vec<SkippedAddress>,
    /// How many redirects were followed.
    pub redirects: usize,
}

/// An address of the host that was tried and left for another one (Happy Eyeballs, #306).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedAddress {
    /// The address, such as `[::1]:8080`.
    pub address: String,
    /// Why it was left.
    pub reason: SkipReason,
}

/// Why an address of the host was left for another one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkipReason {
    /// It had not answered when another address connected, this long after its attempt began.
    NoAnswer(Duration),
    /// Its connection failed, with this error (in English, from the system).
    Failed(String),
}

/// The outcome of a single `test(name, fn)` call in a `::: post` script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestResult {
    /// The test name, as passed to `test()`.
    pub name: String,
    /// Whether every `expect()` assertion in the test passed.
    pub passed: bool,
    /// The failure message, if any. `None` when the test passed.
    pub message: Option<String>,
}

/// The severity of a [`ConsoleLine`], matching the `console.*` method used in a script.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsoleLevel {
    /// `console.log`
    Log,
    /// `console.info`
    Info,
    /// `console.warn`
    Warn,
    /// `console.error`
    Error,
}

/// The script a [`ConsoleLine`] came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptStage {
    /// The `::: pre` script, run before the request is sent.
    Pre,
    /// The `::: post` script, run after the response arrives.
    Post,
}

/// A single line captured from `console.log/info/warn/error` in a script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsoleLine {
    /// The console method used.
    pub level: ConsoleLevel,
    /// The logged text.
    pub text: String,
    /// The script that logged it.
    pub stage: ScriptStage,
    /// When it was logged. `None` when the script's clock could not be read.
    pub time: Option<SystemTime>,
    /// The line of the script that logged it, from 1, when the engine's stack trace has it.
    pub line: Option<u32>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    #[test]
    fn resolved_request_default_has_no_body() {
        let request = ResolvedRequest::default();
        assert_eq!(request.method, Method::Get);
        assert_eq!(request.body, ResolvedBody::None);
        assert!(request.headers.is_empty());
    }
}
