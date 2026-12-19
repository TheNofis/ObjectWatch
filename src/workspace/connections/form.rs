use super::*;
use gpui_component::{
    input::InputState,
    radio::{Radio, RadioGroup},
    scroll::ScrollableElement,
};

type Field = Entity<InputState>;

pub(super) struct Form {
    pub original: Profile,
    pub pending: Cell<bool>,
    pub error: RefCell<String>,
    challenge: RefCell<Option<UnknownHost>>,
    verified: Rc<Cell<bool>>,
    protocol: Cell<usize>,
    implicit: Rc<Cell<bool>>,
    key_auth: Rc<Cell<bool>>,
    remember: Rc<Cell<bool>>,
    path_style: Rc<Cell<bool>>,
    name: Field,
    aws: [Field; 7],
    host: Field,
    port: Field,
    username: Field,
    folder: Field,
    key_file: Field,
    passphrase: Field,
    passwords: [Field; 3],
}

impl Form {
    pub fn new(original: Profile, w: &mut Window, cx: &mut App) -> Self {
        let server = original.server.as_ref();
        let kind = server.map(|s| s.protocol);
        let port = server
            .filter(|s| s.port != s.protocol.port())
            .map(|s| s.port.to_string())
            .unwrap_or_default();
        let key = server.map_or("", |s| s.key_file.as_str());
        let password = if original.stored_key {
            "Keep saved password"
        } else {
            "Password"
        };
        Self {
            pending: Cell::new(false),
            error: RefCell::default(),
            challenge: RefCell::default(),
            verified: Rc::default(),
            protocol: Cell::new(match kind {
                None => 0,
                Some(Protocol::Sftp) => 1,
                Some(Protocol::Ftps | Protocol::ImplicitFtps) => 2,
                Some(Protocol::Ftp) => 3,
            }),
            implicit: Rc::new(Cell::new(kind == Some(Protocol::ImplicitFtps))),
            key_auth: Rc::new(Cell::new(!key.is_empty())),
            remember: Rc::new(Cell::new(original.stored_key || original.id.is_empty())),
            path_style: Rc::new(Cell::new(original.path_style)),
            name: input(&original.name, "Studio", false, w, cx),
            aws: [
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
            ],
            host: input(&original.endpoint, "files.example.com", false, w, cx),
            port: input(&port, "Default", false, w, cx),
            username: input(server.map_or("", |s| &s.username), "Username", false, w, cx),
            folder: input(
                server.map_or("", |s| &s.folder),
                "Home folder",
                false,
                w,
                cx,
            ),
            key_file: input(key, "Absolute path to private key", false, w, cx),
            passphrase: input(
                "",
                if original.stored_key {
                    "Keep saved passphrase"
                } else {
                    "Optional"
                },
                true,
                w,
                cx,
            ),
            // Never reuse a secret typed for an encrypted protocol when switching to plain FTP.
            passwords: std::array::from_fn(|_| input("", password, true, w, cx)),
            original,
        }
    }

    fn kind(&self) -> Option<Protocol> {
        match self.protocol.get() {
            0 => None,
            1 => Some(Protocol::Sftp),
            2 if self.implicit.get() => Some(Protocol::ImplicitFtps),
            2 => Some(Protocol::Ftps),
            _ => Some(Protocol::Ftp),
        }
    }

    pub fn verifying(&self) -> bool {
        self.challenge.borrow().is_some()
    }

