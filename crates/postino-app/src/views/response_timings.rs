//! The timings of a response (#310, the design's "Response Timing" page): the total time in the
//! response's tab bar is a button that opens a popover with the phases of the request as a
//! waterfall (DNS, connection, TLS, waiting, download), the address it went to and whether the
//! connection was new or reused. When the connection had to try another address (Happy
//! Eyeballs, #306), a note in amber says which one was left and why.

use std::net::SocketAddr;
use std::time::Duration;

use gpui_kit::Anchor;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::popover::{Popover, PopoverState};
use gpui_kit::component::*;
use gpui_kit::prelude::*;
use gpui_kit::*;
use postino_core::{Response, SkipReason, Timings};
use rust_i18n::t;
use telaio_ui::components::OpenOnClickExt as _;

use crate::state::env_color::EnvColor;
use crate::state::locale::plural;
use crate::state::response_render::format_duration;
use crate::theme::metrics::RADIUS_SM;
use crate::theme::{Palette, PaletteExt, PostinoColors};
use crate::views::components::NeutralButtonExt;

/// The width of the popover.
const POPOVER_WIDTH: f32 = 420.0;
/// The widths of the label and bar columns of a phase row.
const LABEL_WIDTH: f32 = 112.0;
const TRACK_WIDTH: f32 = 200.0;
/// The narrowest bar a phase that happened gets, so a fast one still shows.
const MIN_BAR: f32 = 2.0;
/// The width of the labels of the footer.
const FOOTER_LABEL_WIDTH: f32 = 72.0;

/// One row of the waterfall.
struct Phase {
    label: String,
    /// `None` when the phase did not happen; the text says why.
    time: Option<Duration>,
    absent: String,
    color: Hsla,
    /// Painted in `warning`: the connection had to leave an address.
    slow: bool,
    note: Option<String>,
}

/// The total time of `response`, as a button that opens its timings. Plain text when the
/// response has none.
pub(crate) fn render_timings_trigger(id: &str, response: &Response, cx: &App) -> AnyElement {
    let palette = cx.palette();
    let total = format_duration(response.time);
    let Some(timings) = response.timings.as_deref().cloned() else {
        return div()
            .text_size(px(12.0))
            .text_color(palette.fg_muted)
            .child(total)
            .into_any_element();
    };
    let time = response.time;
    let trigger = Button::new(SharedString::from(format!("{id}-timings")))
        .neutral_ghost(cx, palette.fg_muted)
        .h(px(22.0))
        .px(px(7.0))
        // Keeps the text where it was before it became a button.
        .mx(px(-7.0))
        .rounded(px(RADIUS_SM))
        .text_size(px(12.0))
        .text_color(palette.fg_muted)
        .tooltip(t!("response.timings.tooltip"))
        .label(total)
        .dropdown_caret(true);
    Popover::new(SharedString::from(format!("{id}-timings-popover")))
        .anchor(Anchor::TopRight)
        .w(px(POPOVER_WIDTH))
        .p(px(14.0))
        .trigger(trigger.open_on_click())
        .content(move |_, _, cx: &mut Context<PopoverState>| {
            let palette = cx.palette();
            let mono = cx.theme().mono_font_family.clone();
            render_timings(&timings, time, &palette, &mono)
        })
        .into_any_element()
}

