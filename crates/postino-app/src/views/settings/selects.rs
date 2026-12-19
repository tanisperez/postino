//! The Settings selects: language, the two font families, the color of the occurrences, the JSON
//! indentation, invalid TLS certificates, the largest response and the log level. Every one is telaio's
//! [`SearchableSelect`], with a search box for the long font lists.
//!
//! A select needs a state entity, so they are created when the dialog opens
//! ([`AppView::open_settings`]) and kept in [`AppView`]. Each option has a stable string id (the
//! family name, the megabytes, the position in the enum's `ALL`) apart from its translated label.

use gpui_kit::prelude::*;
use gpui_kit::*;
use rust_i18n::t;
use telaio_ui::components::{
    SearchableSelect, SelectHandle, SelectOption, on_pick, pick, select_state, set_options,
};

use crate::state;
use crate::state::editor_settings::OccurrencesColor;
use crate::state::locale::LanguageChoice;
use crate::state::settings::{InvalidTlsCertificates, LogLevel, Settings};

use super::AppView;

/// The entity behind one Settings select.
pub(super) type SettingsSelect = SelectHandle;

/// The selects, cheap to clone into the dialog's render.
#[derive(Clone)]
pub(super) struct SelectHandles {
    pub(super) language: SettingsSelect,
    pub(super) ui_font: SettingsSelect,
    pub(super) mono_font: SettingsSelect,
    pub(super) occurrences_color: SettingsSelect,
    pub(super) json_indent: SettingsSelect,
    pub(super) tls: SettingsSelect,
    pub(super) max_response: SettingsSelect,
    pub(super) log_level: SettingsSelect,
}

/// The selects plus the subscriptions that route their choices to [`AppView`].
pub(crate) struct SettingsSelects {
    pub(super) handles: SelectHandles,
    /// The installed font families, read when the dialog opens, to rebuild the font lists when
    /// the language changes the bundled fonts' labels.
    installed: Vec<String>,
    _subscriptions: Vec<Subscription>,
}

/// The id of the `index`th value of an enum's `ALL`.
fn index_id(index: usize) -> SharedString {
    index.to_string().into()
}

/// The enum value an [`index_id`] stands for.
fn from_index_id<T: Copy>(all: &[T], id: &str) -> Option<T> {
    id.parse::<usize>()
        .ok()
        .and_then(|index| all.get(index).copied())
}

fn language_options() -> Vec<SelectOption> {
    LanguageChoice::ALL
        .iter()
        .enumerate()
        .map(|(index, choice)| {
            SelectOption::new(index_id(index), super::language_choice_label(*choice))
        })
        .collect()
}

/// The theme's color and the presets, plus a color written by hand in the file, with the stored
/// name as the id.
fn occurrences_color_options(current: OccurrencesColor) -> Vec<SelectOption> {
    let mut colors = OccurrencesColor::PRESETS.to_vec();
    if !colors.contains(&current) {
        colors.push(current);
    }
    colors
        .into_iter()
        .map(|color| SelectOption::new(color.name(), color.label()))
        .collect()
}

/// "2 spaces" and "4 spaces", with the number of spaces as the id.
fn json_indent_options() -> Vec<SelectOption> {
    state::settings::JSON_INDENT_OPTIONS
        .iter()
        .map(|&spaces| {
            let count = state::number::format_integer(spaces as u64);
            SelectOption::new(
                spaces.to_string(),
                t!("settings.editor.indent_spaces", count = count.as_str()),
            )
        })
        .collect()
}

fn tls_options() -> Vec<SelectOption> {
    InvalidTlsCertificates::ALL
        .iter()
        .enumerate()
        .map(|(index, choice)| SelectOption::new(index_id(index), choice.label()))
        .collect()
}

fn log_level_options() -> Vec<SelectOption> {
    LogLevel::ALL
        .iter()
        .enumerate()
        .map(|(index, level)| SelectOption::new(index_id(index), level.label()))
        .collect()
}

