use super::*;

impl Form {
    pub(super) fn ftps_fields(&self, colors: Colors) -> Div {
        let (port, hint) = if self.implicit.get() {
            (
                "Port · default 990",
                "TLS starts as soon as the server connects.",
            )
        } else {
            (
                "Port · default 21",
                "Explicit TLS protects the connection and file transfers.",
            )
        };
        let body = self.server_fields(v_flex().gap_3(), port).child(check(
            "implicit",
            "Use implicit TLS",
            &self.implicit,
        ));
        self.password_fields(body, &self.ftps_password).child(
            div()
                .text_size(px(13.))
                .text_color(colors.muted)
                .child(hint),
        )
    }
}