/// The popover's content, also shown in the console's network entry: the title and total, the
/// waterfall and the footer.
pub(crate) fn render_timings(
    timings: &Timings,
    total: Duration,
    palette: &Palette,
    mono: &SharedString,
) -> Div {
    let phases = phases(timings, palette);
    let scale = total.as_secs_f32().max(f32::EPSILON);
    let mut at = Duration::ZERO;
    let mut rows = v_flex().gap(px(7.0));
    for phase in phases {
        let left = at.as_secs_f32() / scale * TRACK_WIDTH;
        let width = phase
            .time
            .map(|time| (time.as_secs_f32() / scale * TRACK_WIDTH).max(MIN_BAR));
        at += phase.time.unwrap_or_default();
        rows = rows.child(render_phase(&phase, left, width, mono, palette));
    }

    let connection = if timings.reused {
        t!("response.timings.reused_keep_alive")
    } else if timings.tls.is_some() {
        t!("response.timings.new_tls")
    } else {
        t!("response.timings.new")
    };
    let mut footer = v_flex()
        .gap(px(4.0))
        .pt(px(10.0))
        .border_t_1()
        .border_color(palette.border)
        .text_size(px(12.0));
    if let Some(address) = &timings.address {
        footer = footer.child(footer_row(
            t!("response.timings.server").into_owned(),
            div()
                .font_family(mono.clone())
                .text_color(palette.fg)
                .child(address.clone()),
            palette,
        ));
    }
    footer = footer.child(footer_row(
        t!("response.timings.connection").into_owned(),
        div()
            .text_color(palette.fg_muted)
            .child(connection.into_owned()),
        palette,
    ));

    v_flex()
        .gap(px(12.0))
        .text_size(px(13.0))
        .text_color(palette.fg)
        .child(
            h_flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(t!("response.timings.title").into_owned()),
                )
                .child(div().flex_1())
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(palette.fg_muted)
                        .child(t!("response.timings.total").into_owned()),
                )
                .child(
                    div()
                        .font_family(mono.clone())
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(format_phase(total)),
                ),
        )
        .child(rows)
        .child(footer)
}

/// The phases of `timings`, with their colors, absences and notes.
fn phases(timings: &Timings, palette: &Palette) -> Vec<Phase> {
    let reused = t!("response.timings.reused").into_owned();
    let absent_tls = if timings.reused {
        reused.clone()
    } else {
        t!("response.timings.no_tls").into_owned()
    };
    // Amber only when an address cost time; one refused at once is only noted.
    let slow = timings
        .skipped
        .iter()
        .any(|skipped| matches!(skipped.reason, SkipReason::NoAnswer(_)));
    let redirects =
        (timings.redirects > 0).then(|| plural("response.timings.redirects", timings.redirects));
    vec![
        Phase {
            label: t!("response.timings.dns").into_owned(),
            time: timings.dns,
            absent: reused.clone(),
            color: palette.info,
            slow: false,
            note: None,
        },
        Phase {
            label: t!("response.timings.connect").into_owned(),
            time: timings.connect,
            absent: reused,
            color: palette.env_color(EnvColor::Teal),
            slow,
            note: skipped_note(timings),
        },
        Phase {
            label: t!("response.timings.tls").into_owned(),
            time: timings.tls,
            absent: absent_tls,
            color: palette.env_color(EnvColor::Violet),
            slow: false,
            note: None,
        },
        Phase {
            label: t!("response.timings.wait").into_owned(),
            time: Some(timings.wait),
            absent: String::new(),
            color: palette.accent_text,
            slow: false,
            note: redirects,
        },
        Phase {
            label: t!("response.timings.download").into_owned(),
            time: Some(timings.download),
            absent: String::new(),
            color: palette.success,
            slow: false,
            note: None,
        },
    ]
}

/// "::1 did not answer in 250 ms; connected to 127.0.0.1", or `None` when the first address
/// answered.
fn skipped_note(timings: &Timings) -> Option<String> {
    if timings.skipped.is_empty() {
        return None;
    }
    // A request that connected twice (a TLS fallback, a redirect) left the same address twice.
    let mut seen = Vec::new();
    let mut parts: Vec<String> = timings
        .skipped
        .iter()
        .filter(|skipped| {
            let new = !seen.contains(&&skipped.address);
            seen.push(&skipped.address);
            new
        })
        .map(|skipped| {
            let address = host_of(&skipped.address);
            match &skipped.reason {
                SkipReason::NoAnswer(waited) => t!(
                    "response.timings.no_answer",
                    address = address,
                    time = format_phase(*waited)
                )
                .into_owned(),
                SkipReason::Failed(error) => {
                    t!("response.timings.failed", address = address, error = error).into_owned()
                }
            }
        })
        .collect();
    if let Some(address) = &timings.address {
        parts.push(t!("response.timings.connected_to", address = host_of(address)).into_owned());
    }
    Some(parts.join("; "))
}

