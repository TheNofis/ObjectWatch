use super::*;

impl Form {
    pub(super) fn ftp_fields(&self, cx: &App) -> Div {
        let body = v_flex().gap_3().child(
            div()
                .text_size(px(13.))
                .text_color(tokens(cx).colors.danger)
                .child(tr(cx, "ow-ftp-warning")),
        );
        let body = self.server_fields(cx, body, tr(cx, "ow-port21"));
        self.password_fields(cx, body, &self.ftp_password)
    }
}
