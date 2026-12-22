use super::*;
use tray_icon::{
    Icon as TrayImage, TrayIcon, TrayIconBuilder,
    menu::{Menu, MenuEvent, MenuItem},
};

pub(super) struct Tray {
    icon: TrayIcon,
    pause: MenuItem,
    show: MenuItem,
    quit: MenuItem,
}

impl Tray {
    pub fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Result<Self> {
        let image = cx
            .svg_renderer()
            .render_single_frame(include_bytes!("../../assets/objectwatch.svg"), 1.)?;
        let mut pixels = image
            .as_bytes(0)
            .context("Failed to render tray icon")?
            .to_owned();
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2)
        }
        let size = image.size(0);
        let icon = TrayImage::from_rgba(pixels, size.width.0 as u32, size.height.0 as u32)?;
        let show = MenuItem::with_id("show", tr(cx, "ow-show"), true, None);
        let pause = MenuItem::with_id("toggle", tr(cx, "ow-pause-all"), false, None);
        let quit = MenuItem::with_id("quit", tr(cx, "ow-quit-app"), true, None);
        let menu = Menu::with_items(&[&show, &pause, &quit])?;
        let icon = TrayIconBuilder::new()
            .with_tooltip("ObjectWatch")
            .with_icon(icon)
            .with_menu(Box::new(menu))
            .build()?;
        let (send, mut recv) = tokio::sync::mpsc::unbounded_channel();
        MenuEvent::set_event_handler(Some(Arc::new(move |event| {
            let _ = send.send(event.id);
        })));
        cx.spawn_in(window, async move |this, cx| {
            while let Some(id) = recv.recv().await {
                if this
                    .update_in(cx, |s, w, cx| match id.as_ref() {
                        "show" => {
                            cx.activate(true);
                            w.activate_window()
                        }
                        "toggle" => s.toggle(None, cx),
                        "quit" => s.quit(w, cx),
                        _ => (),
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.observe_global::<Translations>(|workspace, cx| {
            if let Some(tray) = &workspace.tray {
                tray.show.set_text(tr(cx, "ow-show").as_ref());
                tray.quit.set_text(tr(cx, "ow-quit-app").as_ref());
                tray.update(&workspace.transfers, cx);
            }
        })
        .detach();
        Ok(Self {
            icon,
            pause,
            show,
            quit,
        })
    }

    pub fn update(&self, transfers: &Queue, cx: &App) {
        let count = transfers.active();
        let paused = transfers.all_paused();
        let attention = transfers.attention();
        self.pause.set_enabled(count > 0);
        self.pause.set_text(if paused {
            tr(cx, "ow-resume-all").to_string()
        } else {
            tr(cx, "ow-pause-all").to_string()
        });
        let mut tooltip = format!(
            "ObjectWatch · {}",
            counted(catalog(cx), "ow-transfers", count)
        );
        if attention > 0 {
            tooltip.push_str(&format!(
                " · {}",
                counted(catalog(cx), "ow-attention", attention)
            ));
        }
        let _ = self.icon.set_tooltip(Some(tooltip));
    }
}

impl Workspace {
    fn writes_pending(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.writes.is_empty() && self.credential_writes == 0 {
            return false;
        }
        w.activate_window();
        let message = if self.deleting.is_some() {
            tr(cx, "ow-wait-delete")
        } else {
            tr(cx, "ow-wait-writes")
        };
        self.warn(message.to_string(), cx);
        true
    }

    pub(super) fn should_close(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.writes_pending(w, cx) {
            return false;
        }
        if self.transfers.active() > 0 {
            w.minimize_window();
            self.notice = Some((tr(cx, "ow-background").to_string(), false));
            cx.notify();
            return false;
        }
        !self.confirm_editor_quit(w, cx)
    }

    pub(super) fn quit(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.writes_pending(w, cx) || self.confirm_editor_quit(w, cx) {
            return;
        }
        if self.transfers.active() == 0 {
            cx.quit();
            return;
        }
        w.activate_window();
        Self::confirm(
            tr(cx, "ow-quit-question"),
            ("", tr(cx, "ow-quit-warning").to_string()),
            tr(cx, "ow-quit-confirm"),
            true,
            w,
            cx,
            |s, w, cx| {
                if s.writes_pending(w, cx) {
                    return;
                }
                s.transfers.shutdown();
                s.pump(cx);
            },
        );
    }
}