/// The preset sizes, plus a value written by hand in the file so the current choice is listed.
fn max_response_options(current: u32) -> Vec<SelectOption> {
    let mut choices = state::settings::MAX_RESPONSE_MB_OPTIONS.to_vec();
    if !choices.contains(&current) {
        choices.push(current);
        choices.sort_unstable();
    }
    choices
        .into_iter()
        .map(|mb| SelectOption::new(mb.to_string(), state::settings::max_response_label(mb)))
        .collect()
}

/// The installed families with the bundled one first (labelled as such), plus the current one when
/// it is no longer installed, so the box never shows empty.
fn font_options(bundled: &str, installed: &[String], current: &str) -> Vec<SelectOption> {
    telaio_ui::fonts::font_options(bundled, installed, current)
        .into_iter()
        .map(|name| {
            let label = if name == bundled {
                t!("settings.font_bundled", name = name.as_str()).into_owned()
            } else {
                name.clone()
            };
            SelectOption::new(name, label)
        })
        .collect()
}

/// Creates one select showing `selected`, and routes its confirmed choices to `handler`.
fn create_select(
    options: Vec<SelectOption>,
    selected: &str,
    searchable: bool,
    handler: impl Fn(&mut AppView, &str, &mut Window, &mut Context<AppView>) + 'static,
    subscriptions: &mut Vec<Subscription>,
    window: &mut Window,
    cx: &mut Context<AppView>,
) -> SettingsSelect {
    let select = select_state(options, Some(selected), searchable, window, cx);
    subscriptions.push(on_pick(&select, window, cx, handler));
    select
}

impl SettingsSelects {
    /// Builds the selects from the current settings and the installed font families.
    pub(super) fn new(
        settings: &Settings,
        installed: &[String],
        window: &mut Window,
        cx: &mut Context<AppView>,
    ) -> Self {
        let mut subscriptions = Vec::new();
        let language = create_select(
            language_options(),
            &index_id(language_index(settings.language)),
            false,
            |view, id, window, cx| {
                if let Some(choice) = from_index_id(&LanguageChoice::ALL, id) {
                    view.set_language(choice, window, cx);
                }
            },
            &mut subscriptions,
            window,
            cx,
        );
        let ui_font = create_select(
            font_options("Geist", installed, &settings.ui_font),
            &settings.ui_font,
            true,
            |view, id, window, cx| view.set_ui_font(id.to_string(), window, cx),
            &mut subscriptions,
            window,
            cx,
        );
        let mono_font = create_select(
            font_options("Geist Mono", installed, &settings.mono_font),
            &settings.mono_font,
            true,
            |view, id, window, cx| view.set_mono_font(id.to_string(), window, cx),
            &mut subscriptions,
            window,
            cx,
        );
        let occurrences_color = create_select(
            occurrences_color_options(settings.occurrences_color),
            &settings.occurrences_color.name(),
            false,
            |view, id, window, cx| {
                if let Some(color) = OccurrencesColor::parse(id) {
                    view.set_occurrences_color(color, window, cx);
                }
            },
            &mut subscriptions,
            window,
            cx,
        );
        let json_indent = create_select(
            json_indent_options(),
            &settings.json_indent.to_string(),
            false,
            |view, id, window, cx| {
                if let Ok(spaces) = id.parse::<usize>() {
                    view.set_json_indent(spaces, window, cx);
                }
            },
            &mut subscriptions,
            window,
            cx,
        );
        let tls = create_select(
            tls_options(),
            &index_id(tls_index(settings.invalid_tls_certificates)),
            false,
            |view, id, window, cx| {
                if let Some(choice) = from_index_id(&InvalidTlsCertificates::ALL, id) {
                    view.set_invalid_tls_certificates(choice, window, cx);
                }
            },
            &mut subscriptions,
            window,
            cx,
        );
        let max_response = create_select(
            max_response_options(settings.max_response_mb),
            &settings.max_response_mb.to_string(),
            false,
            |view, id, window, cx| {
                if let Ok(mb) = id.parse::<u32>() {
                    view.set_max_response_mb(mb, window, cx);
                }
            },
            &mut subscriptions,
            window,
            cx,
        );
        let log_level = create_select(
            log_level_options(),
            &index_id(log_level_index(settings.log_level)),
            false,
            |view, id, window, cx| {
                if let Some(level) = from_index_id(&LogLevel::ALL, id) {
                    view.set_log_level(level, window, cx);
                }
            },
            &mut subscriptions,
            window,
            cx,
        );
        Self {
            handles: SelectHandles {
                language,
                ui_font,
                mono_font,
                occurrences_color,
                json_indent,
                tls,
                max_response,
                log_level,
            },
            installed: installed.to_vec(),
            _subscriptions: subscriptions,
        }
    }

