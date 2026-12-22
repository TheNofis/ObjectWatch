use super::*;

pub(in crate::workspace) fn local_path(cx: &App, dir: &std::path::Path) -> String {
    dirs::home_dir()
        .and_then(|h| dir.strip_prefix(h).ok())
        .map(|p| {
            if p.as_os_str().is_empty() {
                tr(cx, "ow-home").to_string()
            } else {
                format!(
                    "{} / {}",
                    tr(cx, "ow-home"),
                    p.display()
                        .to_string()
                        .replace(std::path::MAIN_SEPARATOR, " / ")
                )
            }
        })
        .unwrap_or_else(|| dir.display().to_string())
}

impl Workspace {
    pub(super) fn path_bar(&self, side: usize, cx: &Context<Self>) -> (Div, String) {
        let colors = tokens(cx).colors;
        let pane = &self.panes[side];
        let loc = pane.location.as_ref();
        let active = self.active == side;
        let mut path = h_flex()
            .h(px(52.))
            .flex_shrink_0()
            .px_2()
            .gap_1()
            .text_color(colors.muted)
            .border_b_1()
            .border_color(colors.border)
            .when(active, |el| {
                el.bg(colors.surface)
                    .border_b_2()
                    .border_color(colors.accent)
            })
            .child(
                tool(("back", side), I::ChevronLeft, tr(cx, "ow-back"))
                    .disabled(pane.back.is_empty())
                    .on_click(cx.listener(move |s, _, _, cx| s.go_back(side, cx))),
            )
            .child(
                tool(("up", side), I::ArrowUp, tr(cx, "ow-up"))
                    .disabled(loc.and_then(Location::parent).is_none())
                    .on_click(cx.listener(move |s, _, _, cx| s.up(side, cx))),
            )
            .child(div().w(px(1.)).h(px(16.)).mx_1().bg(colors.border));
        let mut footer_info = String::new();
        if let Some(loc) = loc {
            let (symbol, label) = match loc {
                Location::Local(dir) => {
                    footer_info = tr(cx, "ow-local").to_string();
                    (I::HardDrive, local_path(cx, dir))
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
                    navigation_button(
                        colors,
                        ("address", side),
                        format!("{}: {label}", tr(cx, "ow-address")),
                    )
                    .gap_2()
                    .flex_1()
                    .min_w_0()
                    .px_1()
                    .h(px(32.))
                    .rounded_sm()
                    .hover(|el| el.bg(colors.hover))
                    .child(icon(symbol).when(active, |el| el.text_color(colors.accent)))
                    .child(div().min_w_0().truncate().text_ellipsis_start().child(
                        StyledText::new(label).with_highlights([(
                            current,
                            HighlightStyle {
                                color: Some(colors.text),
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
                        el.child(
                            tool(("bucket", side), I::Info, tr(cx, "ow-bucket-settings")).on_click(
                                cx.listener(move |s, _, w, cx| s.bucket_settings(side, w, cx)),
                            ),
                        )
                    },
                )
                .child(
                    tool(("filter", side), I::Search, tr(cx, "ow-filter"))
                        .on_click(cx.listener(move |s, _, w, cx| s.filter(side, w, cx))),
                )
                .child(
                    tool(("refresh", side), I::RefreshCw, tr(cx, "ow-refresh"))
                        .on_click(cx.listener(move |s, _, _, cx| s.reload(side, cx))),
                );
        } else {
            path = path.child(text(tr(cx, "ow-choose")).flex_1().px_1());
        }
        path = path.child(tool(("new-tab", side), I::Plus, tr(cx, "ow-tab")).on_click(
            cx.listener(move |s, _, w, cx| {
                s.new_tab(side, s.panes[side].location.clone(), cx);
                s.focus.focus(w, cx)
            }),
        ));
        (path, footer_info)
    }
}
