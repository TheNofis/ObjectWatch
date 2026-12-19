use super::*;
use gpui_component::button::ButtonVariant;
use gpui_component::{
    checkbox::Checkbox,
    dialog::DialogButtonProps,
    input::{Input, InputState},
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub(super) fn input(
    value: &str,
    placeholder: &'static str,
    masked: bool,
    w: &mut Window,
    cx: &mut App,
) -> Entity<InputState> {
    cx.new(|cx| {
        InputState::new(w, cx)
            .default_value(value.to_string())
            .placeholder(placeholder)
            .masked(masked)
    })
}
pub(super) fn field(label: &'static str, state: &Entity<InputState>) -> Div {
    v_flex()
        .flex_1()
        .min_w_0()
        .gap_1()
        .child(text(label).text_color(rgb(SUB)).text_size(px(13.)))
        .child(Input::new(state).accessibility_id(label))
}
pub(super) fn check(id: &'static str, label: &'static str, flag: &Rc<Cell<bool>>) -> Checkbox {
    let flag = flag.clone();
    Checkbox::new(id)
        .label(label)
        .checked(flag.get())
        .on_click(move |checked, w, _| {
            flag.set(*checked);
            w.refresh()
        })
}

impl Workspace {
    pub(super) fn confirm(
        title: impl Into<SharedString>,
        (warning, details): (impl Into<SharedString>, String),
        accept: &'static str,
        danger: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
        on_ok: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let weak = cx.weak_entity();
        let title = title.into();
        let warning = warning.into();
        let on_ok = Rc::new(on_ok);
        w.open_alert_dialog(cx, move |d, w, _| {
            let weak = weak.clone();
            let on_ok = on_ok.clone();
            let reserved = if warning.is_empty() { 235. } else { 335. };
            d.confirm()
                .width(px(490.))
                .title(text(title.clone()).text_ellipsis_middle())
                .description(
                    v_flex()
                        .gap_3()
                        .when(!warning.is_empty(), |el| {
                            el.child(div().child(warning.clone()))
                        })
                        .child(
                            div()
                                .id("confirmation")
                                .max_h(w.viewport_size().height - px(reserved))
                                .overflow_y_scroll()
                                .child(details.clone()),
                        ),
                )
                .button_props(
                    DialogButtonProps::default()
                        .ok_text(accept)
                        .ok_variant(if danger {
                            ButtonVariant::Danger
                        } else {
                            ButtonVariant::Primary
                        }),
                )
                .on_ok(move |_, w, cx| {
                    let _ = weak.update(cx, |s, cx| on_ok(s, w, cx));
                    true
                })
        });
    }

    pub(super) fn prompt(
        title: impl Into<SharedString>,
        label: &'static str,
        value: &str,
        accept: &'static str,
        w: &mut Window,
        cx: &mut Context<Self>,
        on_ok: impl Fn(&mut Self, String, &mut Context<Self>) -> Result<()> + 'static,
    ) {
        let title = title.into();
        let state = input(value, "", false, w, cx);
        let weak = cx.weak_entity();
        let on_ok = Rc::new(on_ok);
        let error = Rc::new(RefCell::new(String::new()));
        w.open_alert_dialog(cx, move |d, _, _| {
            let state = state.clone();
            let weak = weak.clone();
            let on_ok = on_ok.clone();
            let error = error.clone();
            let msg = error.borrow().clone();
            d.confirm()
                .width(px(520.))
                .title(text(title.clone()).text_ellipsis_middle())
                .child(field(label, &state))
                .when(!msg.is_empty(), |el| {
                    el.child(
                        div()
                            .id("prompt-error")
                            .max_h(px(88.))
                            .overflow_y_scroll()
                            .text_color(rgb(WARN))
                            .child(msg),
                    )
                })
                .button_props(DialogButtonProps::default().ok_text(accept))
                .on_ok(move |_, w, cx| {
                    let value = state.read(cx).value().to_string();
                    if let Ok(Err(err)) = weak.update(cx, |s, cx| on_ok(s, value, cx)) {
                        *error.borrow_mut() = format!("{err:#}");
                        w.refresh();
                        return false;
                    }
                    true
                })
        });
    }

    pub(super) fn choose_local(&self, side: usize, _: &mut Window, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open folder".into()),
        });
        cx.spawn(async move |this, cx| {
            let result = receiver.await.unwrap_or_else(|e| Err(e.into()));
            let _ = this.update(cx, |s, cx| match result {
                Ok(Some(paths)) => {
                    if let Some(path) = paths.into_iter().next() {
                        s.navigate(side, Location::Local(path), cx)
                    }
                }
                Ok(None) => (),
                Err(e) => s.error(e, cx),
            });
        })
        .detach()
    }

    pub(super) fn address(&self, side: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(loc) = self.panes[side].location.clone() else {
            return;
        };
        let (label, value) = match &loc {
            Location::Local(p) => ("Absolute folder path", p.display().to_string()),
            Location::Files(_, path) => ("Absolute server path", path.clone()),
            Location::S3(_, b, p) => ("Bucket and prefix or S3 URI", format!("{b}/{p}")),
        };
        Self::prompt(
            "Go to folder",
            label,
            &value,
            "Open",
            w,
            cx,
            move |s, value, cx| {
                let next = match &loc {
                    Location::Local(_) => {
                        let path = PathBuf::from(value);
                        ensure!(path.is_absolute(), "Enter an absolute path");
                        Location::Local(path)
                    }
                    Location::Files(r, _) => {
                        Location::Files(r.clone(), crate::profile::server_folder(&value)?)
                    }
                    Location::S3(r, ..) => {
                        let mut loc = Location::S3(r.clone(), String::new(), String::new());
                        for name in value
                            .strip_prefix("s3://")
                            .unwrap_or(&value)
                            .trim_end_matches('/')
                            .split('/')
                            .filter(|v| !v.is_empty())
                        {
                            loc = loc.child(name)?;
                        }
                        loc
                    }
                };
                s.navigate(side, next, cx);
                Ok(())
            },
        );
    }

    pub(super) fn recent(&self, w: &mut Window, cx: &mut Context<Self>) {
        let recent = self.recent.clone();
        let weak = cx.weak_entity();
        w.open_dialog(cx, move |d, w, _| {
            let mut list = v_flex()
                .id("recent-list")
                .overflow_y_scroll()
                .max_h(w.viewport_size().height - px(200.))
                .gap_1();
            for (i, loc) in recent.iter().enumerate() {
                let weak = weak.clone();
                let loc = loc.clone();
                list = list.child(
                    Button::new(("place", i))
                        .ghost()
                        .child(text(loc.describe()).text_ellipsis_middle())
                        .on_click(move |_, w, cx| {
                            w.close_dialog(cx);
                            let _ = weak.update(cx, |s, cx| s.navigate(s.active, loc.clone(), cx));
                        }),
                );
            }
            d.title("Recent locations").width(px(560.)).child(list)
        });
    }

    pub(super) fn preferences(&self, w: &mut Window, cx: &mut Context<Self>) {
        let hidden = Rc::new(Cell::new(self.settings.show_hidden));
        let limit = input(&(self.limit / 1000).to_string(), "0", false, w, cx);
        let weak = cx.weak_entity();
        let error = Rc::new(Cell::new(false));
        w.open_alert_dialog(cx, move |d, _, _| {
            let weak = weak.clone();
            let hidden = hidden.clone();
            let limit = limit.clone();
            let error = error.clone();
            d.confirm()
                .title("Settings")
                .child(check("hidden", "Show hidden local files", &hidden))
                .child(field(
                    "Speed per transfer in KB/s · 0 for unlimited",
                    &limit,
                ))
                .when(error.get(), |el| {
                    el.child(text("Enter a non-negative whole number").text_color(rgb(WARN)))
                })
                .button_props(DialogButtonProps::default().ok_text("Save"))
                .on_ok(move |_, w, cx| {
                    let Some(rate) = limit
                        .read(cx)
                        .value()
                        .trim()
                        .parse::<u64>()
                        .ok()
                        .and_then(|v| v.checked_mul(1000))
                    else {
                        error.set(true);
                        w.refresh();
                        return false;
                    };
                    let _ = weak.update(cx, |s, cx| {
                        let mut next = s.settings.clone();
                        next.show_hidden = hidden.get();
                        next.speed_limit = rate;
                        if s.save(next, cx) {
                            s.limit = rate;
                            for job in &s.jobs {
                                job.progress.limit.store(rate, Relaxed)
                            }
                            s.refresh_all(cx);
                        }
                    });
                    true
                })
        });
    }

    pub(super) fn create(&self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(loc) = self.panes[self.active].location.clone() else {
            return;
        };
        let title = if loc.is_root() {
            "New bucket"
        } else {
            "New folder"
        };
        Self::prompt(title, "Name", "", "Create", w, cx, move |s, name, cx| {
            validate_name(&name)?;
            let loc = loc.clone();
            s.task(
                async move { loc.create(&name).await },
                Self::refresh_result,
                cx,
            );
            Ok(())
        });
    }

    pub(super) fn refresh_result(&mut self, result: Result<()>, cx: &mut Context<Self>) {
        match result {
            Ok(()) => self.notice = None,
            Err(err) => self.error(err, cx),
        }
        self.refresh_all(cx);
    }

    pub(super) fn delete(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let pane = &self.panes[self.active];
        let Some(loc) = pane.location.clone() else {
            return;
        };
        let items = pane.selection();
        if items.is_empty() {
            return self.warn("Select an item to delete", cx);
        }
        if self.deleting.is_some() {
            return self.warn("A deletion is already in progress", cx);
        }
        let unit = match items.as_slice() {
            [item] => match item.kind {
                Kind::Bucket => "bucket",
                Kind::Folder => "folder",
                Kind::File => "file",
            },
            _ => "selected items",
        };
        let title = format!("Delete {} {unit}?", items.len());
        let mut details = format!("From  {}", loc.describe());
        if let [item] = items.as_slice() {
            details.push_str(&format!("\n\n{}", item.name));
        }
        let recursive =
            matches!(loc, Location::S3(..)) && items.iter().any(|e| e.kind == Kind::Folder);
        let mut warning = if loc.is_root() {
            "Only empty buckets can be deleted."
        } else if matches!(loc, Location::Local(_)) {
            "Local files bypass the trash. Only empty local folders can be deleted."
        } else if matches!(loc, Location::Files(..)) {
            "Server files are deleted permanently. Only empty folders can be deleted."
        } else {
            "Deleting unversioned objects is permanent."
        }
        .to_owned();
        self.load_dialog(
            "Checking items to delete…", crate::plan::removals(loc, items),
            move |_, plan, w, cx| {
                if recursive {
                    let files = plan.iter().filter(|(_, e)| e.kind == Kind::File);
                    let count = files.clone().count();
                    let size = bytes(files.map(|(_, e)| e.size).sum());
                    let unit = if count == 1 { "file" } else { "files" };
                    warning.push_str(&format!(
                        " Includes {count} {unit} ({size}) across all subfolders, including items hidden by filters."
                    ));
                }
                let plan = Arc::new(plan);
                Self::confirm(title, (warning, details), "Delete", true, w, cx, move |s, _, cx| {
                    if s.deleting.is_some() || s.quitting { return; }
                    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
                    s.deleting = Some(stop.clone());
                    let plan = plan.clone();
                    s.task(async move {
                        let total = plan.len();
                        for (i, (loc, item)) in plan.iter().enumerate() {
                            ensure!(!stop.load(Relaxed), "Stopped after deleting {i} of {total} items");
                            loc.remove(item).await.with_context(|| {
                                format!("Deleted {i} of {total} items. Could not delete {} in {}", item.name, loc.describe())
                            })?;
                        }
                        Ok(())
                    }, |s, result, cx| {
                        s.deleting = None;
                        s.refresh_result(result, cx);
                    }, cx);
                    cx.notify();
                });
            }, w, cx,
        );
    }

    pub(super) fn rename(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let pane = &self.panes[self.active];
        let Some(loc) = pane.location.clone() else {
            return;
        };
        let selection = pane.selection();
        if selection.len() != 1 || selection[0].kind == Kind::Bucket {
            return self.warn("Select one file or folder to rename", cx);
        }
        let item = selection.into_iter().next().unwrap();
        let name = item.name.clone();
        let title = if item.kind == Kind::Folder {
            "Rename folder"
        } else {
            "Rename file"
        };
        let label = if matches!(loc, Location::S3(..)) {
            "New name · objects are copied then removed from the old path"
        } else {
            "New name"
        };
        Self::prompt(title, label, &name, "Rename", w, cx, move |s, value, cx| {
            validate_name(&value)?;
            ensure!(value != item.name, "Choose a different name");
            let loc = loc.clone();
            let item = item.clone();
            if !matches!(loc, Location::S3(..)) {
                s.task(
                    async move { loc.rename(&item, &value).await },
                    Self::refresh_result,
                    cx,
                );
            } else {
                s.task(
                    crate::plan::rename_remote(loc, item, value),
                    |s, result, cx| match result {
                        Ok(files) => s.enqueue(files, cx),
                        Err(e) => s.error(e, cx),
                    },
                    cx,
                );
            }
            Ok(())
        });
    }

    pub(super) fn share(&mut self, w: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn share_dialog(
        target: crate::inspect::Target,
        version: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
                    el.child(text(format!("Version   {v}")).text_color(rgb(SUB)))
                })
                .child(check("unsigned", "Copy an unsigned object URL", &unsigned))
                .when(!plain, |el| {
                    el.child(field("Expires in minutes · 1 to 10,080", &duration))
                })
                .child(div().text_size(px(13.)).text_color(rgb(SUB)).child(hint));
            d.confirm()
                .width(px(540.))
                .title(text(format!("Share download · {}", target.remote.profile.name)).text_ellipsis_middle())
                .child(body)
                .when(error.get() && !plain, |el| {
                    el.child(text("Enter 1 to 10,080 whole minutes").text_color(rgb(WARN)))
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

    pub(super) fn actions(&self, w: &mut Window, cx: &mut Context<Self>) {
        let weak = cx.weak_entity();
        w.open_dialog(cx, move |d, _, _| {
            let mut list = v_flex().gap_1();
            for action in [
                "Add connection",
                "Open folder",
                "Copy to other pane",
                "Move to other pane",
                "Rename",
                "Properties",
                "Share link",
                "Delete",
                "Settings",
                "Quit",
            ] {
                let weak = weak.clone();
                list = list.child(Button::new(action).label(action).ghost().on_click(
                    move |_, w, cx| {
                        w.close_dialog(cx);
                        let _ = weak.update(cx, |s, cx| match action {
                            "Add connection" => s.connection(None, w, cx),
                            "Open folder" => s.choose_local(s.active, w, cx),
                            "Copy to other pane" => s.copy_selection(false, w, cx),
                            "Move to other pane" => s.copy_selection(true, w, cx),
                            "Rename" => s.rename(w, cx),
                            "Properties" => s.details(w, cx),
                            "Share link" => s.share(w, cx),
                            "Delete" => s.delete(w, cx),
                            "Quit" => s.quit(w, cx),
                            _ => s.preferences(w, cx),
                        });
                    },
                ));
            }
            d.title("Actions").width(px(340.)).child(list)
        });
    }
}
