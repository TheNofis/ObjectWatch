mod credentials;
mod form;

use super::dialogs::{check, field, input};
use super::*;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use tnengine::components::dialog::DialogButtonProps;

use objectwatch::{
    model::{Protocol, ServerSettings},
    storage::UnknownHost,
};

impl Workspace {
    pub(super) fn is_current(&self, profile: Option<&Profile>) -> bool {
        profile.is_none_or(|p| {
            self.remotes
                .get(&p.id)
                .is_some_and(|c| std::ptr::eq(p, c.profile()))
        })
    }

    pub(super) fn connection_side(&self) -> usize {
        if self.panes[1].location.is_none() && self.panes[1].editor.is_none() {
            1
        } else {
            self.active
        }
    }

    pub(super) fn connection(
        &mut self,
        edit: Option<Profile>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.profile_form(
            edit.unwrap_or_default(),
            self.connection_side(),
            None,
            w,
            cx,
        )
    }

    fn profile_form(
        &mut self,
        original: Profile,
        side: usize,
        target: Option<(String, String)>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let colors = tokens(cx).colors;
        let editing = !original.id.is_empty();
        let form = Rc::new(form::Form::new(original, w, cx));
        let weak = cx.weak_entity();
        w.open_alert_dialog(cx, move |d, w, cx| {
            let form = form.clone();
            let original = &form.original;
            let weak = weak.clone();
            let target = target.clone();
            let msg = form.error.borrow().clone();
            let verifying = form.verifying();
            let available = if msg.is_empty() { 218. } else { 290. };
            let body = form
                .body(cx)
                .max_h(w.viewport_size().height - px(available));
            d.confirm()
                .width(px(554.))
                .title(
                    text(if verifying {
                        tr(cx, "ow-verify").to_string()
                    } else if original.ask_for_keys && !original.name.is_empty() {
                        format!("{} · {}", tr(cx, "ow-connect"), original.name)
                    } else if editing {
                        tr(cx, "ow-edit-server").to_string()
                    } else {
                        tr(cx, "ow-add").to_string()
                    })
                    .text_ellipsis_middle(),
                )
                .child(body)
                .when(!msg.is_empty(), |el| {
                    let feedback = div()
                        .id("connection-error")
                        .mt_2()
                        .overflow_y_scroll()
                        .max_h(px(64.));
                    el.child(
                        feedback
                            .text_size(px(13.))
                            .text_color(colors.danger)
                            .child(msg),
                    )
                })
                .when(editing && !verifying, |el| {
                    let profile = original.clone();
                    let weak = weak.clone();
                    el.child(
                        h_flex().pt_2().child(
                            Button::new("remove-profile")
                                .ghost()
                                .text_color(colors.danger)
                                .small()
                                .disabled(form.pending.get())
                                .label(tr(cx, "ow-forget"))
                                .on_click(move |_, w, cx| {
                                    w.close_dialog(cx);
                                    let _ = weak.update(cx, |s, cx| {
                                        s.remove_profile(profile.clone(), w, cx)
                                    });
                                }),
                        ),
                    )
                })
                .button_props(DialogButtonProps::default().ok_text(if form.pending.get() {
                    tr(cx, "ow-checking")
                } else if verifying {
                    tr(cx, "ow-trust")
                } else {
                    tr(cx, "ow-connect")
                }))
                .on_ok(move |_, w, cx| {
                    if form.pending.get() {
                        return false;
                    }
                    let result = weak.update(cx, |s, cx| {
                        s.submit_profile(&form, side, target.clone(), w, cx)
                    });
                    if let Ok(Err(e)) = result {
                        *form.error.borrow_mut() = error_message(&e);
                        w.refresh();
                    }
                    false
                })
        });
    }

    fn submit_profile(
        &self,
        form: &Rc<form::Form>,
        side: usize,
        target: Option<(String, String)>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let (profile, keys) = form.read(cx)?;
        self.check_idle(&profile.id)?;
        ensure!(
            !self
                .settings
                .profiles
                .iter()
                .any(|p| p.id != profile.id && p.name.eq_ignore_ascii_case(&profile.name)),
            "This connection name is already in use"
        );
        let save_keys = if profile.stored_key {
            keys.as_ref().map(serde_json::to_vec).transpose()?
        } else {
            None
        };
        let connection = Self::prepare_remote(profile, keys, cx);
        form.pending.set(true);
        form.error.borrow_mut().clear();
        w.refresh();
        let feedback = Rc::downgrade(form);
        let task = tokio::spawn(async move {
            let remote = connection.await?;
            remote.probe().await?;
            Ok::<_, anyhow::Error>(remote)
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await.unwrap_or_else(|e| Err(e.into()));
            let Some(form) = feedback.upgrade() else {
                return;
            };
            let _ = this.update_in(cx, |s, w, cx| {
                form.pending.set(false);
                match result {
                    Ok(remote) => {
                        w.close_dialog(cx);
                        s.store_profile(remote, save_keys, side, target, cx);
                    }
                    Err(e) => {
                        form.failed(e);
                        w.refresh();
                    }
                }
            });
        })
        .detach();
        Ok(())
    }

    pub(super) fn open_profile(
        &mut self,
        p: Profile,
        side: usize,
        target: Option<(String, String)>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(remote) = self.remotes.get(&p.id) {
            match remote.location(target) {
                Ok(loc) => self.navigate(side, loc, cx),
                Err(err) => self.error(err, cx),
            }
        } else if p.ask_for_keys {
            self.profile_form(p, side, target, w, cx)
        } else {
            self.panes[side].connecting += 1;
            let ticket = self.panes[side].connecting;
            self.notice = Some((format!("Connecting to {}…", p.name), false));
            cx.notify();
            self.task(
                Self::prepare_remote(p, None, cx),
                move |s, result, cx| {
                    if s.panes[side].connecting != ticket {
                        return;
                    }
                    match result {
                        Ok(remote) => s.show_remote(remote, side, target, cx),
                        Err(err) => s.error(err, cx),
                    }
                },
                cx,
            );
        }
    }

    pub(super) fn show_remote(
        &mut self,
        remote: Connection,
        side: usize,
        target: Option<(String, String)>,
        cx: &mut Context<Self>,
    ) {
        let profile = remote.profile();
        if !self.settings.profiles.contains(profile) {
            return self.warn("Connection changed. Open the location again", cx);
        }
        let id = profile.id.clone();
        let loc = match self
            .remotes
            .entry(id.clone())
            .or_insert(remote)
            .location(target)
        {
            Ok(loc) => loc,
            Err(e) => return self.error(e, cx),
        };
        if let Location::S3(_, bucket, _) = &loc
            && !bucket.is_empty()
        {
            self.buckets
                .entry(id)
                .or_insert_with(|| vec![bucket.clone()]);
        }
        self.notice = None;
        self.navigate(side, loc, cx);
    }
}