    pub fn failed(&self, err: anyhow::Error) {
        *self.challenge.borrow_mut() = err.downcast_ref::<UnknownHost>().cloned();
        self.verified.set(false);
        if !self.verifying() {
            *self.error.borrow_mut() = error_message(&err);
        }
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

    fn protocol_picker(self: &Rc<Self>) -> RadioGroup {
        let locked = !self.original.id.is_empty() || self.pending.get();
        let form = self.clone();
        let selected = self.protocol.get();
        let choices = [
            (I::Cloud, "S3", "Object storage", SUB),
            (I::SquareTerminal, "SFTP", "Over SSH", 0xa7bce1),
            (I::ShieldCheck, "FTPS", "Over TLS", MINT),
            (I::LockOpen, "FTP", "Unencrypted", WARN),
        ];
        let options = choices
            .into_iter()
            .enumerate()
            .map(|(i, (symbol, name, detail, color))| {
                let active = i == selected;
                let icon =
                    icon(symbol)
                        .size(px(19.))
                        .text_color(rgb(if active { AMBER } else { color }));
                Radio::new(name)
                    .accessibility_label(format!("{name}, {detail}"))
                    .flex_1()
                    .min_w_0()
                    .flex_row_reverse()
                    .gap_x_0()
                    .px(px(10.))
                    .py_3()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(LINE))
                    .bg(rgb(PANEL))
                    .when(active, |el| {
                        el.border_color(rgb(AMBER))
                            .bg(rgb(0x393127))
                            .text_color(rgb(AMBER))
                    })
                    .when(locked && !active, |el| el.opacity(0.55))
                    .when(!locked && !active, |el| {
                        el.cursor_pointer().hover(|el| el.bg(rgb(HOVER)))
                    })
                    .child(
                        h_flex()
                            .gap_2()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(icon)
                            .child(name),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .whitespace_nowrap()
                            .text_size(px(12.))
                            .text_color(rgb(SUB))
                            .child(detail),
                    )
            });

        RadioGroup::horizontal("protocol")
            .ml_1()
            .mr_3()
            .mt_2()
            .flex_shrink_0()
            .flex_nowrap()
            .disabled(locked)
            .selected_index(Some(selected))
            .children(options)
            .on_change(move |i, w, _| {
                form.protocol.set(*i);
                form.error.borrow_mut().clear();
                w.refresh();
            })
    }

    pub fn body(self: &Rc<Self>) -> Div {
        v_flex()
            .ml(-px(4.))
            .mr(-px(12.))
            .gap_3()
            .when(!self.verifying(), |el| el.child(self.protocol_picker()))
            .child(
                self.fields()
                    .min_h_0()
                    .pl_1()
                    .pr_3()
                    .overflow_y_scrollbar()
                    .id(("connection-fields", self.protocol.get())),
            )
    }

