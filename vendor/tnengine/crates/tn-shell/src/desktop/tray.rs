use super::{DesktopEvent, Message, Sender, Status, valid_id};
use std::collections::HashSet;

/// Значок в системном трее с простым меню команд.
pub struct Tray {
    id: String,
    title: String,
    size: u32,
    rgba: Vec<u8>,
    items: Vec<(String, String)>,
}

impl Tray {
    /// Создаёт квадратную иконку из пикселей RGBA8 по строкам сверху вниз.
    /// Размер стороны от 1 до 512. Для `id` используйте постоянный ID приложения.
    pub fn new(id: impl Into<String>, title: impl Into<String>, size: u32, rgba: Vec<u8>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            size,
            rgba,
            items: Vec::new(),
        }
    }

    /// Добавляет команду со стабильным идентификатором и переведённой подписью.
    pub fn item(mut self, id: impl Into<String>, label: impl Into<String>) -> Self {
        self.items.push((id.into(), label.into()));
        self
    }

    pub(super) fn valid(&self) -> bool {
        let mut ids = HashSet::new();
        !self.id.is_empty()
            && !self.title.trim().is_empty()
            && (1..=512).contains(&self.size)
            && self.rgba.len() == (self.size * self.size * 4) as usize
            && self
                .items
                .iter()
                .all(|(id, label)| valid_id(id) && !label.trim().is_empty() && ids.insert(id))
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use ksni::{TrayMethods, menu::StandardItem};

    struct Icon {
        tray: Tray,
        tx: Sender<Message>,
    }

    impl ksni::Tray for Icon {
        fn id(&self) -> String {
            self.tray.id.clone()
        }

        fn title(&self) -> String {
            self.tray.title.clone()
        }

        fn icon_pixmap(&self) -> Vec<ksni::Icon> {
            let mut data = self.tray.rgba.clone();
            for pixel in data.as_chunks_mut::<4>().0 {
                pixel.rotate_right(1);
            }
            vec![ksni::Icon {
                width: self.tray.size as i32,
                height: self.tray.size as i32,
                data,
            }]
        }

        fn activate(&mut self, _: i32, _: i32) {
            let _ = self.tx.try_send(Message::Event(DesktopEvent::Activate));
        }

        fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
            self.tray
                .items
                .iter()
                .map(|(id, label)| {
                    let id = id.clone();
                    StandardItem {
                        label: label.clone(),
                        activate: Box::new(move |icon: &mut Self| {
                            let _ = icon
                                .tx
                                .try_send(Message::Event(DesktopEvent::Menu(id.clone())));
                        }),
                        ..Default::default()
                    }
                    .into()
                })
                .collect()
        }

        fn watcher_offline(&self, _: ksni::OfflineReason) -> bool {
            let _ = self.tx.force_send(Message::Status(Status::Unavailable));
            true
        }

        fn watcher_online(&self) {
            let _ = self.tx.force_send(Message::Status(Status::Ready));
        }
    }

    struct Connection(ksni::Handle<Icon>);

    impl Drop for Connection {
        fn drop(&mut self) {
            drop(self.0.shutdown());
        }
    }

    pub(super) async fn serve(tray: Tray, tx: Sender<Message>) -> Status {
        let icon = Icon {
            tray,
            tx: tx.clone(),
        };
        let Ok(handle) = icon.spawn().await else {
            return Status::Unavailable;
        };
        let _connection = Connection(handle);
        let _ = tx.try_send(Message::Status(Status::Ready));
        std::future::pending().await
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use ksni::Tray as _;

        #[test]
        fn tray_rgba_and_actions() {
            let (tx, rx) = smol::channel::bounded(2);
            let tray = Tray::new("app", "Title", 1, vec![1, 2, 3, 4]).item("show", "Show");
            let mut icon = Icon { tray, tx };
            assert_eq!(icon.icon_pixmap()[0].data, [4, 1, 2, 3]);
            icon.activate(0, 0);
            assert!(matches!(
                rx.try_recv(),
                Ok(Message::Event(DesktopEvent::Activate))
            ));
            let ksni::MenuItem::Standard(item) = icon.menu().remove(0) else {
                panic!()
            };
            (item.activate)(&mut icon);
            assert!(
                matches!(rx.try_recv(),Ok(Message::Event(DesktopEvent::Menu(id))) if id=="show")
            );
        }
    }
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
mod native {
    use super::*;
    use std::{
        collections::HashMap,
        sync::{Arc, Mutex, Once},
    };
    use tray_icon::{
        Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent, TrayIconId,
        menu::{Menu, MenuEvent, MenuId, MenuItem},
    };

    struct Route {
        icon: TrayIconId,
        items: HashMap<MenuId, String>,
        sender: Sender<Message>,
    }

    static ROUTE: Mutex<Option<Route>> = Mutex::new(None);
    static INSTALL: Once = Once::new();

    struct Connection;

    impl Drop for Connection {
        fn drop(&mut self) {
            *ROUTE.lock().unwrap() = None;
        }
    }

    pub(super) async fn serve(tray: Tray, tx: Sender<Message>) -> Status {
        INSTALL.call_once(|| {
            TrayIconEvent::set_event_handler(Some(|event: TrayIconEvent| {
                if let TrayIconEvent::Click {
                    id,
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } = event
                    && let Some(route) = ROUTE.lock().unwrap().as_ref()
                    && route.icon == id
                {
                    let _ = route
                        .sender
                        .try_send(Message::Event(DesktopEvent::Activate));
                }
            }));
            MenuEvent::set_event_handler(Some(Arc::new(|event: MenuEvent| {
                if let Some(route) = ROUTE.lock().unwrap().as_ref()
                    && let Some(id) = route.items.get(&event.id)
                {
                    let _ = route
                        .sender
                        .try_send(Message::Event(DesktopEvent::Menu(id.clone())));
                }
            })));
        });
        if ROUTE.lock().unwrap().is_some() {
            return Status::Conflict;
        }
        let Ok(icon) = Icon::from_rgba(tray.rgba, tray.size, tray.size) else {
            return Status::Invalid;
        };
        let menu = Menu::new();
        let mut items = HashMap::new();
        for (id, label) in tray.items {
            let item = MenuItem::new(label, true, None);
            items.insert(item.id().clone(), id);
            if menu.append(&item).is_err() {
                return Status::Unavailable;
            }
        }
        let Ok(handle) = TrayIconBuilder::new()
            .with_icon(icon)
            .with_tooltip(tray.title)
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()
        else {
            return Status::Unavailable;
        };
        *ROUTE.lock().unwrap() = Some(Route {
            icon: handle.id().clone(),
            items,
            sender: tx.clone(),
        });
        let _connection = Connection;
        let _ = tx.try_send(Message::Status(Status::Ready));
        std::future::pending().await
    }
}

pub(super) async fn run(tray: Tray, tx: Sender<Message>) -> Status {
    #[cfg(target_os = "linux")]
    {
        linux::serve(tray, tx).await
    }
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    {
        native::serve(tray, tx).await
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    {
        let _ = (tray, tx);
        Status::Unavailable
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_icons_and_duplicate_menu_ids() {
        assert!(!Tray::new("id", "name", u32::MAX, vec![]).valid());
        assert!(!Tray::new("id", "name", 2, vec![0; 4]).valid());
        assert!(
            !Tray::new("id", "name", 2, vec![0; 16])
                .item("cmd", "Open")
                .item("cmd", "Close")
                .valid()
        );
    }
}
