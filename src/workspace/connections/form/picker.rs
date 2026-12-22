use super::*;
use tnengine::components::{
    radio::{Radio, RadioGroup},
    scroll::ScrollableElement,
};

const CHOICES: [(Option<Protocol>, I, &str, &str); 4] = [
    (None, I::Cloud, "S3", "ow-object-storage"),
    (
        Some(Protocol::Sftp),
        I::SquareTerminal,
        "SFTP",
        "ow-over-ssh",
    ),
    (Some(Protocol::Ftps), I::ShieldCheck, "FTPS", "ow-over-tls"),
    (Some(Protocol::Ftp), I::LockOpen, "FTP", "ow-unsafe"),
];

impl Form {
    fn protocol_picker(self: &Rc<Self>, cx: &App, selected: usize) -> RadioGroup {
        let colors = tokens(cx).colors;
        let locked = !self.original.id.is_empty() || self.pending.get();
        let form = self.clone();
        let options =
            CHOICES
                .into_iter()
                .enumerate()
                .map(|(i, (protocol, symbol, name, detail))| {
                    let detail = tr(cx, detail);
                    let active = i == selected;
                    let color = match protocol {
                        Some(Protocol::Ftp) => colors.danger,
                        Some(Protocol::Ftps | Protocol::ImplicitFtps) => colors.success,
                        _ => colors.muted,
                    };
                    let icon = icon(symbol).size(px(19.)).text_color(if active {
                        colors.accent
                    } else {
                        color
                    });
                    Radio::new(name)
                        .accessibility_label(format!("{name}, {detail}"))
                        .flex_1()
                        .min_w_0()
                        .flex_row_reverse()
                        .gap_x_0()
                        .px(px(10.))
                        .py_3()
                        .rounded_md()
                        .border_1()
                        .border_color(colors.border)
                        .bg(colors.surface)
                        .when(active, |el| {
                            el.border_color(colors.accent)
                                .bg(colors.selected)
                                .text_color(colors.accent)
                        })
                        .when(locked && !active, |el| el.opacity(0.55))
                        .when(!locked && !active, |el| {
                            el.cursor_pointer().hover(|el| el.bg(colors.hover))
                        })
                        .child(
                            h_flex()
                                .gap_2()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(icon)
                                .child(name),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .whitespace_nowrap()
                                .text_size(px(12.))
                                .text_color(colors.muted)
                                .child(detail),
                        )
                });

        RadioGroup::horizontal("protocol")
            .ml_1()
            .mr_3()
            .mt_2()
            .flex_shrink_0()
            .flex_nowrap()
            .disabled(locked)
            .selected_index(Some(selected))
            .children(options)
            .on_change(move |i, w, _| {
                form.protocol.set(CHOICES[*i].0);
                form.error.borrow_mut().clear();
                w.refresh();
            })
    }

    pub fn body(self: &Rc<Self>, cx: &App) -> Div {
        let selected = CHOICES
            .iter()
            .position(|(protocol, ..)| *protocol == self.protocol.get())
            .unwrap();
        v_flex()
            .ml(-px(4.))
            .mr(-px(12.))
            .gap_3()
            .when(!self.verifying(), |el| {
                el.child(self.protocol_picker(cx, selected))
            })
            .child(
                self.fields(cx)
                    .min_h_0()
                    .pl_1()
                    .pr_3()
                    .overflow_y_scrollbar()
                    .id(("connection-fields", selected)),
            )
    }
}