    fn fields(self: &Rc<Self>) -> Div {
        if let Some(key) = self.challenge.borrow().as_ref() {
            return v_flex().gap_3()
                .child(text(format!("{}:{}", key.host, key.port)).text_ellipsis_middle())
                .child("Compare this SHA-256 fingerprint with the one from your server administrator before connecting.")
                .child(div().text_size(px(14.)).text_color(rgb(INK)).child(key.fingerprint.clone()))
                .child(check("verify-key", "I verified the server fingerprint", &self.verified));
        }
        let mut body = v_flex().gap_3();
        if let Some(protocol) = self.kind() {
            let key = protocol == Protocol::Sftp && self.key_auth.get();
            let port = match protocol {
                Protocol::Sftp => "Port · default 22",
                Protocol::ImplicitFtps => "Port · default 990",
                _ => "Port · default 21",
            };
            body = body
                .when(protocol == Protocol::Ftp, |el| el.child(div().text_size(px(13.)).text_color(rgb(WARN))
                    .child("FTP sends passwords and files in plain text. Use FTPS or SFTP for encryption.")))
                .child(field("Connection name", &self.name))
                .child(
                    h_flex()
                        .gap_3()
                        .child(field("Host", &self.host))
                        .child(div().w(px(130.)).child(field(port, &self.port))),
                )
                .child(
                    h_flex()
                        .gap_3()
                        .child(field("Username", &self.username))
                        .child(field("Starting folder", &self.folder)),
                )
                .when(protocol == Protocol::Sftp, |el| {
                    el.child(check("key-auth", "Use an SSH private key", &self.key_auth))
                })
                .when(
                    matches!(protocol, Protocol::Ftps | Protocol::ImplicitFtps),
                    |el| el.child(check("implicit", "Use implicit TLS", &self.implicit)),
                );
            if key {
                let form = self.clone();
                body = body
                    .child(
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
                    .child(field("Key passphrase", &self.passphrase));
            } else {
                body = body.child(field("Password", &self.passwords[self.protocol.get() - 1]));
            }
            body = body.child(check(
                "remember",
                if key {
                    "Save passphrase in the system keychain"
                } else {
                    "Save password in the system keychain"
                },
                &self.remember,
            ));
            let hint = match protocol {
                Protocol::Ftp => return body,
                Protocol::Sftp => "ObjectWatch checks the SSH host key before signing in.",
                Protocol::Ftps => "Explicit TLS protects the connection and file transfers.",
                Protocol::ImplicitFtps => "TLS starts as soon as the server connects.",
            };
            return body.child(div().text_size(px(13.)).text_color(rgb(SUB)).child(hint));
        }
        let [endpoint, region, bucket, aws_profile, access, secret, token] = &self.aws;
        let hint = if self.remember.get() && self.original.stored_key {
            "Leave the keys blank to reuse the credentials in your keychain."
        } else if self.remember.get() {
            "Leave credentials blank to use the default AWS credentials."
        } else {
            "Keys are used for this session only. The profile stays on this device."
        };
        body.child(
            h_flex()
                .gap_3()
                .child(field("Connection name", &self.name))
                .child(field("Region", region)),
        )
        .child(field("S3 endpoint", endpoint))
        .child(field("Starting bucket", bucket))
        .child(check("path-style", "Use path-style URLs", &self.path_style))
        .child(field(
            "AWS profile · shared credentials, SSO or role",
            aws_profile,
        ))
        .child(
            h_flex()
                .gap_3()
                .child(field("Access key ID", access))
                .child(field("Secret access key", secret)),
        )
        .child(field("Session token", token))
        .child(check(
            "remember",
            "Save access keys in the system keychain",
            &self.remember,
        ))
        .child(div().text_size(px(12.)).text_color(rgb(SUB)).child(hint))
    }

    pub fn read(&self, cx: &App) -> Result<(Profile, Option<Keys>)> {
        let value = |field: &Field| field.read(cx).value().trim().to_owned();
        let original = &self.original;
        let mut profile = Profile {
            id: if original.id.is_empty() {
                uuid::Uuid::new_v4().to_string()
            } else {
                original.id.clone()
            },
            name: value(&self.name),
            ..Default::default()
        };
        let remember = self.remember.get();
        let reuse = remember && original.stored_key;
        let keys = if let Some(protocol) = self.kind() {
            let host = ServerSettings::host(&value(&self.host))?;
            let port = value(&self.port);
            let port = if port.is_empty() {
                protocol.port()
            } else {
                port.parse::<u16>()
                    .context("Enter a port between 1 and 65535")?
            };
            let username = value(&self.username);
            let key = protocol == Protocol::Sftp && self.key_auth.get();
            let (key_file, password) = if key {
                let key_file = value(&self.key_file);
                ensure!(!key_file.is_empty(), "Enter the path to your private key");
                (key_file, &self.passphrase)
            } else {
                (String::new(), &self.passwords[self.protocol.get() - 1])
            };
            let secret = password.read(cx).value().to_string();
            let same_host = original
                .server
                .as_ref()
                .filter(|s| host == original.endpoint && port == s.port && protocol == s.protocol);
            if reuse && secret.is_empty() {
                ensure!(
                    same_host.is_some_and(|s| s.username == username && s.key_file == key_file),
                    "Re-enter the password or passphrase for the new login, or turn off keychain storage"
                );
            }
            ensure!(key || reuse || !secret.is_empty(), "Enter your password");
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
            profile.endpoint = host;
            profile.server = Some(ServerSettings {
                protocol,
                port,
                username,
                folder: value(&self.folder),
                key_file,
                fingerprint,
            });
            (!secret.is_empty()).then_some(Keys {
                access: String::new(),
                secret,
                token: String::new(),
            })
        } else {
            let [endpoint, region, bucket, aws_profile, access, secret, token] =
                self.aws.each_ref().map(value);
            let entered = !access.is_empty() || !secret.is_empty() || !token.is_empty();
            ensure!(
                !entered || (aws_profile.is_empty() && !access.is_empty() && !secret.is_empty()),
                "Use an AWS profile or enter both keys"
            );
            ensure!(
                !reuse || entered || original.endpoint == endpoint,
                "Re-enter keys for the new endpoint"
            );
            ensure!(
                entered
                    || !(original.stored_key || original.ask_for_keys)
                    || reuse
                    || !aws_profile.is_empty(),
                "Enter keys for this session or choose an AWS profile"
            );
            profile.endpoint = endpoint;
            profile.region = region;
            profile.bucket = bucket;
            profile.aws_profile = aws_profile;
            profile.path_style = self.path_style.get();
            entered.then_some(Keys {
                access,
                secret,
                token,
            })
        };
        profile.stored_key = reuse || (remember && keys.is_some());
        profile.ask_for_keys = !remember && keys.is_some();
        if profile.stored_key {
            // Keep the previous credential until the new profile is saved.
            profile.credential_id = if keys.is_some() {
                Some(uuid::Uuid::new_v4().to_string())
            } else {
                original.credential_id.clone()
            };
        }
        profile.validate()?;
        Ok((profile, keys))
    }
}
