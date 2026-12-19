use super::*;

impl Workspace {
    pub(super) fn inspect(
        &mut self,
        action: &'static str,
        t: Target,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let uri = t.uri();
        match action {
            "Retrieve archive" => self.load_dialog(
                "Checking archive status…",
                async move { Ok((t.archive().await?, t)) },
                |_, (archive, t), w, cx| Self::archive_dialog(t, archive, w, cx),
                w,
                cx,
            ),
            "Tags" => self.load_dialog(
                "Loading tags…",
                async move { Ok((t.tags().await?, t)) },
                |_, (tags, target), w, cx| Self::tag_dialog(target, tags, w, cx),
                w,
                cx,
            ),
            "Public access" => self.load_dialog(
                "Reading public access settings…",
                async move { Ok((t.public_block().await?, t)) },
                |_, (flags, t), w, cx| Self::public_access(t, flags, w, cx),
                w,
                cx,
            ),
            "Lifecycle" => self.load_dialog(
                "Reading lifecycle rules…",
                async move { Ok((t.lifecycle().await?, t)) },
                |_, (config, t), w, cx| Self::lifecycle_rules(t, config, w, cx),
                w,
                cx,
            ),
            "Encryption" => self.load_dialog(
                "Reading default encryption…",
                async move { Ok((t.encryption().await?, t)) },
                |_, (before, t), w, cx| Self::encryption(t, before, w, cx),
                w,
                cx,
            ),
            "Bucket policy" | "CORS" => self.load_dialog(
                "Reading bucket configuration…",
                async move {
                    let before = if action == "CORS" {
                        t.cors().await?
                    } else {
                        t.policy().await?
                    };
                    Ok((before, t))
                },
                move |_, (before, t), w, cx| Self::bucket_document(t, action, before, w, cx),
                w,
                cx,
            ),
            "Size by class" => self.load_dialog(
                "Counting current objects…",
                async move { t.usage().await },
                move |_, usage, w, cx| {
                    let total = usage.values().map(|(_, n)| u128::from(*n)).sum::<u128>();
                    let count = usage.values().map(|(n, _)| n).sum::<u64>();
                    let rows = usage
                        .into_iter()
                        .map(|(class, (n, size))| {
                            format!("{class}     {}     {}", quantity(n, "object"), bytes(size))
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    let title = format!("{} · {total} bytes", quantity(count, "current object"));
                    Self::read_only(title, uri, rows, w, cx)
                },
                w,
                cx,
            ),
            "Versioning" => self.change_versioning(t, w, cx),
            "Versions" | "Multipart uploads" => {
                self.history_page(t, action == "Multipart uploads", None, w, cx)
            }
            _ => self.load_dialog(
                "Reading properties…",
                async move {
                    if action == "Metadata" {
                        t.metadata().await
                    } else {
                        t.permissions().await
                    }
                },
                move |_, rows, w, cx| {
                    let body = rows
                        .into_iter()
                        .map(|(k, v)| format!("{k}    {v}"))
                        .collect::<Vec<_>>()
                        .join("\n");
                    Self::read_only(action.into(), uri, body, w, cx)
                },
                w,
                cx,
            ),
        }
    }
}
