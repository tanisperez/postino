//! "Move to a variable" (#324): the dialog the Auth tab's notice opens when a secret is written
//! in the request. It writes the secret to an environment's `.local.env`, which Git ignores, and
//! puts `{{name}}` in its place, in this request and, if asked, in the others with the same
//! value. The plain logic lives in `state::move_secret`.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::*;
use gpui_kit::prelude::*;
use gpui_kit::*;
use rust_i18n::t;
use telaio_ui::components::OpenOnClickExt as _;

use postino_core::secrets::SecretField;
use postino_workspace::{EnvChange, EnvLayer};

use crate::state::locale;
use crate::state::move_secret::{self, file_key, is_valid_name, shortened};
use crate::state::workspace_log::log_workspace_error;
use crate::theme::PaletteExt;
use crate::theme::metrics::{INPUT_PADDING_X, MODAL_WIDTH_DEFAULT, RADIUS_MD};
use crate::views::components::{
    HoverInput, ModalPlacement, PrimaryButton, SecondaryButton, edit_menu_area, framed_dialog,
    modal_body, modal_footer, modal_header_with_icon, no_input_menu,
};

use super::root::AppView;

/// What the dialog's controls hold between renders.
struct MoveChoice {
    /// The environment whose `.local.env` gets the variable. `None` until one is chosen, when
    /// no environment is active.
    environment: Option<String>,
    /// Whether the other requests with the same value change too.
    others: bool,
}

