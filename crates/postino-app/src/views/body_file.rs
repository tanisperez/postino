//! The Binary body of the Body tab (#51) and the file picker it shares with the Multipart table
//! (#329). What a file is and how it is written is in `state/body_file.rs`.

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::*;
use gpui_kit::prelude::*;
use gpui_kit::*;
use rust_i18n::t;

use postino_core::{Body, VarScope, file_content_type, interpolate};

use crate::state::body_file::{self, FileStatus};
use crate::state::response_render::format_size;
use crate::state::variable_hint::VariableContext;
use crate::theme::PaletteExt;
use crate::theme::metrics::{RADIUS_MD, VARIABLE_FIELD_HEIGHT};
use crate::views::components::{
    IconButton, InlineMessage, InlineMessageKind, SecondaryButton, VariableField,
};

use super::request_editor::{CompletionField, define_variable_click, request_history};
use super::root::AppView;

/// Height of the drop zone, the import wizard's.
const DROP_ZONE_HEIGHT: f32 = 150.0;
/// The group of the drop zone, whose text changes while a file is over it.
const DROP_GROUP: &str = "binary-drop";

/// Which body value a chosen file goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileTarget {
    /// The Binary body.
    Binary,
    /// The value of this row of the Multipart table.
    Multipart(usize),
}

/// The file of the active tab's Binary body, as last looked at.
pub(crate) struct BinaryFile {
    /// What it was looked up for: the path as written and the variables. `None` makes the next
    /// render look again, keeping what is shown meanwhile.
    key: Option<(String, Rc<VariableContext>)>,
    /// The path with its variables resolved.
    resolved: String,
    /// `None` until the first look ends.
    status: Option<FileStatus>,
    /// Why copying it into the workspace failed.
    copy_error: Option<String>,
}

/// Builds the path input of a Binary body, subscribed to write typed changes back.
pub(crate) fn build_path_input(
    tab_id: &str,
    path: &str,
    window: &mut Window,
    cx: &mut Context<AppView>,
) -> Entity<InputState> {
    let input =
        cx.new(|cx| InputState::new(window, cx).placeholder(t!("request.body.file_placeholder")));
    let path = path.to_string();
    input.update(cx, |state, cx| state.set_value(path, window, cx));
    let tab_id = tab_id.to_string();
    cx.subscribe(
        &input,
        move |view, entity, event: &InputEvent, cx| match event {
            InputEvent::Change => {
                let value = entity.read(cx).value().to_string();
                view.edit_request(&tab_id, Some("body-file"), cx, |request| {
                    if let Body::Binary(path) = &mut request.body {
                        *path = value;
                    }
                });
                view.on_completion_field_changed(CompletionField::BinaryPath, cx);
            }
            InputEvent::Blur => view.on_completion_field_blurred(CompletionField::BinaryPath, cx),
            _ => {}
        },
    )
    .detach();
    input
}

impl AppView {
    fn workspace_root(&self) -> Option<PathBuf> {
        self.state
            .workspace
            .as_ref()
            .map(|workspace| workspace.root().to_path_buf())
    }

    /// Looks at the file of a Binary body again on the next render: it may have changed while the
    /// window was in the background.
    pub(crate) fn recheck_binary_file(&mut self) {
        if let Some(file) = &mut self.request_editor.binary_file {
            file.key = None;
        }
    }

