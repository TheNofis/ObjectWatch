use super::*;

impl Workspace {
    pub(super) fn path_bar(&self, side: usize, cx: &Context<Self>) -> (Div, String) {
        let pane = &self.panes[side];
        let loc = pane.location.as_ref();
        let active = self.active == side;
        let mut path = h_flex()
            .h(px(52.))
            .flex_shrink_0()
            .px_2()
            .gap_1()
            .text_color(rgb(SUB))
            .border_b_1()
            .border_color(rgb(LINE))
            .when(active, |el| {
                el.bg(rgb(PANEL)).border_b_2().border_color(rgb(AMBER))
            })
            .child(
                tool(("back", side), I::ChevronLeft, "Back")
                    .disabled(pane.back.is_empty())
                    .on_click(cx.listener(move |s, _, _, cx| s.go_back(side, cx))),
            )
            .child(
                tool(("up", side), I::ArrowUp, "Parent folder")
                    .disabled(loc.and_then(Location::parent).is_none())
                    .on_click(cx.listener(move |s, _, _, cx| s.up(side, cx))),
            )
            .child(div().w(px(1.)).h(px(16.)).mx_1().bg(rgb(LINE)));
        let mut footer_info = String::new();
        if let Some(loc) = loc {
            let (symbol, label) = match loc {
                Location::Local(dir) => {
                    footer_info = "Local".into();
                    let name = dirs::home_dir()
                        .and_then(|h| dir.strip_prefix(h).ok())
                        .map(|p| {
                            if p.as_os_str().is_empty() {
                                "Home".into()
                            } else {
                                format!(
                                    "Home / {}",
                                    p.display()
                                        .to_string()
                                        .replace(std::path::MAIN_SEPARATOR, " / ")
                                )
                            }
                        })
                        .unwrap_or_else(|| dir.display().to_string());
                    (I::HardDrive, name)
                }
                Location::Files(server, dir) => {
                    let settings = server.settings();
                    footer_info = format!(
                        "{}  ·  {}:{}",
                        settings.protocol.label(),
                        server.profile.endpoint,
                        settings.port
                    );
                    (I::Cloud, format!("{}  ·  {dir}", server.profile.name))
                }
                Location::S3(remote, b, p) => {
                    footer_info = format!("{}  ·  {}", remote.profile.name, remote.region());
                    if b.is_empty() {
                        (I::Cloud, remote.profile.name.clone())
                    } else {
                        (
                            I::Cylinder,
                            format!("{b}/{p}").trim_end_matches('/').replace('/', " / "),
                        )
                    }
                }
            };
            let separators = ['/', std::path::MAIN_SEPARATOR];
            let start = label
                .trim_end_matches(separators)
                .rfind(separators)
                .map_or(0, |i| i + 1);
            let current = start..label.len();
            path = path
                .child(
                    navigation_button(("address", side), format!("Open location: {label}"))
                        .gap_2()
                        .flex_1()
                        .min_w_0()
                        .px_1()
                        .h(px(32.))
                        .rounded_sm()
                        .hover(|el| el.bg(rgb(HOVER)))
                        .child(icon(symbol).when(active, |el| el.text_color(rgb(AMBER))))
                        .child(div().min_w_0().truncate().text_ellipsis_start().child(
                            StyledText::new(label).with_highlights([(
                                current,
                                HighlightStyle {
                                    color: Some(rgb(INK).into()),
                                    font_weight: Some(FontWeight::SEMIBOLD),
                                    ..Default::default()
                                },
                            )]),
                        ))
                        .on_click(cx.listener(move |s, _, w, cx| s.address(side, w, cx))),
                )
                .when(
                    matches!(loc, Location::S3(_, b, _) if !b.is_empty()),
                    |el| {
                        el.child(tool(("bucket", side), I::Info, "Bucket settings").on_click(
                            cx.listener(move |s, _, w, cx| s.bucket_settings(side, w, cx)),
                        ))
                    },
                )
                .child(
                    tool(("filter", side), I::Search, "Search or filter")
                        .on_click(cx.listener(move |s, _, w, cx| s.filter(side, w, cx))),
                )
                .child(
                    tool(("refresh", side), I::RefreshCw, "Refresh")
                        .on_click(cx.listener(move |s, _, _, cx| s.reload(side, cx))),
                );
        } else {
            path = path.child(text("Choose a location").flex_1().px_1());
        }
        path = path.child(tool(("new-tab", side), I::Plus, "Open a new tab").on_click(
            cx.listener(move |s, _, w, cx| {
                s.new_tab(side, s.panes[side].location.clone(), cx);
                s.focus.focus(w, cx)
            }),
        ));
        (path, footer_info)
    }
}