/// The IP of a `host:port` address, which is all a note needs: the port is the same for every
/// address of a host.
fn host_of(address: &str) -> String {
    address
        .parse::<SocketAddr>()
        .map_or_else(|_| address.to_string(), |address| address.ip().to_string())
}

/// A duration of the popover: like the tab bar's, but "<1 ms" instead of "0 ms".
fn format_phase(duration: Duration) -> String {
    if duration < Duration::from_millis(1) {
        "<1 ms".to_string()
    } else {
        format_duration(duration)
    }
}

/// A row of the waterfall: the swatch and label, the bar in its track, the time, and the note.
fn render_phase(
    phase: &Phase,
    left: f32,
    width: Option<f32>,
    mono: &SharedString,
    palette: &Palette,
) -> Div {
    let happened = phase.time.is_some();
    let swatch = if happened {
        phase.color
    } else {
        palette.border_strong
    };
    let value_color = if phase.slow {
        palette.warning
    } else if happened {
        palette.fg_muted
    } else {
        palette.fg_subtle
    };
    let value = phase
        .time
        .map_or_else(|| phase.absent.clone(), format_phase);
    let mut track = div()
        .relative()
        .w(px(TRACK_WIDTH))
        .h(px(8.0))
        .rounded(px(2.0))
        .bg(palette.hover);
    if let Some(width) = width {
        track = track.child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(px(left.min(TRACK_WIDTH - MIN_BAR)))
                .w(px(width.min(TRACK_WIDTH - left).max(MIN_BAR)))
                .rounded(px(2.0))
                .bg(phase.color),
        );
    }
    v_flex()
        .gap(px(3.0))
        .child(
            h_flex()
                .items_center()
                .gap(px(10.0))
                .child(
                    h_flex()
                        .w(px(LABEL_WIDTH))
                        .flex_none()
                        .items_center()
                        .gap(px(7.0))
                        .text_color(if happened {
                            palette.fg
                        } else {
                            palette.fg_subtle
                        })
                        .child(div().size(px(8.0)).rounded(px(2.0)).bg(swatch))
                        .child(phase.label.clone()),
                )
                .child(track)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_right()
                        .font_family(mono.clone())
                        .text_size(px(12.0))
                        .text_color(value_color)
                        .child(value),
                ),
        )
        .when_some(phase.note.clone(), |row, note| {
            row.child(
                div()
                    .pl(px(17.0))
                    .text_size(px(12.0))
                    .line_height(relative(1.45))
                    .text_color(if phase.slow {
                        palette.warning
                    } else {
                        palette.fg_muted
                    })
                    .child(note),
            )
        })
}

/// A line of the footer: a muted label and its value.
fn footer_row(label: String, value: Div, palette: &Palette) -> Div {
    h_flex()
        .gap(px(8.0))
        .child(
            div()
                .w(px(FOOTER_LABEL_WIDTH))
                .flex_none()
                .text_color(palette.fg_subtle)
                .child(label),
        )
        .child(value)
}

#[cfg(test)]
mod tests {
    use super::{format_phase, skipped_note};
    use postino_core::{SkipReason, SkippedAddress, Timings};
    use pretty_assertions::assert_eq;
    use std::time::Duration;

    #[test]
    fn a_note_names_the_skipped_address_and_the_one_connected() {
        let timings = Timings {
            address: Some("127.0.0.1:8080".into()),
            skipped: vec![SkippedAddress {
                address: "[::1]:8080".into(),
                reason: SkipReason::NoAnswer(Duration::from_millis(250)),
            }],
            ..Timings::default()
        };
        assert_eq!(
            skipped_note(&timings).as_deref(),
            Some("::1 did not answer in 250 ms; connected to 127.0.0.1")
        );
        assert_eq!(skipped_note(&Timings::default()), None);
    }

    #[test]
    fn a_phase_under_a_millisecond_is_not_zero() {
        assert_eq!(format_phase(Duration::from_micros(300)), "<1 ms");
        assert_eq!(format_phase(Duration::from_millis(263)), "263 ms");
    }
}
