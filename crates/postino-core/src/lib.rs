//! Domain model, variable interpolation and template functions for Postino.
//!
//! This crate has no filesystem or network access. It defines the plain data types shared by
//! every other crate (`Method`, `Request`, `Environment`, `Response`, ...), the `{{ }}` variable
//! interpolation rules and the built-in template functions (`uuid()`, `now()`, ...) described in
//! `docs/format.md`.
#![warn(missing_docs)]

mod auth;
mod body;
mod environment;
pub mod functions;
mod interpolate;
mod key_value;
pub mod log_safe;
mod method;
mod oauth;
mod request;
mod response;
pub mod secrets;

pub use auth::{ApiKeyLocation, Auth};
pub use body::{Body, MultipartValue, file_content_type, multipart_value};
pub use environment::Environment;
pub use functions::{Arg, FunctionError};
pub use interpolate::{
    Interpolated, OAUTH_TOKEN_FUNCTION, OAUTH_TOKEN_KINDS, TemplateWarning, VarScope, VariableKind,
    VariableSpan, interpolate, oauth_token_calls, oauth_token_variable, variable_spans,
};
pub use key_value::KeyValue;
pub use method::Method;
pub use oauth::{
    ClientAuth, DEFAULT_TOKEN_PARAM, DEFAULT_TOKEN_PREFIX, ExtraParam, OAuthGrant, OAuthProfile,
    OAuthRedirect, ParamTarget, TokenPlacement, valid_profile_name,
};
pub use request::Request;
pub use response::{
    ConsoleLevel, ConsoleLine, ResolvedBody, ResolvedField, ResolvedRequest, Response, ScriptStage,
    SkipReason, SkippedAddress, TestResult, Timings,
};
