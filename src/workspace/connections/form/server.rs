use super::*;

impl Form {
    pub(super) fn server_fields(&self, body: Div, port: &'static str) -> Div {
        body.child(field("Connection name", &self.name))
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
    }

    pub(super) fn password_fields(&self, body: Div, password: &Field) -> Div {
        body.child(field("Password", password)).child(check(
            "remember",
            "Save password in the system keychain",
            &self.remember,
        ))
    }

    pub(super) fn read_server(
        &self,
        profile: &mut Profile,
        protocol: Protocol,
        cx: &App,
    ) -> Result<Option<Keys>> {
        let host = ServerSettings::host(&value(&self.host, cx))?;
        let port = value(&self.port, cx);
        let port = if port.is_empty() {
            protocol.port()
        } else {
            port.parse::<u16>()
                .context("Enter a port between 1 and 65535")?
        };
        let username = value(&self.username, cx);
        let (key_file, password) = match protocol {
            Protocol::Ftp => (String::new(), &self.ftp_password),
            Protocol::Ftps | Protocol::ImplicitFtps => (String::new(), &self.ftps_password),
            Protocol::Sftp => self.sftp_login(cx)?,
        };
        let secret = password.read(cx).value().to_string();
        let fingerprint = self.fingerprint(protocol, &host, port)?;
        profile.endpoint = host;
        profile.server = Some(ServerSettings {
            protocol,
            port,
            username,
            folder: value(&self.folder, cx),
            key_file,
            fingerprint,
        });
        Ok((!secret.is_empty()).then(|| Keys::password(secret)))
    }
}
