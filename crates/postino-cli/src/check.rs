//! `postino check`: reads every `.postino` request, every environment and the project file of
//! the workspace, and reports those that cannot be read. Nothing is sent. For CI.
//!
//! It also warns about the secrets written as is in a request
//! (`postino_core::secrets::literal_secrets`, #324). A warning does not change the exit code,
//! unless `--strict` is given.

use std::io::Write;

use postino_core::secrets::{SecretField, literal_secrets};
use postino_workspace::Workspace;
use serde_json::json;

use crate::args::{CheckArgs, OutputFormat};
use crate::context::{self, WorkspaceLookup};
use crate::exit::{self, CliError};
use crate::run::requests;
use crate::style::Style;

/// A file that cannot be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// The workspace relative path.
    pub file: String,
    /// Why.
    pub error: String,
}

/// A secret written in a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Warning {
    /// The workspace relative path.
    pub file: String,
    /// The 1-based line the secret is on, when it is found in the file's text.
    pub line: Option<usize>,
    /// Which secret.
    pub field: SecretField,
}

impl Warning {
    /// `bearer token written in the file`.
    fn message(&self) -> String {
        format!("{} written in the file", self.field.describe())
    }

    /// `file:line`, or the file alone.
    fn location(&self) -> String {
        match self.line {
            Some(line) => format!("{}:{line}", self.file),
            None => self.file.clone(),
        }
    }
}

/// What `check` read.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Checked {
    /// Requests read.
    pub requests: usize,
    /// Environments read.
    pub environments: usize,
    /// The files that could not be read.
    pub problems: Vec<Problem>,
    /// The secrets written in requests.
    pub warnings: Vec<Warning>,
}

/// Reads every file of `workspace`.
pub fn check(workspace: &Workspace) -> Checked {
    let mut checked = Checked::default();
    for entry in requests(workspace.tree()) {
        checked.requests += 1;
        match workspace.load_request(&entry.id) {
            Ok(request) => {
                let secrets = literal_secrets(&request);
                if secrets.is_empty() {
                    continue;
                }
                let text =
                    std::fs::read_to_string(workspace.root().join(&entry.id)).unwrap_or_default();
                for secret in secrets {
                    checked.warnings.push(Warning {
                        file: entry.id.clone(),
                        line: text
                            .lines()
                            .position(|line| line.contains(&secret.value))
                            .map(|index| index + 1),
                        field: secret.field,
                    });
                }
            }
            Err(error) => checked.problems.push(Problem {
                file: entry.id.clone(),
                error: error.to_string(),
            }),
        }
    }
    match workspace.list_environments() {
        Ok(names) => {
            for name in names {
                checked.environments += 1;
                if let Err(error) = workspace.load_environment(&name) {
                    checked.problems.push(Problem {
                        file: format!("environments/{name}.env"),
                        error: error.to_string(),
                    });
                }
            }
        }
        Err(error) => checked.problems.push(Problem {
            file: "environments/".to_string(),
            error: error.to_string(),
        }),
    }
    if let Err(error) = workspace.load_project() {
        checked.problems.push(Problem {
            file: ".postino/project.toml".to_string(),
            error: error.to_string(),
        });
    }
    checked
}

/// The readable report.
fn human(checked: &Checked, style: Style) -> String {
    let mut out = String::new();
    for problem in &checked.problems {
        out.push_str(&format!(
            " {} {}: {}\n",
            style.red("✗"),
            problem.file,
            problem.error
        ));
    }
    for (index, warning) in checked.warnings.iter().enumerate() {
        out.push_str(&format!(
            " {} {}  {}\n",
            style.yellow("!"),
            warning.location(),
            warning.message()
        ));
        if index == 0 {
            let variable = warning.field.default_variable();
            out.push_str(&format!(
                "     {}\n",
                style.dim(&format!(
                    "use a variable, such as {variable} = {{{{{variable}}}}} in a .local.env"
                ))
            ));
        }
    }
    let plural = |count: usize, one: &str, many: &str| {
        if count == 1 {
            format!("1 {one}")
        } else {
            format!("{count} {many}")
        }
    };
    let what = format!(
        "{} and {}",
        plural(checked.requests, "request", "requests"),
        plural(checked.environments, "environment", "environments")
    );
    let warnings = plural(checked.warnings.len(), "warning", "warnings");
    match (checked.problems.is_empty(), checked.warnings.is_empty()) {
        (true, true) => out.push_str(&format!(" {} {what}, all valid\n", style.green("✓"))),
        (true, false) => out.push_str(&format!(
            "\n {} {what}, all valid, {}\n",
            style.green("✓"),
            style.yellow(&warnings)
        )),
        (false, _) => {
            let problems = plural(checked.problems.len(), "problem", "problems");
            let mut line = format!("\n {what} checked, {}", style.red(&problems));
            if !checked.warnings.is_empty() {
                line.push_str(&format!(", {}", style.yellow(&warnings)));
            }
            out.push_str(&line);
            out.push('\n');
        }
    }
    out
}

