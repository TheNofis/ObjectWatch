use super::dialogs::{check, field, input};
use super::*;
use gpui_component::dialog::DialogButtonProps;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

impl Workspace {
    pub(super) fn connection(
        &mut self,
        edit: Option<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let side = if self.panes[1].location.is_none() {
            1
        } else {
            self.active
        };
        self.profile_form(edit, side, None, w, cx)
    }

    fn profile_form(
        &mut self,
        edit: Option<usize>,
        side: usize,
        target: Option<(String, String)>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let original = edit
            .map(|i| self.settings.profiles[i].clone())
            .unwrap_or_default();
        let fields = [
            input(&original.name, "Studio", false, w, cx),
            input(
                &original.endpoint,
                "Leave blank for Amazon S3",
                false,
                w,
                cx,
            ),
            input(&original.region, "AWS default", false, w, cx),
            input(&original.bucket, "List all buckets", false, w, cx),
            input(
                &original.aws_profile,
                "Default credential chain",
                false,
                w,
                cx,
            ),
            input(
                "",
                if original.stored_key {
                    "Keep saved keys"
                } else {
                    "Access key ID"
                },
                false,
                w,
                cx,
            ),
            input("", "Secret access key", true, w, cx),
            input("", "Optional temporary token", true, w, cx),
        ];
        let weak = cx.weak_entity();
        let path_style = Rc::new(Cell::new(original.path_style));
        let remember = Rc::new(Cell::new(original.stored_key || edit.is_none()));
        let error = Rc::new(RefCell::new(String::new()));
        let pending = Rc::new(Cell::new(false));
        w.open_alert_dialog(cx, move |d, w, _| {
            let fields = fields.clone();
            let weak = weak.clone();
            let path_style = path_style.clone();
            let remember = remember.clone();
            let original = original.clone();
            let error = error.clone();
            let target = target.clone();
            let pending = pending.clone();
            let msg = error.borrow().clone();
            let available = if msg.is_empty() { 218. } else { 290. };
            let hint = if remember.get() && original.stored_key {
                "Leave the keys blank to reuse the credentials in your keychain."
            } else if remember.get() {
                "Leave credentials blank to use the default AWS credentials."
            } else {
                "Keys are used for this session only. The profile stays on this device."
            };
            let body = v_flex()
                .id("connection-fields")
                .overflow_y_scroll()
                .gap_3()
                .max_h(w.viewport_size().height - px(available))
                .child(
                    h_flex()
                        .gap_3()
                        .child(field("Connection name", &fields[0]))
                        .child(field("Region", &fields[2])),
                )
                .child(field("S3 endpoint", &fields[1]))
                .child(field("Starting bucket", &fields[3]))
                .child(check("path-style", "Use path-style URLs", &path_style))
                .child(field(
                    "AWS profile · shared credentials, SSO or role",
                    &fields[4],
                ))
                .child(
                    h_flex()
                        .gap_3()
                        .child(field("Access key ID", &fields[5]))
                        .child(field("Secret access key", &fields[6])),
                )
                .child(field("Session token", &fields[7]))
                .child(check(
                    "remember",
                    "Save access keys in the system keychain",
                    &remember,
                ))
                .child(div().text_size(px(12.)).text_color(rgb(SUB)).child(hint));
            d.confirm()
                .width(px(554.))
                .title(
                    text(if original.ask_for_keys && !original.name.is_empty() {
                        format!("Connect to {}", original.name)
                    } else if edit.is_some() {
                        "Edit connection".to_string()
                    } else {
                        "Add connection".to_string()
                    })
                    .text_ellipsis_middle(),
                )
                .child(body)
                .when(!msg.is_empty(), |el| {
                    let feedback = div()
                        .id("connection-error")
                        .overflow_y_scroll()
                        .max_h(px(64.));
                    el.child(feedback.text_size(px(13.)).text_color(rgb(WARN)).child(msg))
                })
                .when_some(edit, |el, i| {
                    let weak = weak.clone();
                    el.child(
                        h_flex().pt_2().child(
                            Button::new("remove-profile")
                                .ghost()
                                .text_color(rgb(WARN))
                                .small()
                                .disabled(pending.get())
                                .label("Remove connection…")
                                .on_click(move |_, w, cx| {
                                    w.close_dialog(cx);
                                    let _ = weak.update(cx, |s, cx| s.remove_profile(i, w, cx));
                                }),
                        ),
                    )
                })
                .button_props(DialogButtonProps::default().ok_text(if pending.get() {
                    "Checking…"
                } else {
                    "Connect"
                }))
                .on_ok(move |_, w, cx| {
                    if pending.get() {
                        return false;
                    }
                    let [
                        name,
                        endpoint,
                        region,
                        bucket,
                        aws_profile,
                        access,
                        secret,
                        token,
                    ] = fields
                        .each_ref()
                        .map(|f| f.read(cx).value().trim().to_owned());
                    let has_keys = !access.is_empty() || !secret.is_empty() || !token.is_empty();
                    let profile = Profile {
                        id: if original.id.is_empty() {
                            uuid::Uuid::new_v4().to_string()
                        } else {
                            original.id.clone()
                        },
                        name,
                        server: None,
                        endpoint,
                        region,
                        bucket,
                        aws_profile,
                        path_style: path_style.get(),
                        stored_key: remember.get() && (has_keys || original.stored_key),
                        ask_for_keys: has_keys && !remember.get(),
                        // Keep the old credential intact until settings have been committed.
                        credential_id: if remember.get() && has_keys {
                            Some(uuid::Uuid::new_v4().to_string())
                        } else if remember.get() {
                            original.credential_id.clone()
                        } else {
                            None
                        },
                    };
                    let result = weak.update(cx, |s, cx| -> Result<()> {
                        profile.validate()?;
                        s.check_idle(&profile.id)?;
                        ensure!(
                            !s.settings.profiles.iter().any(|p| p.id != profile.id
                                && p.name.eq_ignore_ascii_case(&profile.name)),
                            "This connection name is already in use"
                        );
                        ensure!(
                            !has_keys
                                || (profile.aws_profile.is_empty()
                                    && !access.is_empty()
                                    && !secret.is_empty()),
                            "Use an AWS profile or enter both keys"
                        );
                        ensure!(
                            !profile.stored_key
                                || has_keys
                                || original.endpoint == profile.endpoint,
                            "Re-enter keys for the new endpoint"
                        );
                        ensure!(
                            has_keys
                                || !(original.stored_key || original.ask_for_keys)
                                || profile.stored_key
                                || !profile.aws_profile.is_empty(),
                            "Enter keys for this session or choose an AWS profile"
                        );
                        let keys = has_keys.then_some(Keys {
                            access,
                            secret,
                            token,
                        });
                        let save_keys = if profile.stored_key {
                            keys.as_ref().map(serde_json::to_vec).transpose()?
                        } else {
                            None
                        };
                        let connection = Self::prepare_remote(profile, keys, cx);
                        pending.set(true);
                        error.borrow_mut().clear();
                        w.refresh();
                        let checking = pending.clone();
                        let feedback = Rc::downgrade(&error);
                        let target = target.clone();
                        let task = tokio::spawn(async move {
                            let remote = connection.await?;
                            let bucket = &remote.profile.bucket;
                            if bucket.is_empty() {
                                remote
                                    .client
                                    .list_buckets()
                                    .max_buckets(1)
                                    .send()
                                    .await
                                    .context("Cannot list buckets. Try a starting bucket")?;
                            } else {
                                remote
                                    .client
                                    .list_objects_v2()
                                    .bucket(bucket)
                                    .max_keys(1)
                                    .send()
                                    .await
                                    .context("Cannot list the starting bucket")?;
                            }
                            Ok::<_, anyhow::Error>(remote)
                        });
                        cx.spawn_in(w, async move |this, cx| {
                            let result = task.await.unwrap_or_else(|e| Err(e.into()));
                            let Some(error) = feedback.upgrade() else {
                                return;
                            };
                            let _ = this.update_in(cx, |s, w, cx| {
                                checking.set(false);
                                match result {
                                    Ok(remote) => {
                                        w.close_dialog(cx);
                                        s.store_profile(remote, save_keys, side, target, cx);
                                    }
                                    Err(e) => {
                                        *error.borrow_mut() = error_message(&e);
                                        w.refresh();
                                    }
                                }
                            });
                        })
                        .detach();
                        Ok(())
                    });
                    if let Ok(Err(e)) = result {
                        *error.borrow_mut() = error_message(&e);
                        w.refresh();
                        return false;
                    }
                    false
                })
        });
    }

