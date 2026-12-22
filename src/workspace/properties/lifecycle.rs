use super::*;
use crate::workspace::dialogs::{check, field, input};
use aws_sdk_s3::types::ExpirationStatus;
use objectwatch::storage::s3::{Lifecycle, describe_rule};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use tnengine::components::radio::{Radio, RadioGroup};

const EXPIRY_WARNING: &str =
    "Existing objects may already qualify. Expiration can permanently delete data.";

impl Workspace {
    pub(super) fn lifecycle_rules(
        t: Target,
        config: Lifecycle,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let colors = tokens(cx).colors;
        let config = Arc::new(config);
        let weak = cx.weak_entity();
        w.open_dialog(cx, move |d, w, _| {
            let config = config.clone();
            let t = t.clone();
            let weak = weak.clone();
            let mut list = v_flex()
                .id("rules")
                .overflow_y_scroll()
                .max_h(w.viewport_size().height - px(280.))
                .when(config.rules.is_empty(), |el| {
                    el.child(
                        div()
                            .py_3()
                            .text_color(colors.muted)
                            .child("No lifecycle rules. Add a rule to clean up incomplete uploads or expire old objects."),
                    )
                });
            for (i, rule) in config.rules.iter().enumerate() {
                let enabled = rule.status() == &ExpirationStatus::Enabled;
                let name = rule.id().map(str::to_string).unwrap_or_else(|| format!("Rule {}", i + 1));
                let scope = describe_rule(rule);
                let mut row = h_flex().gap_3().py_3().border_t_1().border_color(colors.border).child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(text(format!("{}  ·  {}", name, rule.status().as_str())))
                        .child(div().text_size(px(13.)).text_color(colors.muted).child(scope.clone())),
                );
                for delete in [false, true] {
                    let t = t.clone();
                    let weak = weak.clone();
                    let before = config.clone();
                    let (label, action) = if delete {
                        ("Delete", "Delete rule")
                    } else if enabled {
                        ("Disable", "Disable rule")
                    } else {
                        ("Enable", "Enable rule")
                    };
                    let mut message = format!("{name}\n{scope}");
                    if !delete && !enabled && (rule.expiration().is_some() || rule.noncurrent_version_expiration().is_some()) {
                        message.push_str(&format!("\n\n{EXPIRY_WARNING}"));
                    }
                    row = row.child(
                        Button::new((label, i))
                            .label(label)
                            .small()
                            .when(delete, |b| b.ghost().text_color(colors.danger))
                            .on_click(move |_, w, cx| {
                                let before = before.clone();
                                let _ = weak.update(cx, |_, cx| {
                                    Self::review_change(t.clone(), action, message.clone(), w, cx, move |t| {
                                        let before = before.clone();
                                        async move {
                                            let mut rules = before.rules.clone();
                                            if delete {
                                                rules.remove(i);
                                            } else {
                                                rules[i].status = if enabled { ExpirationStatus::Disabled } else { ExpirationStatus::Enabled };
                                            }
                                            t.set_lifecycle(&before, rules).await
                                        }
                                    })
                                });
                            }),
                    );
                }
                list = list.child(row);
            }
            d.width(px(680.))
                .title("Lifecycle rules")
                .child(text(t.uri()).text_color(colors.muted))
                .child(list)
                .child(
                    h_flex()
                        .pt_3()
                        .justify_end()
                        .child(Button::new("new-rule").label("Add rule").primary().on_click(move |_, w, cx| {
                            w.close_dialog(cx);
                            let _ = weak.update(cx, |_, cx| Self::new_rule(t.clone(), config.clone(), w, cx));
                        })),
                )
        });
    }

    fn new_rule(t: Target, config: Arc<Lifecycle>, w: &mut Window, cx: &mut Context<Self>) {
        let colors = tokens(cx).colors;
        let name = input("", "Clean up drafts", false, w, cx);
        let prefix = input("", "drafts/", false, w, cx);
        let days = input("30", "Days", false, w, cx);
        let whole = Rc::new(Cell::new(false));
        let action = Rc::new(Cell::new(0));
        let error = Rc::new(RefCell::new(String::new()));
        let weak = cx.weak_entity();
        w.open_dialog(cx, move |d, _, _| {
            let (name, prefix, days) = (name.clone(), prefix.clone(), days.clone());
            let (whole, action, error) = (whole.clone(), action.clone(), error.clone());
            let (t, config, weak) = (t.clone(), config.clone(), weak.clone());
            let abort = action.get() == 0;
            let msg = error.borrow().clone();
            let choices = RadioGroup::horizontal("rule-action")
                .child(Radio::new("abort").label("Abort incomplete uploads"))
                .child(Radio::new("expire").label("Expire objects"))
                .selected_index(Some(action.get()))
                .on_change(move |i, w, _| {
                    action.set(*i);
                    w.refresh()
                });
            let body = v_flex()
                .gap_3()
                .child(text(t.uri()).text_color(colors.muted))
                .child(choices)
                .child(
                    h_flex()
                        .gap_3()
                        .child(field("Rule name", &name))
                        .child(field("After this many days", &days)),
                )
                .child(check("all-keys", "Apply to the entire bucket", &whole))
                .when(!whole.get(), |el| {
                    el.child(field("Only keys starting with this prefix", &prefix))
                })
                .when(!abort, |el| {
                    el.child(
                        div()
                            .text_size(px(13.))
                            .text_color(colors.danger)
                            .child(EXPIRY_WARNING),
                    )
                })
                .when(!msg.is_empty(), |el| {
                    el.child(text(msg).text_color(colors.danger))
                })
                .child(
                    Button::new("review-rule")
                        .primary()
                        .label("Review rule")
                        .on_click(move |_, w, cx| {
                            let p = prefix.read(cx).value();
                            let result = if !whole.get() && p.trim().is_empty() {
                                Err(anyhow::anyhow!(
                                    "Enter a prefix or select the entire bucket"
                                ))
                            } else {
                                config.new_rule(
                                    name.read(cx).value().trim(),
                                    if whole.get() { "" } else { &p },
                                    days.read(cx).value().trim().parse().unwrap_or_default(),
                                    abort,
                                )
                            };
                            let rule = match result {
                                Err(e) => {
                                    *error.borrow_mut() = e.to_string();
                                    w.refresh();
                                    return;
                                }
                                Ok(rule) => rule,
                            };
                            let mut message = format!(
                                "{}\n{}",
                                rule.id().unwrap_or_default(),
                                describe_rule(&rule)
                            );
                            if !abort {
                                message.push_str(&format!("\n\n{EXPIRY_WARNING}"));
                            }
                            let before = config.clone();
                            let _ = weak.update(cx, |_, cx| {
                                Self::review_change(
                                    t.clone(),
                                    "Create and enable rule",
                                    message,
                                    w,
                                    cx,
                                    move |t| {
                                        let before = before.clone();
                                        let mut rules = before.rules.clone();
                                        rules.push(rule.clone());
                                        async move { t.set_lifecycle(&before, rules).await }
                                    },
                                )
                            });
                        }),
                );
            d.width(px(540.)).title("New lifecycle rule").child(body)
        });
    }
}
