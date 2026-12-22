use super::*;
use objectwatch::storage::s3::{parse_cors, parse_policy};
use std::{cell::RefCell, rc::Rc};

impl Workspace {
    pub(super) fn bucket_document(
        t: Target,
        title: &'static str,
        before: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let colors = tokens(cx).colors;
        let cors = title == "CORS";
        let initial = before.as_deref().unwrap_or("");
        let text_value = serde_json::from_str::<serde_json::Value>(initial)
            .ok()
            .and_then(|v| serde_json::to_string_pretty(&v).ok())
            .unwrap_or_else(|| initial.to_string());
        let state = cx.new(|cx| {
            TextareaState::new(w, cx)
                .default_value(text_value)
                .placeholder(if cors {
                    r#"No rules configured. Enter a JSON array, for example
[{"AllowedOrigins":["https://example.org"],"AllowedMethods":["GET"]}]"#
                } else {
                    "No policy. Enter a JSON policy to add one."
                })
        });
        let weak = cx.weak_entity();
        let error = Rc::new(RefCell::new(String::new()));
        w.open_dialog(cx, move |d, w, _| {
            let mut buttons = h_flex().gap_3().justify_end();
            for delete in [true, false] {
                if delete && before.is_none() {
                    continue;
                }
                let state = state.clone();
                let t = t.clone();
                let weak = weak.clone();
                let error = error.clone();
                let before = before.clone();
                let label = match (cors, delete) {
                    (true, true) => "Delete CORS rules",
                    (true, false) => "Save CORS rules",
                    (false, true) => "Delete policy",
                    (false, false) => "Save policy",
                };
                buttons = buttons.child(
                    Button::new(label)
                        .label(label)
                        .when(delete, |b| b.ghost().text_color(colors.danger))
                        .when(!delete, |b| b.primary())
                        .on_click(move |_, w, cx| {
                            let after = if delete {
                                None
                            } else {
                                let json = state.read(cx).value().to_string();
                                let valid = if cors {
                                    parse_cors(&json).map(drop)
                                } else {
                                    parse_policy(&json).map(drop)
                                };
                                match valid {
                                    Ok(()) => Some(json),
                                    Err(e) => {
                                        *error.borrow_mut() = e.to_string();
                                        w.refresh();
                                        return;
                                    }
                                }
                            };
                            let before = before.clone();
                            let warning = if cors {
                                "This changes which websites can make cross-origin requests to this bucket. Check the allowed origins and methods."
                            } else {
                                "This can grant or revoke access to the entire bucket, including your own access."
                            };
                            let _ = weak.update(cx, |_, cx| {
                                Self::review_change(t.clone(), label, warning.into(), w, cx, move |t| {
                                    let before = before.clone();
                                    let after = after.clone();
                                    async move {
                                        if cors { t.set_cors(&before, after).await }
                                        else { t.set_policy(&before, after).await }
                                    }
                                })
                            });
                        }),
                );
            }
            let msg = error.borrow().clone();
            let body = v_flex()
                .gap_3()
                .child(text(t.uri()).text_color(colors.muted))
                .child(
                    Textarea::new(&state)
                        .aria_label(title)
                        .h((w.viewport_size().height - px(300.)).min(px(420.))),
                )
                .when(!msg.is_empty(), |el| el.child(text(msg).text_color(colors.danger)))
                .child(buttons);
            d.title(title).width(px(700.)).child(body)
        });
    }
}