    fn check_idle(&self, id: &str) -> Result<()> {
        ensure!(
            !self.jobs.iter().any(|job| job.active() && job.uses(id)),
            "Finish or cancel this connection’s transfers before changing it"
        );
        Ok(())
    }

    fn remove_profile(&self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        let p = self.settings.profiles[i].clone();
        Self::confirm(
            "Remove connection?",
            (
                "This removes saved credentials, transfer history, bookmarks and sync pairs. Remote objects stay in place.",
                p.name.clone(),
            ),
            "Remove",
            true,
            w,
            cx,
            move |s, _, cx| {
                if let Err(e) = s.check_idle(&p.id) {
                    return s.error(e, cx);
                }
                let mut next = s.settings.clone();
                next.forget_profile(&p.id);
                if s.save(next, cx) {
                    s.disconnect(&p.id, cx);
                    if p.stored_key {
                        s.forget_key(p.key_id(), cx);
                    }
                }
            },
        );
    }

    fn disconnect(&mut self, id: &str, cx: &mut Context<Self>) {
        self.jobs.retain(|job| !job.uses(id));
        self.pump(cx);
        self.remotes.remove(id);
        self.buckets.remove(id);
        let keep = |l: &Location| !matches!(l,Location::S3(r,..) if r.profile.id==id);
        self.recent.retain(keep);
        for tabs in &mut self.panes {
            tabs.connecting += 1;
            for pane in &mut tabs.pages {
                pane.back.retain(keep);
                if pane.location.as_ref().is_some_and(|l| !keep(l)) {
                    *pane = Pane::default();
                }
            }
        }
    }