impl AppView {
    /// Opens "Move to a variable" for the secret `value`, written in `field` of the request of
    /// tab `tab_id`.
    pub(crate) fn open_move_secret_dialog(
        &mut self,
        tab_id: String,
        field: SecretField,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(workspace) = self.state.workspace.as_ref() else {
            return;
        };
        let environments = workspace.list_environments().unwrap_or_default();
        let others = move_secret::requests_with_secret(workspace, &value, &tab_id);
        let active = self
            .state
            .active_environment
            .clone()
            .filter(|name| environments.contains(name));
        let choice = Rc::new(RefCell::new(MoveChoice {
            environment: active,
            others: true,
        }));

        let input = cx.new(|cx| InputState::new(window, cx));
        input.update(cx, |state, cx| {
            state.set_value(field.default_variable(), window, cx);
        });
        // Re-renders the dialog as the name is typed, for its preview and its Move button.
        window
            .subscribe(&input, cx, |_, event: &InputEvent, window, _| {
                if matches!(event, InputEvent::Change) {
                    window.refresh();
                }
            })
            .detach();

        let weak = cx.weak_entity();
        let dialog_input = input.clone();
        window.open_dialog(cx, move |dialog, window, _| {
            let input = dialog_input.clone();
            let choice = choice.clone();
            let environments = environments.clone();
            let others = others.clone();
            let value = value.clone();
            let tab_id = tab_id.clone();
            let weak = weak.clone();
            framed_dialog(
                dialog,
                MODAL_WIDTH_DEFAULT,
                None,
                ModalPlacement::DEFAULT,
                window,
                move |_, cx| {
                    let palette = cx.palette();
                    let mono = cx.theme().mono_font_family.clone();
                    let name = input.read(cx).value().trim().to_string();
                    let chosen = choice.borrow().environment.clone();
                    let change_others = choice.borrow().others;
                    let can_move = chosen.is_some() && is_valid_name(&name);

                    let label = |text: String| {
                        div()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::MEDIUM)
                            .child(text)
                    };
                    let menu_choice = choice.clone();
                    let menu_environments = environments.clone();
                    let trigger_text = match &chosen {
                        Some(name) => format!("environments/{name}.local.env"),
                        None => t!("request.move_secret.choose_environment").into_owned(),
                    };
                    let environment_select = telaio_ui::components::select_trigger(
                        "move-secret-environment",
                        &palette,
                        cx,
                    )
                    .w_full()
                    .child(telaio_ui::components::select_label_row(
                        div()
                            .font_family(mono.clone())
                            .text_color(if chosen.is_some() {
                                palette.fg
                            } else {
                                palette.fg_subtle
                            })
                            .child(trigger_text),
                        &palette,
                    ))
                    .open_on_click()
                    .dropdown_menu(move |mut menu, _, _| {
                        for name in &menu_environments {
                            let choice = menu_choice.clone();
                            let name = name.clone();
                            menu = menu.item(PopupMenuItem::new(name.clone()).on_click(
                                move |_, window, _| {
                                    choice.borrow_mut().environment = Some(name.clone());
                                    window.refresh();
                                },
                            ));
                        }
                        menu
                    });

                    let mut body = v_flex()
                        .gap(px(14.0))
                        .child(
                            v_flex()
                                .gap(px(6.0))
                                .child(label(t!("request.move_secret.name").into_owned()))
                                .child(
                                    edit_menu_area(&input).w_full().child(HoverInput::new(
                                        "move-secret-name",
                                        &input,
                                        Input::new(&input)
                                            .context_menu(no_input_menu())
                                            .font_family(mono.clone())
                                            .px(px(INPUT_PADDING_X))
                                            .py_0(),
                                    )),
                                ),
                        )
                        .child(
                            v_flex()
                                .gap(px(6.0))
                                .child(label(t!("request.move_secret.saved_in").into_owned()))
                                .child(environment_select)
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(palette.fg_muted)
                                        .child(if environments.is_empty() {
                                            t!("request.move_secret.no_environments")
                                        } else {
                                            t!("request.move_secret.private")
                                        }),
                                ),
                        );
                    if !others.is_empty() {
                        let toggle_choice = choice.clone();
                        body = body.child(
                            h_flex()
                                .id("move-secret-others")
                                .items_start()
                                .gap(px(10.0))
                                .cursor_pointer()
                                .on_click(move |_, window, _| {
                                    let mut choice = toggle_choice.borrow_mut();
                                    choice.others = !choice.others;
                                    window.refresh();
                                })
                                .child(
                                    div().pt(px(1.0)).child(
                                        Checkbox::new("move-secret-others-check")
                                            .checked(change_others),
                                    ),
                                )
                                .child(div().flex_1().min_w_0().child(locale::plural(
                                    "request.move_secret.others",
                                    others.len(),
                                ))),
                        );
                    }
                    let key = file_key(field);
                    let shown_name = if name.is_empty() {
                        "…"
                    } else {
                        name.as_str()
                    };
                    body = body.child(
                        v_flex()
                            .gap(px(2.0))
                            .px(px(12.0))
                            .py(px(10.0))
                            .rounded(px(RADIUS_MD))
                            .border_1()
                            .border_color(palette.border)
                            .bg(palette.surface)
                            .font_family(mono.clone())
                            .text_size(px(12.5))
                            .child(
                                div()
                                    .text_color(palette.danger)
                                    .child(format!("- {key}{}", shortened(&value))),
                            )
                            .child(
                                div()
                                    .text_color(palette.success)
                                    .child(format!("+ {key}{{{{{shown_name}}}}}")),
                            ),
                    );

                    let submit_choice = choice.clone();
                    let submit_input = input.clone();
                    let submit_value = value.clone();
                    let submit_tab = tab_id.clone();
                    let submit_others = others.clone();
                    let submit_weak = weak.clone();
                    v_flex()
                        .child(modal_header_with_icon(
                            gpui_kit::assets::IconName::Variable,
                            palette.accent_text,
                            t!(match field {
                                SecretField::BearerToken | SecretField::AuthorizationHeader =>
                                    "request.move_secret.title_token",
                                SecretField::BasicPassword => "request.move_secret.title_password",
                                SecretField::ApiKeyValue => "request.move_secret.title_api_key",
                            }),
                            cx,
                        ))
                        .child(modal_body().child(body))
                        .child(
                            modal_footer(cx)
                                .child(
                                    SecondaryButton::new("move-secret-cancel", t!("common.cancel"))
                                        .on_click(|_, window, cx| window.close_dialog(cx)),
                                )
                                .child(
                                    PrimaryButton::new(
                                        "move-secret-ok",
                                        t!("request.move_secret.move"),
                                    )
                                    .disabled(!can_move)
                                    .on_click(
                                        move |_, window, cx| {
                                            let name =
                                                submit_input.read(cx).value().trim().to_string();
                                            let choice = submit_choice.borrow();
                                            let Some(environment) = choice.environment.clone()
                                            else {
                                                return;
                                            };
                                            if !is_valid_name(&name) {
                                                return;
                                            }
                                            let others = if choice.others {
                                                submit_others.clone()
                                            } else {
                                                Vec::new()
                                            };
                                            window.close_dialog(cx);
                                            let value = submit_value.clone();
                                            let tab_id = submit_tab.clone();
                                            let _ = submit_weak.update(cx, |view, cx| {
                                                view.move_secret_to_variable(
                                                    &tab_id,
                                                    &value,
                                                    &name,
                                                    &environment,
                                                    &others,
                                                    cx,
                                                );
                                            });
                                        },
                                    ),
                                ),
                        )
                        .into_any_element()
                },
            )
        });
        input.update(cx, |state, cx| {
            state.focus(window, cx);
            state.select_all(window, cx);
        });
    }

    /// Writes `value` to the variable `name` of `environment`'s `.local.env` and puts `{{name}}`
    /// in its place in the request of tab `tab_id` and in the requests `others`. An open tab is
    /// edited like a typed change, and saved when it had nothing else unsaved; a request that is
    /// not open is rewritten on disk.
    pub(crate) fn move_secret_to_variable(
        &mut self,
        tab_id: &str,
        value: &str,
        name: &str,
        environment: &str,
        others: &[String],
        cx: &mut Context<Self>,
    ) {
        let Some(workspace) = self.state.workspace.as_ref() else {
            return;
        };
        let change = EnvChange::Set {
            layer: EnvLayer::Local,
            key: name.to_string(),
            value: value.to_string(),
        };
        if let Err(error) = workspace.save_environment(environment, &[change]) {
            log_workspace_error(&format!("move a secret to {environment}"), &error);
            self.workspace_error = Some(error.to_string());
            cx.notify();
            return;
        }

        let mut moved = 0;
        for id in std::iter::once(tab_id).chain(others.iter().map(String::as_str)) {
            if let Some(index) = self.state.tabs.index_of(id) {
                let was_dirty = self.state.tabs.get(index).is_some_and(|tab| tab.dirty);
                self.edit_active_request(id, cx, |request| {
                    move_secret::replace_everywhere(request, value, name);
                });
                if !was_dirty {
                    self.save_tab(index, cx);
                }
                moved += 1;
                continue;
            }
            let Some(workspace) = self.state.workspace.as_mut() else {
                break;
            };
            match workspace.load_request(id) {
                Ok(mut request) => {
                    if move_secret::replace_everywhere(&mut request, value, name) {
                        match workspace.save_request(id, &request) {
                            Ok(()) => moved += 1,
                            Err(error) => {
                                log_workspace_error(&format!("save {id}"), &error);
                                self.workspace_error = Some(error.to_string());
                            }
                        }
                    }
                }
                Err(error) => log_workspace_error(&format!("load {id}"), &error),
            }
        }
        log::info!("moved a secret to a variable of {environment}, in {moved} request(s)");
        if self.state.active_environment.as_deref() == Some(environment) {
            self.state.reload_environment();
        }
        self.refresh_tree(cx);
        cx.notify();
    }
}
