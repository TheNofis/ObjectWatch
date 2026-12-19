use super::dialogs::{check, field, input};
use super::*;
use gpui_component::dialog::DialogButtonProps;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use crate::{
    files::{FileServer, UnknownHost},
    profile::{Protocol, ServerSettings, server_folder},
};
mod form;

#[derive(Clone)]
pub(super) enum Connection {
    S3(Arc<Remote>),
    Files(Arc<FileServer>),
}

impl Connection {
    pub(super) fn profile(&self) -> &Profile {
        match self {
            Self::S3(r) => &r.profile,
            Self::Files(r) => &r.profile,
        }
    }

    pub(super) fn location(&self, target: Option<(String, String)>) -> Result<Location> {
        Ok(match self {
            Self::S3(r) => {
                let (bucket, prefix) =
                    target.unwrap_or_else(|| (r.profile.bucket.clone(), String::new()));
                Location::S3(r.clone(), bucket, prefix)
            }
            Self::Files(r) => {
                let path = match target {
                    None => r.start.clone(),
                    Some((bucket, path)) => {
                        ensure!(bucket.is_empty(), "This bookmark requires S3");
                        server_folder(&path)?
                    }
                };
                Location::Files(r.clone(), path)
            }
        })
    }

    async fn probe(&self) -> Result<()> {
        match self {
            Self::Files(r) => {
                r.list(&r.start).await?;
            }
            Self::S3(r) if r.profile.bucket.is_empty() => {
                r.client
                    .list_buckets()
                    .max_buckets(1)
                    .send()
                    .await
                    .context("Cannot list buckets. Try a starting bucket")?;
            }
            Self::S3(r) => {
                r.client
                    .list_objects_v2()
                    .bucket(&r.profile.bucket)
                    .max_keys(1)
                    .send()
                    .await
                    .context("Cannot list the starting bucket")?;
            }
        }
        Ok(())
    }
}

impl Location {
    pub(super) fn profile_id(&self) -> Option<&str> {
        match self {
            Self::Local(_) => None,
            Self::Files(r, _) => Some(&r.profile.id),
            Self::S3(r, ..) => Some(&r.profile.id),
        }
    }
}

impl Workspace {
    pub(super) fn is_current(&self, loc: &Location) -> bool {
        let Some(id) = loc.profile_id() else {
            return true;
        };
        match (loc, self.remotes.get(id)) {
            (Location::S3(r, ..), Some(Connection::S3(c))) => Arc::ptr_eq(r, c),
            (Location::Files(r, _), Some(Connection::Files(c))) => Arc::ptr_eq(r, c),
            _ => false,
        }
    }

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
        let form = Rc::new(form::Form::new(original, w, cx));
        let weak = cx.weak_entity();
        w.open_alert_dialog(cx, move |d, w, _| {
            let form = form.clone();
            let original = &form.original;
            let weak = weak.clone();
            let target = target.clone();
            let msg = form.error.borrow().clone();
            let verifying = form.verifying();
            let available = if msg.is_empty() { 218. } else { 290. };
            let body = v_flex()
                .id("connection-fields")
                .overflow_y_scroll()
                .max_h(w.viewport_size().height - px(available))
                .child(form.body());
            d.confirm()
                .width(px(554.))
                .title(
                    text(if verifying {
                        "Verify SSH host key".to_string()
                    } else if original.ask_for_keys && !original.name.is_empty() {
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
                .when_some(edit.filter(|_| !verifying), |el, i| {
                    let weak = weak.clone();
                    el.child(
                        h_flex().pt_2().child(
                            Button::new("remove-profile")
                                .ghost()
                                .text_color(rgb(WARN))
                                .small()
                                .disabled(form.pending.get())
                                .label("Remove connection…")
                                .on_click(move |_, w, cx| {
                                    w.close_dialog(cx);
                                    let _ = weak.update(cx, |s, cx| s.remove_profile(i, w, cx));
                                }),
                        ),
                    )
                })
                .button_props(DialogButtonProps::default().ok_text(if form.pending.get() {
                    "Checking…"
                } else if verifying {
                    "Trust & connect"
                } else {
                    "Connect"
                }))
                .on_ok(move |_, w, cx| {
                    if form.pending.get() {
                        return false;
                    }
                    let result = weak.update(cx, |s, cx| -> Result<()> {
                        let (profile, keys) = form.read(cx)?;
                        s.check_idle(&profile.id)?;
                        ensure!(
                            !s.settings.profiles.iter().any(|p| p.id != profile.id
                                && p.name.eq_ignore_ascii_case(&profile.name)),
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
                        let feedback = Rc::downgrade(&form);
                        let target = target.clone();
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
                    });
                    if let Ok(Err(e)) = result {
                        *form.error.borrow_mut() = error_message(&e);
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
        let keep = |l: &Location| l.profile_id() != Some(id);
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
        remote: Connection,
        keys: Option<Vec<u8>>,
        side: usize,
        target: Option<(String, String)>,
        cx: &mut Context<Self>,
    ) {
        let staged = keys.is_some();
        let write = keys
            .map(|bytes| cx.write_credentials(&remote.profile().key_id(), "ObjectWatch", &bytes));
        cx.spawn(async move |this, cx| {
            if let Some(write) = write
                && let Err(e) = write.await
            {
                let _ = this.update(cx, |s, cx| {
                    let msg = "Turn off keychain storage to connect for this session.";
                    s.warn(format!("Keychain unavailable: {e}. {msg}"), cx)
                });
                return;
            }
            let _ = this.update(cx, |s, cx| {
                let p = remote.profile();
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
    ) -> impl Future<Output = Result<Connection>> + Send + use<> {
        let read = (p.stored_key && keys.is_none()).then(|| cx.read_credentials(&p.key_id()));
        async move {
            let keys = if let Some(read) = read {
                let (_, bytes) = read.await?.context(
                    "No credentials in the keychain. Edit the connection to sign in again.",
                )?;
                Some(serde_json::from_slice(&bytes)?)
            } else {
                keys
            };
            if p.server.is_some() {
                let password = keys.map(|k| k.secret).unwrap_or_default();
                Ok(Connection::Files(FileServer::connect(p, password).await?))
            } else {
                let client = p.connect(keys).await?;
                Ok(Connection::S3(Arc::new(Remote { client, profile: p })))
            }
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
            match remote.location(target) {
                Ok(loc) => self.navigate(side, loc, cx),
                Err(err) => self.error(err, cx),
            }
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