    fn forget_key(&self, id: String, cx: &mut Context<Self>) {
        let task = cx.delete_credentials(&id);
        cx.spawn(async move |this, cx| {
            if let Err(e) = task.await {
                let _ = this.update(cx, |s, cx| {
                    s.warn(format!("Could not remove keychain entry: {e}"), cx)
                });
            }
        })
        .detach();
    }

    fn store_profile(
        &mut self,
        remote: Arc<Remote>,
        keys: Option<Vec<u8>>,
        side: usize,
        target: Option<(String, String)>,
        cx: &mut Context<Self>,
    ) {
        let staged = keys.is_some();
        let write = keys.map(|bytes| cx.write_credentials(&remote.profile.key_id(), "s3", &bytes));
        cx.spawn(async move |this, cx| {
            if let Some(write) = write
                && let Err(e) = write.await
            {
                let _ = this.update(cx, |s, cx| {
                    let msg = "Uncheck Save access keys to connect for this session.";
                    s.warn(format!("Keychain unavailable: {e}. {msg}"), cx)
                });
                return;
            }
            let _ = this.update(cx, |s, cx| {
                let p = &remote.profile;
                let mut next = s.settings.clone();
                let mut old_key = None;
                if let Some(prev) = next.profiles.iter_mut().find(|old| old.id == p.id) {
                    if prev.stored_key && (!p.stored_key || prev.key_id() != p.key_id()) {
                        old_key = Some(prev.key_id());
                    }
                    *prev = p.clone();
                } else {
                    next.profiles.push(p.clone());
                }
                let idle = s.check_idle(&p.id);
                if idle.is_ok() && s.save(next, cx) {
                    if let Some(key) = old_key {
                        s.forget_key(key, cx)
                    }
                    s.disconnect(&p.id, cx);
                    s.show_remote(remote, side, target, cx);
                } else {
                    if let Err(e) = idle {
                        s.error(e, cx);
                    }
                    if staged {
                        s.forget_key(p.key_id(), cx);
                    }
                }
            });
        })
        .detach()
    }

    pub(super) fn prepare_remote(
        p: Profile,
        keys: Option<Keys>,
        cx: &App,
    ) -> impl Future<Output = Result<Arc<Remote>>> + Send + use<> {
        let read = (p.stored_key && keys.is_none()).then(|| cx.read_credentials(&p.key_id()));
        async move {
            let keys = if let Some(read) = read {
                let (_, bytes) = read
                    .await?
                    .context("No keys in the keychain. Edit the connection to add keys.")?;
                Some(serde_json::from_slice(&bytes)?)
            } else {
                keys
            };
            let client = p.connect(keys).await?;
            Ok(Arc::new(Remote { client, profile: p }))
        }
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
            let (bucket, prefix) = target.unwrap_or((p.bucket, String::new()));
            self.navigate(side, Location::S3(remote.clone(), bucket, prefix), cx);
        } else if p.ask_for_keys {
            let i = self.settings.profiles.iter().position(|v| v.id == p.id);
            self.profile_form(i, side, target, w, cx)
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
            )
        }
    }

    pub(super) fn show_remote(
        &mut self,
        remote: Arc<Remote>,
        side: usize,
        target: Option<(String, String)>,
        cx: &mut Context<Self>,
    ) {
        let profile = &remote.profile;
        if !self.settings.profiles.contains(profile) {
            return self.warn("Connection changed. Open the location again", cx);
        }
        let (bucket, prefix) = target.unwrap_or_else(|| (profile.bucket.clone(), String::new()));
        if !bucket.is_empty() {
            self.buckets
                .insert(profile.id.clone(), vec![bucket.clone()]);
        }
        let remote = self
            .remotes
            .entry(profile.id.clone())
            .or_insert(remote)
            .clone();
        self.notice = None;
        self.navigate(side, Location::S3(remote, bucket, prefix), cx);
    }
}
