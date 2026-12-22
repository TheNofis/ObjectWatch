use super::*;

impl Form {
    pub(super) fn ftps_fields(&self, cx: &App) -> Div {
        let (port, hint) = if self.implicit.get() {
            (tr(cx, "ow-port990"), tr(cx, "ow-tls-start"))
        } else {
            (tr(cx, "ow-port21"), tr(cx, "ow-tls-explicit"))
        };
        let body = self.server_fields(cx, v_flex().gap_3(), port).child(check(
            "implicit",
            tr(cx, "ow-implicit"),
            &self.implicit,
        ));
        self.password_fields(cx, body, &self.ftps_password).child(
            div()
                .text_size(px(13.))
                .text_color(tokens(cx).colors.muted)
                .child(hint),
        )
    }
}
