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
            endpoint: input(
                &original.endpoint,
                "Leave blank for Amazon S3",
                false,
                w,
                cx,
            ),
            region: input(&original.region, "AWS default", false, w, cx),
            bucket: input(&original.bucket, "List all buckets", false, w, cx),
            aws_profile: input(
                &original.aws_profile,
                "Default credential chain",
                false,
                w,
                cx,
            ),
            access: input(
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
            secret: input("", "Secret access key", true, w, cx),
            token: input("", "Optional temporary token", true, w, cx),
            path_style: Rc::new(Cell::new(original.path_style)),
        }
    }
}

impl Form {
    pub(super) fn s3_fields(&self, colors: Colors) -> Div {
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
            "Leave the keys blank to reuse the credentials in your keychain."
        } else if self.remember.get() {
            "Leave credentials blank to use the default AWS credentials."
        } else {
            "Keys are used for this session only. The profile stays on this device."
        };
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_3()
                    .child(field("Connection name", &self.name))
                    .child(field("Region", region)),
            )
            .child(field("S3 endpoint", endpoint))
            .child(field("Starting bucket", bucket))
            .child(check("path-style", "Use path-style URLs", path_style))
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
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(colors.muted)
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