    /// Looks at the file of the active tab's Binary body, off the UI thread, when its path or the
    /// variables changed since the last time.
    pub(crate) fn sync_binary_file(&mut self, body: &Body, cx: &mut Context<Self>) {
        let Body::Binary(path) = body else {
            self.request_editor.binary_file = None;
            return;
        };
        let context = self.request_editor.variable_context.clone();
        // The key is the text as written, not the resolved one: a template function such as
        // `{{ uuid() }}` gives another value each time, which would never settle.
        let known = self
            .request_editor
            .binary_file
            .as_ref()
            .and_then(|file| file.key.as_ref())
            .is_some_and(|(text, seen)| text == path && *seen == context);
        if known {
            return;
        }
        let environment = self.active_environment();
        let resolved = interpolate(
            path,
            &VarScope {
                request_vars: &[],
                session_env: self.state.session_env.as_slice(),
                environment: &environment.variables,
            },
        )
        .text
        .trim()
        .to_string();
        let previous = self
            .request_editor
            .binary_file
            .take()
            .filter(|file| file.resolved == resolved);
        let (status, copy_error) =
            previous.map_or((None, None), |file| (file.status, file.copy_error));
        self.request_editor.binary_file = Some(BinaryFile {
            key: Some((path.clone(), context)),
            resolved: resolved.clone(),
            status,
            copy_error,
        });
        if resolved.is_empty() {
            return;
        }
        let root = self.workspace_root();
        cx.spawn(async move |this, cx| {
            let looked = resolved.clone();
            let status = cx
                .background_spawn(async move {
                    let full = body_file::full_path(&looked, root.as_deref());
                    body_file::check(&full, root.as_deref())
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                if let Some(file) = &mut view.request_editor.binary_file
                    && file.resolved == resolved
                    && file.status != Some(status)
                {
                    file.status = Some(status);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Opens the system's file picker and writes the chosen file in `target`.
    pub(crate) fn pick_body_file(
        &mut self,
        tab_id: &str,
        target: FileTarget,
        cx: &mut Context<Self>,
    ) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        let tab_id = tab_id.to_string();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = receiver.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |view, cx| {
                view.set_body_file(&tab_id, target, path, cx);
            });
        })
        .detach();
    }

    /// Writes `file` in `target` as one undo step, relative when it is in the workspace.
    fn set_body_file(
        &mut self,
        tab_id: &str,
        target: FileTarget,
        file: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let stored = body_file::stored_path(&file, self.workspace_root().as_deref());
        self.edit_active_request(tab_id, cx, |request| {
            match (target, &mut request.body) {
                (FileTarget::Binary, Body::Binary(path)) => *path = stored,
                (FileTarget::Multipart(index), Body::Multipart(rows)) => {
                    if let Some(row) = rows.get_mut(index) {
                        row.value = body_file::multipart_file_value(&stored);
                    }
                }
                // The body type changed while the picker was open.
                _ => {}
            }
        });
        self.request_editor.resync_values = true;
    }

    /// Leaves the Binary body without a file.
    fn clear_binary_file(&mut self, tab_id: &str, cx: &mut Context<Self>) {
        self.edit_active_request(tab_id, cx, |request| {
            if let Body::Binary(path) = &mut request.body {
                path.clear();
            }
        });
        self.request_editor.resync_values = true;
    }

    /// Copies the file of the Binary body next to its request and uses the copy.
    fn copy_binary_file(&mut self, tab_id: &str, cx: &mut Context<Self>) {
        let (Some(root), Some(file)) = (self.workspace_root(), &self.request_editor.binary_file)
        else {
            return;
        };
        let source = body_file::full_path(&file.resolved, Some(&root));
        let resolved = file.resolved.clone();
        let tab_id = tab_id.to_string();
        cx.spawn(async move |this, cx| {
            let request_id = tab_id.clone();
            let copied = cx
                .background_spawn(async move {
                    body_file::copy_into_workspace(&source, &root, &request_id)
                })
                .await;
            let _ = this.update(cx, |view, cx| match copied {
                Ok(copy) => view.set_body_file(&tab_id, FileTarget::Binary, copy, cx),
                Err(error) => {
                    log::warn!("could not copy a body file: {:?}", error.kind());
                    if let Some(file) = &mut view.request_editor.binary_file
                        && file.resolved == resolved
                    {
                        file.copy_error = Some(error.to_string());
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    /// Renders the Binary body: the path with its picker, then the drop zone or the chosen file.
    pub(crate) fn render_binary_body(
        &self,
        tab_id: &str,
        path: &str,
        cx: &Context<Self>,
    ) -> AnyElement {
        let Some(input) = &self.request_editor.binary_path else {
            return div().into_any_element();
        };
        let weak = cx.weak_entity();
        let palette = cx.palette();
        let context = self.request_editor.variable_context.clone();

        let pick_weak = weak.clone();
        let pick_tab = tab_id.to_string();
        let pick: Rc<dyn Fn(&mut App)> = Rc::new(move |cx| {
            let _ = pick_weak.update(cx, |view, cx| {
                view.pick_body_file(&pick_tab, FileTarget::Binary, cx);
            });
        });
        let button_pick = pick.clone();
        let path_row = h_flex()
            .gap(px(8.0))
            .items_center()
            .child(
                div().flex_1().min_w_0().child(
                    VariableField::new(
                        "binary-path",
                        input.clone(),
                        path.to_string(),
                        context.clone(),
                    )
                    .on_chip_click(define_variable_click(&weak, &context))
                    .history(request_history(&weak)),
                ),
            )
            .child(
                div().flex_shrink_0().child(
                    SecondaryButton::new("binary-choose", t!("request.body.choose_file"))
                        .icon(IconName::FolderOpen)
                        .height(VARIABLE_FIELD_HEIGHT)
                        .on_click(move |_, _, cx| button_pick(cx)),
                ),
            );

        let drop_weak = weak.clone();
        let drop_tab = tab_id.to_string();
        let accent_subtle = palette.accent_subtle;
        let empty = path.trim().is_empty();
        v_flex()
            .id("binary-body")
            .size_full()
            .gap(px(10.0))
            .rounded(px(RADIUS_MD))
            .when(!empty, |body| {
                body.drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(accent_subtle))
            })
            // Dropped here, a file is the body; anywhere else in the window it is an import.
            .on_drop(move |paths: &ExternalPaths, _, cx| {
                cx.stop_propagation();
                if let Some(file) = paths.paths().first().cloned() {
                    let _ = drop_weak.update(cx, |view, cx| {
                        view.set_body_file(&drop_tab, FileTarget::Binary, file, cx);
                    });
                }
            })
            .child(path_row)
            .map(|body| {
                if empty {
                    body.child(render_drop_zone(pick, cx))
                } else {
                    body.children(self.render_binary_file(tab_id, cx))
                }
            })
            .into_any_element()
    }

    /// The card of the chosen file and, under it, how it is sent or what is wrong with it.
    fn render_binary_file(&self, tab_id: &str, cx: &Context<Self>) -> Option<AnyElement> {
        let file = self.request_editor.binary_file.as_ref()?;
        let palette = cx.palette();
        let weak = cx.weak_entity();
        let content_type = file_content_type(&file.resolved);
        let name = PathBuf::from(&file.resolved).file_name().map_or_else(
            || file.resolved.clone(),
            |name| name.to_string_lossy().into_owned(),
        );
        let written = file.key.as_ref().map(|(text, _)| text.as_str());
        let (icon, color, detail) = match file.status {
            Some(FileStatus::Missing) => (
                IconName::FileX,
                palette.danger,
                t!("request.body.file_missing").into_owned(),
            ),
            Some(FileStatus::Found { size, .. }) => {
                let size = format_size(usize::try_from(size).unwrap_or(usize::MAX));
                let mut detail = format!("{size} \u{b7} {content_type}");
                // With variables, the path says which file they lead to.
                if written.is_some_and(|text| text.contains("{{")) {
                    detail = format!("{} \u{b7} {detail}", file.resolved);
                }
                (IconName::File, palette.accent_text, detail)
            }
            None => (
                IconName::File,
                palette.accent_text,
                content_type.to_string(),
            ),
        };
        let clear_weak = weak.clone();
        let clear_tab = tab_id.to_string();
        let card = h_flex()
            .gap(px(14.0))
            .items_center()
            .px(px(16.0))
            .py(px(12.0))
            .rounded(px(RADIUS_MD))
            .border_1()
            .border_color(palette.border)
            .bg(palette.raised)
            .child(
                Icon::new(icon)
                    .size(px(22.0))
                    .flex_shrink_0()
                    .text_color(color),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.0))
                    .child(div().truncate().font_weight(FontWeight::MEDIUM).child(name))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.0))
                            .text_color(palette.fg_muted)
                            .child(detail),
                    ),
            )
            .child(
                IconButton::new("binary-clear", IconName::X)
                    .tooltip(t!("request.body.file_remove").into_owned())
                    .on_click(move |_, _, cx| {
                        let _ = clear_weak
                            .update(cx, |view, cx| view.clear_binary_file(&clear_tab, cx));
                    }),
            );

        let note = match file.status {
            Some(FileStatus::Found { outside: true, .. }) => {
                let copy_tab = tab_id.to_string();
                Some(
                    InlineMessage::new(
                        InlineMessageKind::Warning,
                        t!("request.body.file_outside").into_owned(),
                    )
                    .action(t!("request.body.file_copy"), move |_, cx| {
                        let _ = weak.update(cx, |view, cx| view.copy_binary_file(&copy_tab, cx));
                    })
                    .into_any_element(),
                )
            }
            Some(FileStatus::Found { outside: false, .. }) => Some(
                div()
                    .text_size(px(12.0))
                    .text_color(palette.fg_muted)
                    .child(t!("request.body.file_sent_as", content_type = content_type))
                    .into_any_element(),
            ),
            _ => None,
        };
        Some(
            v_flex()
                .gap(px(10.0))
                .child(card)
                .children(note)
                .children(file.copy_error.as_ref().map(|error| {
                    InlineMessage::new(
                        InlineMessageKind::Danger,
                        t!("request.body.file_copy_failed", error = error).into_owned(),
                    )
                }))
                .into_any_element(),
        )
    }
}

/// The area that takes a dropped file, or opens the picker on a click.
fn render_drop_zone(pick: Rc<dyn Fn(&mut App)>, cx: &App) -> AnyElement {
    let palette = cx.palette();
    let (hover, pressed, accent_subtle) = (palette.hover, palette.pressed, palette.accent_subtle);
    let (border_hover, accent) = (palette.fg_subtle, palette.accent);
    v_flex()
        .id("binary-drop-zone")
        .group(DROP_GROUP)
        .h(px(DROP_ZONE_HEIGHT))
        .flex_none()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .rounded(px(10.0))
        .border_1()
        .border_dashed()
        .border_color(palette.border_strong)
        .cursor_pointer()
        .hover(move |style| style.bg(hover).border_color(border_hover))
        .active(move |style| style.bg(pressed))
        .drag_over::<ExternalPaths>(move |style, _, _, _| {
            style.bg(accent_subtle).border_color(accent)
        })
        .on_click(move |_, _, cx| pick(cx))
        .child(
            Icon::new(IconName::FileUp)
                .size(px(22.0))
                .text_color(palette.accent_text),
        )
        .child(
            div()
                .relative()
                .font_weight(FontWeight::MEDIUM)
                .child(
                    div()
                        .group_drag_over::<ExternalPaths>(DROP_GROUP, |style| style.invisible())
                        .child(t!("request.body.file_drop")),
                )
                .child(
                    h_flex()
                        .absolute()
                        .inset_0()
                        .justify_center()
                        .whitespace_nowrap()
                        .invisible()
                        .group_drag_over::<ExternalPaths>(DROP_GROUP, |style| style.visible())
                        .child(t!("request.body.file_drop_here")),
                ),
        )
        .child(
            div()
                .text_size(px(12.0))
                .text_color(palette.fg_muted)
                .child(t!("request.body.file_as_is")),
        )
        .into_any_element()
}
