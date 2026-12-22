mod files;
mod navigation;
mod share;

use super::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use tnengine::components::button::ButtonVariant;
use tnengine::components::{
    checkbox::Checkbox,
    dialog::DialogButtonProps,
    input::{Input, InputState},
};

pub(super) fn input(
    value: &str,
    placeholder: impl Into<SharedString>,
    masked: bool,
    w: &mut Window,
    cx: &mut App,
) -> Entity<InputState> {
    let placeholder = placeholder.into();
    cx.new(|cx| {
        InputState::new(w, cx)
            .default_value(value.to_string())
            .placeholder(placeholder)
            .masked(masked)
    })
}
pub(super) fn field(label: impl Into<SharedString>, state: &Entity<InputState>) -> Div {
    let label = label.into();
    v_flex()
        .flex_1()
        .min_w_0()
        .gap_1()
        .child(text(label.clone()).text_size(px(13.)))
        .child(Input::new(state).accessibility_id(label))
}
pub(super) fn check(
    id: &'static str,
    label: impl Into<SharedString>,
    flag: &Rc<Cell<bool>>,
) -> Checkbox {
    let flag = flag.clone();
    Checkbox::new(id)
        .label(label.into())
        .checked(flag.get())
        .on_click(move |checked, w, _| {
            flag.set(*checked);
            w.refresh()
        })
}

impl Workspace {
    pub(super) fn confirm(
        title: impl Into<SharedString>,
        (warning, details): (impl Into<SharedString>, String),
        accept: impl Into<SharedString>,
        danger: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
        on_ok: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let weak = cx.weak_entity();
        let title = title.into();
        let warning = warning.into();
        let accept = accept.into();
        let on_ok = Rc::new(on_ok);
        w.open_alert_dialog(cx, move |d, w, _| {
            let weak = weak.clone();
            let on_ok = on_ok.clone();
            let reserved = if warning.is_empty() { 235. } else { 335. };
            d.confirm()
                .width(px(490.))
                .title(text(title.clone()).text_ellipsis_middle())
                .description(
                    v_flex()
                        .gap_3()
                        .when(!warning.is_empty(), |el| {
                            el.child(div().child(warning.clone()))
                        })
                        .child(
                            div()
                                .id("confirmation")
                                .max_h(w.viewport_size().height - px(reserved))
                                .overflow_y_scroll()
                                .child(details.clone()),
                        ),
                )
                .button_props(
                    DialogButtonProps::default()
                        .ok_text(accept.clone())
                        .ok_variant(if danger {
                            ButtonVariant::Danger
                        } else {
                            ButtonVariant::Primary
                        }),
                )
                .on_ok(move |_, w, cx| {
                    let _ = weak.update(cx, |s, cx| on_ok(s, w, cx));
                    true
                })
        });
    }

    pub(super) fn prompt(
        title: impl Into<SharedString>,
        label: impl Into<SharedString>,
        value: &str,
        accept: impl Into<SharedString>,
        w: &mut Window,
        cx: &mut Context<Self>,
        on_ok: impl Fn(&mut Self, String, &mut Context<Self>) -> Result<()> + 'static,
    ) {
        let colors = tokens(cx).colors;
        let title = title.into();
        let label = label.into();
        let accept = accept.into();
        let state = input(value, "", false, w, cx);
        let weak = cx.weak_entity();
        let on_ok = Rc::new(on_ok);
        let error = Rc::new(RefCell::new(String::new()));
        w.open_alert_dialog(cx, move |d, _, _| {
            let state = state.clone();
            let weak = weak.clone();
            let on_ok = on_ok.clone();
            let error = error.clone();
            let msg = error.borrow().clone();
            d.confirm()
                .width(px(520.))
                .title(text(title.clone()).text_ellipsis_middle())
                .child(field(label.clone(), &state))
                .when(!msg.is_empty(), |el| {
                    el.child(
                        div()
                            .id("prompt-error")
                            .max_h(px(88.))
                            .overflow_y_scroll()
                            .text_color(colors.danger)
                            .child(msg),
                    )
                })
                .button_props(DialogButtonProps::default().ok_text(accept.clone()))
                .on_ok(move |_, w, cx| {
                    let value = state.read(cx).value().to_string();
                    if let Ok(Err(err)) = weak.update(cx, |s, cx| on_ok(s, value, cx)) {
                        *error.borrow_mut() = format!("{err:#}");
                        w.refresh();
                        return false;
                    }
                    true
                })
        });
    }

    pub(super) fn appearance(w: &mut Window, cx: &mut App) {
        w.open_dialog(cx, |dialog, window, cx| {
            dialog.title(tr(cx, "ow-interface")).width(px(740.)).child(
                div()
                    .id("interface-settings")
                    .max_h(window.viewport_size().height - px(180.))
                    .overflow_y_scroll()
                    .pr_3()
                    .child(tnengine::shell::settings::standard_page(cx)),
            )
        });
    }

    pub(super) fn actions(&self, w: &mut Window, cx: &mut Context<Self>) {
        let weak = cx.weak_entity();
        let editing = self.panes[self.active].editor.is_some();
        w.open_dialog(cx, move |d, _, cx| {
            let mut list = v_flex().gap_1();
            for (action, label) in [
                ("Add connection", tr(cx, "ow-add")),
                ("Open folder", tr(cx, "ow-open-folder")),
                ("Copy to other pane", tr(cx, "ow-copy-other")),
                ("Move to other pane", tr(cx, "ow-move-other")),
                ("Rename", tr(cx, "ow-rename")),
                ("Properties", tr(cx, "ow-properties")),
                ("Share link", tr(cx, "ow-share")),
                ("Delete", tr(cx, "ow-delete")),
                ("Appearance", tr(cx, "ow-interface")),
                ("Settings", tr(cx, "tn-settings")),
                ("Quit", tr(cx, "ow-quit")),
            ] {
                if editing
                    && matches!(
                        action,
                        "Copy to other pane"
                            | "Move to other pane"
                            | "Rename"
                            | "Share link"
                            | "Delete"
                    )
                {
                    continue;
                }
                let weak = weak.clone();
                list = list.child(Button::new(action).label(label).ghost().on_click(
                    move |_, w, cx| {
                        w.close_dialog(cx);
                        let _ = weak.update(cx, |s, cx| match action {
                            "Add connection" => s.connection(None, w, cx),
                            "Open folder" => s.choose_local(s.active, w, cx),
                            "Copy to other pane" => s.copy_selection(false, w, cx),
                            "Move to other pane" => s.copy_selection(true, w, cx),
                            "Rename" => s.rename(w, cx),
                            "Properties" => s.details(w, cx),
                            "Share link" => s.share(w, cx),
                            "Delete" => s.delete(w, cx),
                            "Appearance" => Self::appearance(w, cx),
                            "Quit" => s.quit(w, cx),
                            _ => s.preferences(w, cx),
                        });
                    },
                ));
            }
            d.title(tr(cx, "ow-menu")).width(px(340.)).child(list)
        });
    }
}
