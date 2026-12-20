//! [`ErrorRule`], what counts as an error in a load test, and [`TestsOutcome`], what the tests of
//! one request said.
//!
//! With [`ErrorRule::Tests`], a request whose scripts ran tests is judged by them: a test that
//! fails, or a post-response script that throws, makes it an error, whatever its status, and a
//! 404 a passing test expects is not one. A request without tests is judged by its status, as
//! with [`ErrorRule::Status`]. A timeout or a request that could not be sent is always an error.

use serde::{Deserialize, Serialize};

use crate::status::StatusKey;

/// What counts as an error in a load test run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ErrorRule {
    /// The tests of a request decide, and its status when it has none. The default of a new run.
    #[default]
    Tests,
    /// Only the status: 400 or above is an error, the rule of runs saved before 1.6.0.
    Status,
}

impl ErrorRule {
    /// Every rule, in the order the app and the console list them.
    pub const ALL: [ErrorRule; 2] = [ErrorRule::Tests, ErrorRule::Status];

    /// The rule of a run saved before the rule existed: those runs only looked at the status.
    #[must_use]
    pub fn legacy() -> Self {
        ErrorRule::Status
    }

    /// The name used by `--errors` and in the JSON report: `tests` or `status`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            ErrorRule::Tests => "tests",
            ErrorRule::Status => "status",
        }
    }

    /// Parses [`Self::name`], case-insensitive.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|rule| rule.name().eq_ignore_ascii_case(text.trim()))
    }

    /// Whether a sample with `status` whose tests said `tests` is an error under this rule.
    #[must_use]
    pub fn is_error(self, status: StatusKey, tests: TestsOutcome) -> bool {
        match (status, self, tests) {
            (StatusKey::Timeout | StatusKey::Failed, _, _) => true,
            (_, ErrorRule::Tests, TestsOutcome::Failed) => true,
            (_, ErrorRule::Tests, TestsOutcome::Passed) => false,
            _ => status.is_error(),
        }
    }
}

/// What the tests of one request said.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TestsOutcome {
    /// It ran no test, and its post-response script, if any, did not throw.
    #[default]
    None,
    /// Every test passed.
    Passed,
    /// A test failed, or the post-response script threw.
    Failed,
}

impl TestsOutcome {
    /// The `tests` column of a sample log: empty, `pass` or `fail`.
    #[must_use]
    pub fn csv_text(self) -> &'static str {
        match self {
            TestsOutcome::None => "",
            TestsOutcome::Passed => "pass",
            TestsOutcome::Failed => "fail",
        }
    }

    /// Parses [`Self::csv_text`].
    #[must_use]
    pub fn parse_csv(text: &str) -> Option<Self> {
        match text {
            "" => Some(TestsOutcome::None),
            "pass" => Some(TestsOutcome::Passed),
            "fail" => Some(TestsOutcome::Failed),
            _ => None,
        }
    }

    /// Whether the request ran tests (or a post script that threw), so it counts in the Tests
    /// column.
    #[must_use]
    pub fn ran(self) -> bool {
        self != TestsOutcome::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOT_FOUND: StatusKey = StatusKey::Code(404);
    const OK: StatusKey = StatusKey::Code(200);

    #[test]
    fn with_tests_the_tests_decide() {
        let rule = ErrorRule::Tests;
        assert!(!rule.is_error(NOT_FOUND, TestsOutcome::Passed));
        assert!(rule.is_error(OK, TestsOutcome::Failed));
        // No tests: the status decides.
        assert!(rule.is_error(NOT_FOUND, TestsOutcome::None));
        assert!(!rule.is_error(OK, TestsOutcome::None));
        // Without a response, always an error.
        assert!(rule.is_error(StatusKey::Timeout, TestsOutcome::Passed));
        assert!(rule.is_error(StatusKey::Failed, TestsOutcome::None));
    }

    #[test]
    fn with_status_the_tests_do_not_count() {
        let rule = ErrorRule::Status;
        assert!(rule.is_error(NOT_FOUND, TestsOutcome::Passed));
        assert!(!rule.is_error(OK, TestsOutcome::Failed));
    }

    #[test]
    fn names_and_csv_text_round_trip() {
        for rule in ErrorRule::ALL {
            assert_eq!(ErrorRule::parse(rule.name()), Some(rule));
        }
        assert_eq!(ErrorRule::parse(" TESTS "), Some(ErrorRule::Tests));
        assert_eq!(ErrorRule::parse("both"), None);
        for outcome in [
            TestsOutcome::None,
            TestsOutcome::Passed,
            TestsOutcome::Failed,
        ] {
            assert_eq!(TestsOutcome::parse_csv(outcome.csv_text()), Some(outcome));
        }
    }
}
