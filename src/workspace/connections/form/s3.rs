use super::*;

pub(super) struct Fields {
    endpoint: Field,
    region: Field,
    bucket: Field,
    aws_profile: Field,
    access: Field,
    secret: Field,
    token: Field,
    path_style: Rc<Cell<bool>>,
}

impl Fields {
    pub(super) fn new(original: &Profile, w: &mut Window, cx: &mut App) -> Self {
        Self {
            endpoint: input(&original.endpoint, tr(cx, "ow-aws-blank"), false, w, cx),
            region: input(&original.region, tr(cx, "ow-aws-region"), false, w, cx),
            bucket: input(&original.bucket, tr(cx, "ow-buckets"), false, w, cx),
            aws_profile: input(&original.aws_profile, tr(cx, "ow-chain"), false, w, cx),
            access: input(
                "",
                if original.stored_key {
                    tr(cx, "ow-saved-keys")
                } else {
                    tr(cx, "ow-access")
                },
                false,
                w,
                cx,
            ),
            secret: input("", tr(cx, "ow-secret"), true, w, cx),
            token: input("", tr(cx, "ow-temporary"), true, w, cx),
            path_style: Rc::new(Cell::new(original.path_style)),
        }
    }
}

impl Form {
    pub(super) fn s3_fields(&self, cx: &App) -> Div {
        let Fields {
            endpoint,
            region,
            bucket,
            aws_profile,
            access,
            secret,
            token,
            path_style,
        } = &self.s3;
        let hint = if self.remember.get() && self.original.stored_key {
            tr(cx, "ow-reuse")
        } else if self.remember.get() {
            tr(cx, "ow-aws-default")
        } else {
            tr(cx, "ow-session")
        };
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_3()
                    .child(field(tr(cx, "ow-server-name"), &self.name))
                    .child(field(tr(cx, "ow-region"), region)),
            )
            .child(field(tr(cx, "ow-endpoint"), endpoint))
            .child(field(tr(cx, "ow-initial-bucket"), bucket))
            .child(check("path-style", tr(cx, "ow-style"), path_style))
            .child(field(tr(cx, "ow-profile"), aws_profile))
            .child(
                h_flex()
                    .gap_3()
                    .child(field(tr(cx, "ow-access"), access))
                    .child(field(tr(cx, "ow-secret"), secret)),
            )
            .child(field(tr(cx, "ow-token"), token))
            .child(check(
                "remember",
                tr(cx, "ow-remember-keys"),
                &self.remember,
            ))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(tokens(cx).colors.muted)
                    .child(hint),
            )
    }

    pub(super) fn read_s3(&self, profile: &mut Profile, cx: &App) -> Option<Keys> {
        let s3 = &self.s3;
        profile.endpoint = value(&s3.endpoint, cx);
        profile.region = value(&s3.region, cx);
        profile.bucket = value(&s3.bucket, cx);
        profile.aws_profile = value(&s3.aws_profile, cx);
        profile.path_style = s3.path_style.get();
        let access = value(&s3.access, cx);
        let secret = value(&s3.secret, cx);
        let token = value(&s3.token, cx);
        let entered = !access.is_empty() || !secret.is_empty() || !token.is_empty();
        entered.then_some(Keys {
            access,
            secret,
            token,
        })
    }
}
