mod ftp;
mod ftps;
mod picker;
mod s3;
mod server;
mod sftp;

use super::*;
use tnengine::components::input::InputState;

type Field = Entity<InputState>;

fn value(field: &Field, cx: &App) -> String {
    field.read(cx).value().trim().to_owned()
}

pub(super) struct Form {
    pub original: Profile,
    pub pending: Cell<bool>,
    pub error: RefCell<String>,
    challenge: RefCell<Option<UnknownHost>>,
    verified: Rc<Cell<bool>>,
    protocol: Cell<Option<Protocol>>,
    implicit: Rc<Cell<bool>>,
    key_auth: Rc<Cell<bool>>,
    remember: Rc<Cell<bool>>,
    name: Field,
    s3: s3::Fields,
    host: Field,
    port: Field,
    username: Field,
    folder: Field,
    key_file: Field,
    passphrase: Field,
    ftp_password: Field,
    ftps_password: Field,
    sftp_password: Field,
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
            tr(cx, "ow-saved-password")
        } else {
            tr(cx, "ow-password")
        };
        Self {
            pending: Cell::new(false),
            error: RefCell::default(),
            challenge: RefCell::default(),
            verified: Rc::default(),
            protocol: Cell::new(match kind {
                Some(Protocol::ImplicitFtps) => Some(Protocol::Ftps),
                other => other,
            }),
            implicit: Rc::new(Cell::new(kind == Some(Protocol::ImplicitFtps))),
            key_auth: Rc::new(Cell::new(!key.is_empty())),
            remember: Rc::new(Cell::new(original.stored_key || original.id.is_empty())),
            name: input(&original.name, "Studio", false, w, cx),
            s3: s3::Fields::new(&original, w, cx),
            host: input(&original.endpoint, "files.example.com", false, w, cx),
            port: input(&port, tr(cx, "ow-default"), false, w, cx),
            username: input(
                server.map_or("", |s| &s.username),
                tr(cx, "ow-username"),
                false,
                w,
                cx,
            ),
            folder: input(
                server.map_or("", |s| &s.folder),
                tr(cx, "ow-home-folder"),
                false,
                w,
                cx,
            ),
            key_file: input(key, tr(cx, "ow-key-path"), false, w, cx),
            passphrase: input(
                "",
                if original.stored_key {
                    tr(cx, "ow-saved-phrase")
                } else {
                    tr(cx, "ow-optional")
                },
                true,
                w,
                cx,
            ),
            // Never reuse a secret typed for an encrypted protocol when switching to plain FTP.
            ftp_password: input("", password.clone(), true, w, cx),
            ftps_password: input("", password.clone(), true, w, cx),
            sftp_password: input("", password, true, w, cx),
            original,
        }
    }

    fn kind(&self) -> Option<Protocol> {
        match self.protocol.get() {
            Some(Protocol::Ftps) if self.implicit.get() => Some(Protocol::ImplicitFtps),
            other => other,
        }
    }

    fn fields(self: &Rc<Self>, cx: &App) -> Div {
        if let Some(key) = self.challenge.borrow().as_ref() {
            return self.host_key(cx, key);
        }
        match self.kind() {
            None => self.s3_fields(cx),
            Some(Protocol::Sftp) => self.sftp_fields(cx),
            Some(Protocol::Ftp) => self.ftp_fields(cx),
            Some(Protocol::Ftps | Protocol::ImplicitFtps) => self.ftps_fields(cx),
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

    pub fn read(&self, cx: &App) -> Result<(Profile, Option<Keys>)> {
        let original = &self.original;
        let mut profile = Profile {
            id: if original.id.is_empty() {
                uuid::Uuid::new_v4().to_string()
            } else {
                original.id.clone()
            },
            name: value(&self.name, cx),
            ..Default::default()
        };
        let keys = match self.kind() {
            Some(protocol) => self.read_server(&mut profile, protocol, cx)?,
            None => self.read_s3(&mut profile, cx),
        };
        let profile = profile.with_credentials(original, self.remember.get(), keys.as_ref())?;
        Ok((profile, keys))
    }
}
