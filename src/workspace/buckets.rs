use super::dialogs::{check, field, input};
use super::*;
use crate::{
    bucket::{Encryption, parse_cors, parse_policy},
    inspect::Target,
};
use aws_sdk_s3::types::ServerSideEncryption;
use gpui_component::{
    input::{Textarea, TextareaState},
    radio::{Radio, RadioGroup},
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

impl Workspace {
    pub(super) fn review_change<F: Future<Output = Result<()>> + Send + 'static>(
        t: Target,
        action: &'static str,
        warning: String,
        w: &mut Window,
        cx: &mut Context<Self>,
        apply: impl Fn(Target) -> F + 'static,
    ) {
        w.close_dialog(cx);
        Self::confirm(
            format!("{action}?"),
            (
                "",
                format!("{warning}\n\n{} · {}", t.remote.profile.name, t.uri()),
            ),
            action,
            true,
            w,
            cx,
            move |s, _, cx| {
                s.task(
                    apply(t.clone()),
                    |s, result, cx| match result {
                        Ok(()) => s.notice = Some(("Bucket configuration updated".into(), false)),
                        Err(e) => s.error(e, cx),
                    },
                    cx,
                );
            },
        )
    }

    pub(super) fn public_access(
        t: Target,
        before: [bool; 4],
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let flags = before.map(|v| Rc::new(Cell::new(v)));
        let weak = cx.weak_entity();
        w.open_dialog(cx, move |d, _, _| {
            let weak = weak.clone();
            let t = t.clone();
            let after = flags.each_ref().map(|f| f.get());
            let mut list = v_flex().gap_3().child(text(t.uri()).text_color(rgb(SUB)));
            for (i, (id, label)) in [
                ("block-acls", "Block new public ACLs"),
                ("ignore-acls", "Ignore public ACLs"),
                ("block-policies", "Block new public bucket policies"),
                (
                    "restrict-public",
                    "Restrict access to buckets with public policies",
                ),
            ]
            .into_iter()
            .enumerate()
            {
                list = list.child(check(id, label, &flags[i]));
            }
            let warning = if (0..4).any(|i| before[i] && !after[i]) {
                "Removing protections can expose objects through existing access lists or policies."
            } else {
                "These protections may prevent public or cross-account access."
            };
            d.width(px(550.)).title("Block public access").child(
                list.child(div().text_size(px(13.)).text_color(rgb(SUB)).child(
                    "Bucket settings only. Account or organization restrictions can still apply.",
                ))
                .child(
                    Button::new("review-access")
                        .label("Review changes")
                        .primary()
                        .disabled(before == after)
                        .on_click(move |_, w, cx| {
                            let _ = weak.update(cx, |_, cx| {
                                Self::review_change(
                                    t.clone(),
                                    "Update public access",
                                    warning.into(),
                                    w,
                                    cx,
                                    move |t| async move { t.set_public_block(before, after).await },
                                )
                            });
                        }),
                ),
            )
        });
    }

    pub(super) fn encryption(
        t: Target,
        before: Encryption,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let weak = cx.weak_entity();
        let current = before
            .as_ref()
            .and_then(|r| r.apply_server_side_encryption_by_default());
        let index = current.and_then(|v| match v.sse_algorithm {
            ServerSideEncryption::Aes256 => Some(0),
            ServerSideEncryption::AwsKms => Some(1),
            ServerSideEncryption::AwsKmsDsse => Some(2),
            _ => None,
        });
        let selected = Rc::new(Cell::new(index));
        let key = input(
            current.and_then(|v| v.kms_master_key_id()).unwrap_or(""),
            "Provider default",
            false,
            w,
            cx,
        );
        let bucket_key = Rc::new(Cell::new(
            before
                .as_ref()
                .and_then(|r| r.bucket_key_enabled)
                .unwrap_or_default(),
        ));
        let initial = current
            .map_or("Not configured", |v| v.sse_algorithm.as_str())
            .to_string();
        w.open_dialog(cx, move |d, _, _| {
            let selected = selected.clone();
            let key = key.clone();
            let which = selected.get();
            let use_bucket_key = which == Some(1) && bucket_key.get();
            let t = t.clone();
            let before = before.clone();
            let weak = weak.clone();
            let choices = RadioGroup::horizontal("encryption-mode")
                .child(Radio::new("managed").label("SSE-S3"))
                .child(Radio::new("kms").label("SSE-KMS"))
                .child(Radio::new("dsse").label("DSSE-KMS"))
                .selected_index(which)
                .on_change(move |i, w, _| {
                    selected.set(Some(*i));
                    w.refresh()
                });
            let hint = "For new uploads only. KMS requires key permissions and may incur charges.";
            let body = v_flex()
                .gap_3()
                .child(text(format!("{}   ·   Current   {initial}", t.uri())).text_color(rgb(SUB)))
                .child(choices)
                .when(matches!(which, Some(1 | 2)), |el| el.child(field("KMS key ARN or ID", &key)))
                .when(which == Some(1), |el| el.child(check("bucket-key", "Use an S3 Bucket Key", &bucket_key)))
                .child(div().text_size(px(13.)).text_color(rgb(SUB)).child(hint))
                .child(
                    Button::new("review-encryption")
                        .primary()
                        .label("Review changes")
                        .disabled(which.is_none())
                        .on_click(move |_, w, cx| {
                            let algorithm = match which {
                                Some(0) => ServerSideEncryption::Aes256,
                                Some(1) => ServerSideEncryption::AwsKms,
                                Some(2) => ServerSideEncryption::AwsKmsDsse,
                                _ => return,
                            };
                            let value = key.read(cx).value().trim().to_string();
                            let kms = (which != Some(0) && !value.is_empty()).then_some(value);
                            let name = algorithm.as_str();
                            let mut warning = format!("Use {name} for new uploads. Existing objects keep their encryption.");
                            if let Some(id) = &kms {
                                warning.push_str(&format!("\nKey   {id}"));
                            }
                            let before = before.clone();
                            let _ = weak.update(cx, |_, cx| {
                                Self::review_change(t.clone(), "Update encryption", warning, w, cx, move |t| {
                                    let before = before.clone();
                                    let kms = kms.clone();
                                    let algorithm = algorithm.clone();
                                    async move { t.set_encryption(&before, algorithm, kms, use_bucket_key).await }
                                })
                            });
                        }),
                );
            d.width(px(550.)).title("Default encryption").child(body)
        });
    }

    pub(super) fn bucket_document(
        t: Target,
        title: &'static str,
        before: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
                        .when(delete, |b| b.ghost().text_color(rgb(WARN)))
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
                .child(text(t.uri()).text_color(rgb(SUB)))
                .child(
                    Textarea::new(&state)
                        .aria_label(title)
                        .h((w.viewport_size().height - px(300.)).min(px(420.))),
                )
                .when(!msg.is_empty(), |el| el.child(text(msg).text_color(rgb(WARN))))
                .child(buttons);
            d.title(title).width(px(700.)).child(body)
        });
    }
}
