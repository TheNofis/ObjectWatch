use super::*;
use tray_icon::{
    Icon as TrayImage, TrayIcon, TrayIconBuilder,
    menu::{Menu, MenuEvent, MenuItem},
};

pub(super) struct Tray {
    icon: TrayIcon,
    pause: MenuItem,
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
        let show = MenuItem::with_id("show", "Show ObjectWatch", true, None);
        let pause = MenuItem::with_id("toggle", "Pause all", false, None);
        let quit = MenuItem::with_id("quit", "Quit ObjectWatch", true, None);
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
        Ok(Self { icon, pause })
    }

    pub fn update(&self, count: usize, paused: bool, attention: usize) {
        self.pause.set_enabled(count > 0);
        self.pause
            .set_text(if paused { "Resume all" } else { "Pause all" });
        let mut tooltip = format!("ObjectWatch · {}", quantity(count as u64, "transfer"));
        if attention > 0 {
            tooltip.push_str(&format!(" · Needs attention  {attention}"));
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
            "Wait for deletion to finish or stop it before quitting"
        } else {
            "Wait for pending changes to finish before quitting"
        };
        self.warn(message, cx);
        true
    }

    pub(super) fn should_close(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.writes_pending(w, cx) {
            return false;
        }
        if self.transfers.active() > 0 {
            w.minimize_window();
            self.notice = Some((
                "Transfers are still running. Choose Quit to cancel them.".into(),
                false,
            ));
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
            "Cancel transfers and quit?",
            (
                "",
                "Incomplete transfers will be stopped. Completed files will be kept.".into(),
            ),
            "Cancel transfers and quit",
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
