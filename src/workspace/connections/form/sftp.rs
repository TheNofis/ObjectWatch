use super::*;

impl Form {
    pub(super) fn host_key(&self, colors: Colors, key: &UnknownHost) -> Div {
        let hint = "Compare this SHA-256 fingerprint with the one from your server administrator before connecting.";
        v_flex()
            .gap_3()
            .child(text(format!("{}:{}", key.host, key.port)).text_ellipsis_middle())
            .child(hint)
            .child(
                div()
                    .text_size(px(14.))
                    .text_color(colors.text)
                    .child(key.fingerprint.clone()),
            )
            .child(check(
                "verify-key",
                "I verified the server fingerprint",
                &self.verified,
            ))
    }

    pub(super) fn sftp_fields(self: &Rc<Self>, colors: Colors) -> Div {
        let body = self
            .server_fields(v_flex().gap_3(), "Port · default 22")
            .child(check("key-auth", "Use an SSH private key", &self.key_auth));
        let body = if self.key_auth.get() {
            let form = self.clone();
            body.child(
                h_flex()
                    .gap_2()
                    .items_end()
                    .child(field("Private key file", &self.key_file))
                    .child(
                        Button::new("pick-key")
                            .label("Browse…")
                            .disabled(self.pending.get())
                            .on_click(move |_, w, cx| form.pick_key(w, cx)),
                    ),
            )
            .child(field("Key passphrase", &self.passphrase))
            .child(check(
                "remember",
                "Save passphrase in the system keychain",
                &self.remember,
            ))
        } else {
            self.password_fields(body, &self.sftp_password)
        };
        body.child(
            div()
                .text_size(px(13.))
                .text_color(colors.muted)
                .child("ObjectWatch checks the SSH host key before signing in."),
        )
    }

    pub(super) fn sftp_login(&self, cx: &App) -> Result<(String, &Field)> {
        if !self.key_auth.get() {
            return Ok((String::new(), &self.sftp_password));
        }
        let key_file = value(&self.key_file, cx);
        ensure!(!key_file.is_empty(), "Enter the path to your private key");
        Ok((key_file, &self.passphrase))
    }

    pub(super) fn fingerprint(&self, protocol: Protocol, host: &str, port: u16) -> Result<String> {
        let original = &self.original;
        let same_host = original
            .server
            .as_ref()
            .filter(|s| host == original.endpoint && port == s.port && protocol == s.protocol);
        let mut fingerprint = same_host.map(|s| s.fingerprint.clone()).unwrap_or_default();
        if let Some(challenge) = self.challenge.borrow().as_ref() {
            ensure!(
                self.verified.get(),
                "Verify the SSH fingerprint before connecting"
            );
            ensure!(
                protocol == Protocol::Sftp && challenge.host == host && challenge.port == port,
                "Server changed. Check the connection again"
            );
            fingerprint.clone_from(&challenge.fingerprint);
        }
        Ok(fingerprint)
    }

    fn pick_key(self: &Rc<Self>, w: &Window, cx: &mut App) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose private key".into()),
        });
        let weak = Rc::downgrade(self);
        w.spawn(cx, async move |cx| {
            let result = prompt.await.unwrap_or_else(|e| Err(e.into()));
            let Some(form) = weak.upgrade() else { return };
            let _ = cx.update(|w, cx| {
                match result {
                    Ok(Some(paths)) => {
                        if let Some(path) = paths.first() {
                            if let Some(path) = path.to_str() {
                                form.key_file
                                    .update(cx, |f, cx| f.set_value(path.to_string(), w, cx));
                                form.error.borrow_mut().clear();
                            } else {
                                *form.error.borrow_mut() = "Choose a key with a UTF-8 path".into();
                            }
                        }
                    }
                    Ok(None) => (),
                    Err(e) => *form.error.borrow_mut() = error_message(&e),
                }
                w.refresh();
            });
        })
        .detach();
    }
}
