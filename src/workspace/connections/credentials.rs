use super::*;

impl Workspace {
    pub(super) fn check_idle(&self, id: &str) -> Result<()> {
        ensure!(!self.transfers.closing(), "ObjectWatch is quitting");
        ensure!(
            self.credential_writes == 0 && !self.writes.values().any(|p| p.as_deref() == Some(id)),
            "Wait for pending changes to finish before changing this connection"
        );
        ensure!(
            !self.transfers.using_profile(id),
            "Finish or cancel this connection’s transfers before changing it"
        );
        ensure!(
            !self.panes.iter().flat_map(|tabs| &tabs.pages).any(|p| {
                p.editor
                    .as_ref()
                    .is_some_and(|doc| doc.location.profile_id() == Some(id))
            }),
            "Close this connection’s editor tabs before changing it"
        );
        Ok(())
    }

    pub(super) fn remove_profile(&self, p: Profile, w: &mut Window, cx: &mut Context<Self>) {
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
        self.dialog = None;
        if let Some(task) = &self.comparing {
            task.abort();
        }
        self.transfers.forget_profile(id);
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

    fn forget_key(&mut self, id: String, cx: &mut Context<Self>) {
        self.credential_writes += 1;
        let task = cx.delete_credentials(&id);
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                s.credential_writes -= 1;
                if let Err(e) = result {
                    s.warn(format!("Could not remove keychain entry: {e}"), cx)
                }
            });
        })
        .detach();
    }

    pub(super) fn store_profile(
        &mut self,
        remote: Connection,
        keys: Option<Vec<u8>>,
        side: usize,
        target: Option<(String, String)>,
        cx: &mut Context<Self>,
    ) {
        if let Err(e) = self.check_idle(&remote.profile().id) {
            return self.error(e, cx);
        }
        self.credential_writes += 1;
        let staged = keys.is_some();
        let write = keys
            .map(|bytes| cx.write_credentials(&remote.profile().key_id(), "ObjectWatch", &bytes));
        cx.spawn(async move |this, cx| {
            let result = match write {
                Some(write) => write.await,
                None => Ok(()),
            };
            let _ = this.update(cx, |s, cx| {
                s.credential_writes -= 1;
                if let Err(e) = result {
                    let msg = "Turn off keychain storage to connect for this session.";
                    return s.warn(format!("Keychain unavailable: {e}. {msg}"), cx);
                }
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

    pub(in crate::workspace) fn prepare_remote(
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
            Connection::connect(p, keys).await
        }
    }
}
