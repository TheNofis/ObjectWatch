use super::*;
use tnengine::components::{
    radio::{Radio, RadioGroup},
    scroll::ScrollableElement,
};

const CHOICES: [(Option<Protocol>, I, &str, &str, u32); 4] = [
    (None, I::Cloud, "S3", "Object storage", SUB),
    (
        Some(Protocol::Sftp),
        I::SquareTerminal,
        "SFTP",
        "Over SSH",
        0xa7bce1,
    ),
    (
        Some(Protocol::Ftps),
        I::ShieldCheck,
        "FTPS",
        "Over TLS",
        MINT,
    ),
    (Some(Protocol::Ftp), I::LockOpen, "FTP", "Unencrypted", WARN),
];

impl Form {
    fn protocol_picker(self: &Rc<Self>, selected: usize) -> RadioGroup {
        let locked = !self.original.id.is_empty() || self.pending.get();
        let form = self.clone();
        let options =
            CHOICES
                .into_iter()
                .enumerate()
                .map(|(i, (_, symbol, name, detail, color))| {
                    let active = i == selected;
                    let icon = icon(symbol).size(px(19.)).text_color(rgb(if active {
                        AMBER
                    } else {
                        color
                    }));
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
                        .border_color(rgb(LINE))
                        .bg(rgb(PANEL))
                        .when(active, |el| {
                            el.border_color(rgb(AMBER))
                                .bg(rgb(0x393127))
                                .text_color(rgb(AMBER))
                        })
                        .when(locked && !active, |el| el.opacity(0.55))
                        .when(!locked && !active, |el| {
                            el.cursor_pointer().hover(|el| el.bg(rgb(HOVER)))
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
                                .text_color(rgb(SUB))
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

    pub fn body(self: &Rc<Self>) -> Div {
        let selected = CHOICES
            .iter()
            .position(|(protocol, ..)| *protocol == self.protocol.get())
            .unwrap();
        v_flex()
            .ml(-px(4.))
            .mr(-px(12.))
            .gap_3()
            .when(!self.verifying(), |el| {
                el.child(self.protocol_picker(selected))
            })
            .child(
                self.fields()
                    .min_h_0()
                    .pl_1()
                    .pr_3()
                    .overflow_y_scrollbar()
                    .id(("connection-fields", selected)),
            )
    }
}
