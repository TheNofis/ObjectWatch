//! GPUI state and event handlers for the two-pane desktop.
mod browser;
mod connections;
mod dialogs;
mod editor;
mod pane;
mod properties;
mod queue;
mod search;
mod sync;
mod tabs;
mod tasks;
mod tray;
mod view;

use pane::Pane;
use tasks::PendingRead;

use anyhow::{Context as _, Result, ensure};
use objectwatch::{
    model::{Bookmark, Entry, Keys, Kind, Profile, Settings, validate_name},
    storage::{Connection, Location, error_message},
    transfer::{Queue, Transfer},
};
use std::{
    collections::{BTreeSet, HashMap},
    path::PathBuf,
    sync::{Arc, atomic::Ordering::Relaxed},
    time::Duration,
};
use tnengine::assets::IconName as I;
use tnengine::components::{
    Disableable, Icon, Sizable, TitleBar, WindowExt,
    button::{Button, ButtonVariants},
    h_flex,
    resizable::{ResizableState, h_resizable, resizable_panel, v_resizable},
    v_flex,
};
use tnengine::gpui::{prelude::*, *};

use tnengine::core::i18n::{Catalog, FluentArgs};
use tnengine::ui::{Colors, Translations, tokens, tr};

fn catalog(cx: &App) -> &Catalog {
    &cx.global::<Translations>().0
}

fn counted(messages: &Catalog, key: &str, count: usize) -> String {
    let mut args = FluentArgs::new();
    args.set("count", count);
    messages.format(key, Some(&args))
}

#[cfg(test)]
fn english() -> Catalog {
    let mut messages = Catalog::new(&[("en", crate::EN), ("ru", crate::RU)]).unwrap();
    messages.select(Some("en"));
    messages
}

fn icon(name: I) -> Icon {
    Icon::new(name).size(px(17.))
}
fn tool(id: impl Into<ElementId>, name: I, label: impl Into<SharedString>) -> Button {
    let label = label.into();
    Button::new(id)
        .ghost()
        .small()
        .icon(icon(name))
        .accessibility_label(label.clone())
        .tooltip(label)
}
fn text(s: impl Into<SharedString>) -> Div {
    div().truncate().child(s.into())
}
fn quantity(n: u64, noun: &str) -> String {
    format!("{n} {noun}{}", if n == 1 { "" } else { "s" })
}

fn bytes(n: u64) -> String {
    if n < 1000 {
        return format!("{n} B");
    }
    let mut size = n as f64;
    let mut unit = "B";
    for next in ["KB", "MB", "GB", "TB", "PB"] {
        if size < 1000. {
            break;
        }
        size /= 1000.;
        unit = next;
    }
    let digits = if size >= 100. {
        0
    } else if size >= 10. {
        1
    } else {
        2
    };
    let label = format!("{size:.digits$}");
    let label = if digits == 0 {
        label.as_str()
    } else {
        label.trim_end_matches('0').trim_end_matches('.')
    };
    format!("{label} {unit}")
}

pub struct Workspace {
    panes: [tabs::Tabs; 2],
    active: usize,
    focus: FocusHandle,
    settings: Settings,
    settings_error: Option<String>,
    remotes: HashMap<String, Connection>,
    buckets: HashMap<String, Vec<String>>,
    recent: Vec<Location>,
    notice: Option<(String, bool)>,
    transfers: Queue,
    ticking: bool,
    history: bool,
    collapsed: bool,
    sidebar: bool,
    split: Entity<ResizableState>,
    queue_height: Option<Pixels>,
    tray: Option<tray::Tray>,
    dialog: Option<PendingRead>,
    writes: HashMap<uuid::Uuid, Option<String>>,
    credential_writes: usize,
    deleting: Option<Arc<std::sync::atomic::AtomicBool>>,
    comparing: Option<tokio::task::AbortHandle>,
}

impl Workspace {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let (settings, settings_error) = match Settings::load() {
            Ok(settings) => (settings, None),
            Err(err) => (Settings::default(), Some(format!("{err:#}"))),
        };
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |w, cx| {
            weak.update(cx, |s, cx| s.should_close(w, cx))
                .unwrap_or(true)
        });
        let mut view = Self {
            panes: Default::default(),
            active: 0,
            focus,
            settings,
            settings_error,
            remotes: HashMap::new(),
            buckets: HashMap::new(),
            recent: vec![],
            notice: None,
            transfers: Queue::default(),
            ticking: false,
            history: false,
            collapsed: false,
            sidebar: true,
            split: cx.new(|_| ResizableState::default()),
            queue_height: None,
            tray: tray::Tray::new(window, cx)
                .map_err(|e| eprintln!("Tray unavailable: {e}"))
                .ok(),
            dialog: None,
            writes: HashMap::new(),
            credential_writes: 0,
            deleting: None,
            comparing: None,
        };
        if let Some(home) = dirs::home_dir() {
            view.navigate(0, Location::Local(home), cx);
        }
        view
    }
}
