use super::*;

impl Form {
    pub(super) fn ftp_fields(&self) -> Div {
        let body = v_flex()
            .gap_3()
            .child(div().text_size(px(13.)).text_color(rgb(WARN)).child(
                "FTP sends passwords and files in plain text. Use FTPS or SFTP for encryption.",
            ));
        let body = self.server_fields(body, "Port · default 21");
        self.password_fields(body, &self.ftp_password)
    }
}