    /// Shows `settings` in every select, for a change made outside them (Reset to defaults).
    /// With `relabel`, the translated labels are rebuilt too (the language changed), the font lists
    /// included, whose bundled family is labelled as such.
    pub(super) fn sync(
        &self,
        settings: &Settings,
        relabel: bool,
        window: &mut Window,
        cx: &mut Context<AppView>,
    ) {
        let handles = &self.handles;
        if relabel {
            set_options(&handles.language, language_options(), false, window, cx);
            set_options(
                &handles.json_indent,
                json_indent_options(),
                false,
                window,
                cx,
            );
            set_options(&handles.tls, tls_options(), false, window, cx);
            set_options(&handles.log_level, log_level_options(), false, window, cx);
            set_options(
                &handles.ui_font,
                font_options("Geist", &self.installed, &settings.ui_font),
                true,
                window,
                cx,
            );
            set_options(
                &handles.mono_font,
                font_options("Geist Mono", &self.installed, &settings.mono_font),
                true,
                window,
                cx,
            );
        }
        set_options(
            &handles.max_response,
            max_response_options(settings.max_response_mb),
            false,
            window,
            cx,
        );
        set_options(
            &handles.occurrences_color,
            occurrences_color_options(settings.occurrences_color),
            false,
            window,
            cx,
        );
        pick(
            &handles.occurrences_color,
            &settings.occurrences_color.name(),
            window,
            cx,
        );
        pick(
            &handles.language,
            &index_id(language_index(settings.language)),
            window,
            cx,
        );
        pick(&handles.ui_font, &settings.ui_font, window, cx);
        pick(&handles.mono_font, &settings.mono_font, window, cx);
        pick(
            &handles.json_indent,
            &settings.json_indent.to_string(),
            window,
            cx,
        );
        pick(
            &handles.tls,
            &index_id(tls_index(settings.invalid_tls_certificates)),
            window,
            cx,
        );
        pick(
            &handles.max_response,
            &settings.max_response_mb.to_string(),
            window,
            cx,
        );
        pick(
            &handles.log_level,
            &index_id(log_level_index(settings.log_level)),
            window,
            cx,
        );
    }
}

fn language_index(choice: LanguageChoice) -> usize {
    LanguageChoice::ALL
        .iter()
        .position(|candidate| *candidate == choice)
        .unwrap_or(0)
}

fn tls_index(choice: InvalidTlsCertificates) -> usize {
    InvalidTlsCertificates::ALL
        .iter()
        .position(|candidate| *candidate == choice)
        .unwrap_or(0)
}

fn log_level_index(level: LogLevel) -> usize {
    LogLevel::ALL
        .iter()
        .position(|candidate| *candidate == level)
        .unwrap_or(0)
}

/// The design system's select box for `select`. `mono` renders the label in that family at the
/// editor size.
pub(super) fn render_select(
    id: &'static str,
    select: &SettingsSelect,
    mono: Option<SharedString>,
) -> AnyElement {
    let field = SearchableSelect::new(id, select);
    match mono {
        Some(family) => field.mono(family),
        None => field,
    }
    .into_any_element()
}