/// The JSON lines report.
fn json_lines(checked: &Checked) -> String {
    let mut out = String::new();
    for problem in &checked.problems {
        out.push_str(
            &json!({"type": "problem", "file": problem.file, "error": problem.error}).to_string(),
        );
        out.push('\n');
    }
    for warning in &checked.warnings {
        out.push_str(
            &json!({
                "type": "warning",
                "file": warning.file,
                "line": warning.line,
                "warning": warning.message(),
            })
            .to_string(),
        );
        out.push('\n');
    }
    out.push_str(
        &json!({
            "type": "summary",
            "requests": checked.requests,
            "environments": checked.environments,
            "problems": checked.problems.len(),
            "warnings": checked.warnings.len(),
        })
        .to_string(),
    );
    out.push('\n');
    out
}

/// Runs `postino check` and returns its exit code.
pub fn command(args: &CheckArgs) -> u8 {
    match execute(args) {
        Ok(code) => code,
        Err(error) => {
            eprintln!(
                "{} {error}",
                Style::stderr(args.common.no_color).red("error:")
            );
            error.code
        }
    }
}

fn execute(args: &CheckArgs) -> Result<u8, CliError> {
    if args.output == OutputFormat::Junit {
        return Err(CliError::usage("check prints human or json output"));
    }
    let workspace = context::open_workspace(
        &args.common,
        WorkspaceLookup::OrFolder(context::current_dir()),
    )?
    .ok_or_else(|| CliError::file("no workspace"))?;
    let checked = check(&workspace);
    let text = match args.output {
        OutputFormat::Json => json_lines(&checked),
        _ => human(&checked, Style::stdout(args.common.no_color)),
    };
    let _ = std::io::stdout().lock().write_all(text.as_bytes());
    Ok(if !checked.problems.is_empty() {
        exit::FILE
    } else if args.strict && !checked.warnings.is_empty() {
        exit::FAILED
    } else {
        exit::SUCCESS
    })
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    #[test]
    fn broken_files_are_reported_and_the_rest_counted() {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path();
        std::fs::create_dir_all(root.join("auth")).expect("folder");
        std::fs::create_dir_all(root.join("environments")).expect("envs");
        std::fs::write(root.join("auth/login.postino"), "POST https://api/login\n").expect("ok");
        std::fs::write(root.join("auth/bad.postino"), "post lowercase\n").expect("bad");
        std::fs::write(root.join("environments/dev.env"), "base=http://dev\n").expect("env");
        std::fs::write(root.join("environments/broken.env"), "no equals sign\n").expect("env");
        let workspace = Workspace::open(root).expect("workspace");

        let checked = check(&workspace);
        assert_eq!(checked.requests, 2);
        assert_eq!(checked.environments, 2);
        let files: Vec<&str> = checked.problems.iter().map(|p| p.file.as_str()).collect();
        assert_eq!(files, ["auth/bad.postino", "environments/broken.env"]);

        let text = human(&checked, Style::PLAIN);
        assert!(text.contains(" ✗ auth/bad.postino: "), "{text}");
        assert!(text.ends_with("2 requests and 2 environments checked, 2 problems\n"));
        let lines = json_lines(&checked);
        assert_eq!(lines.lines().count(), 3);
    }

    #[test]
    fn a_token_written_in_a_request_is_a_warning_with_its_line() {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path();
        std::fs::create_dir_all(root.join("environments")).expect("envs");
        std::fs::write(
            root.join("me.postino"),
            "GET https://api/me\n\n::: auth bearer\ntoken = eyJhbGci\n",
        )
        .expect("request");
        std::fs::write(
            root.join("safe.postino"),
            "GET https://api/me\n\n::: auth bearer\ntoken = {{token}}\n",
        )
        .expect("request");
        let workspace = Workspace::open(root).expect("workspace");

        let checked = check(&workspace);
        assert!(checked.problems.is_empty());
        assert_eq!(
            checked.warnings,
            [Warning {
                file: "me.postino".to_string(),
                line: Some(4),
                field: SecretField::BearerToken,
            }]
        );
        let text = human(&checked, Style::PLAIN);
        assert!(
            text.contains(" ! me.postino:4  bearer token written in the file\n"),
            "{text}"
        );
        assert!(text.contains("token = {{token}} in a .local.env"), "{text}");
        assert!(text.ends_with("all valid, 1 warning\n"), "{text}");
        assert!(json_lines(&checked).contains(r#""type":"warning""#));
    }

    #[test]
    fn a_clean_workspace_says_so() {
        let checked = Checked {
            requests: 1,
            environments: 0,
            problems: Vec::new(),
            warnings: Vec::new(),
        };
        assert_eq!(
            human(&checked, Style::PLAIN),
            " ✓ 1 request and 0 environments, all valid\n"
        );
    }
}
