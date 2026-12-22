use super::*;

impl Workspace {
    pub(in crate::workspace) fn share(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let pane = &self.panes[self.active];
        let selection = pane.selection();
        if !matches!(pane.location, Some(Location::S3(..)))
            || selection.len() != 1
            || selection[0].kind != Kind::File
        {
            return self.warn("Choose one remote file to share", cx);
        }
        match pane.location.as_ref().unwrap().object(&selection[0].name) {
            Ok(target) => Self::share_dialog(target, None, w, cx),
            Err(e) => self.error(e, cx),
        }
    }

    pub(in crate::workspace) fn share_dialog(
        target: objectwatch::storage::s3::Target,
        version: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let colors = tokens(cx).colors;
        let duration = input("60", "Minutes", false, w, cx);
        let unsigned = Rc::new(Cell::new(false));
        let error = Rc::new(Cell::new(false));
        let weak = cx.weak_entity();
        let uri = target.uri();
        w.open_alert_dialog(cx, move |d, _, _| {
            let duration = duration.clone();
            let unsigned = unsigned.clone();
            let target = target.clone();
            let version = version.clone();
            let weak = weak.clone();
            let error = error.clone();
            let plain = unsigned.get();
            let (button, hint) = if plain {
                ("Copy object URL", "Recipients need existing access. Permissions stay unchanged.")
            } else {
                ("Copy temporary link", "Anyone with the link can download the file. Temporary credentials may expire sooner.")
            };
            let body = v_flex()
                .gap_3()
                .child(div().id("object-key").overflow_y_scroll().max_h(px(92.)).child(uri.clone()))
                .when_some(version.as_ref(), |el, v| {
                    el.child(text(format!("Version   {v}")).text_color(colors.muted))
                })
                .child(check("unsigned", "Copy an unsigned object URL", &unsigned))
                .when(!plain, |el| {
                    el.child(field("Expires in minutes · 1 to 10,080", &duration))
                })
                .child(div().text_size(px(13.)).text_color(colors.muted).child(hint));
            d.confirm()
                .width(px(540.))
                .title(text(format!("Share download · {}", target.remote.profile.name)).text_ellipsis_middle())
                .child(body)
                .when(error.get() && !plain, |el| {
                    el.child(text("Enter 1 to 10,080 whole minutes").text_color(colors.danger))
                })
                .button_props(DialogButtonProps::default().ok_text(button))
                .on_ok(move |_, w, cx| {
                    let expiry = if plain {
                        None
                    } else {
                        let value = duration.read(cx).value();
                        let Ok(minutes @ 1..=10080) = value.trim().parse::<u64>() else {
                            error.set(true);
                            w.refresh();
                            return false;
                        };
                        Some(minutes * 60)
                    };
                    let target = target.clone();
                    let version = version.clone();
                    let _ = weak.update(cx, |s, cx| {
                        s.task(
                            async move { target.link(expiry, version).await },
                            move |s, result, cx| match result {
                                Ok(url) => {
                                    cx.write_to_clipboard(ClipboardItem::new_string(url));
                                    let label = if plain { "Object URL copied" } else { "Temporary download link copied" };
                                    s.notice = Some((label.into(), false));
                                }
                                Err(e) => s.error(e, cx),
                            },
                            cx,
                        )
                    });
                    true
                })
        });
    }
}
