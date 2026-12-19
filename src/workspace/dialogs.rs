use super::*;
use gpui_component::button::ButtonVariant;
use gpui_component::{
    checkbox::Checkbox,
    dialog::DialogButtonProps,
    input::{Input, InputState},
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

fn input(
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
fn field(label: &'static str, state: &Entity<InputState>) -> Div {
    v_flex()
        .flex_1()
        .min_w_0()
        .gap_1()
        .child(text(label).text_color(rgb(SUB)).text_size(px(13.)))
        .child(Input::new(state).accessibility_id(label))
}
fn check(id: &'static str, label: &'static str, flag: &Rc<Cell<bool>>) -> Checkbox {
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
        message: String,
        accept: &'static str,
        danger: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
        on_ok: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let weak = cx.weak_entity();
        let title = title.into();
        let on_ok = Rc::new(on_ok);
        w.open_alert_dialog(cx, move |d, _, _| {
            let weak = weak.clone();
            let on_ok = on_ok.clone();
            d.confirm()
                .width(px(490.))
                .title(title.clone())
                .description(message.clone())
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
                .title(title.clone())
                .child(field(label, &state))
                .when(!msg.is_empty(), |el| {
                    el.child(div().text_color(rgb(WARN)).child(msg))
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

    pub(super) fn connection(
        &mut self,
        edit: Option<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let original = edit
            .map(|i| self.settings.profiles[i].clone())
            .unwrap_or_default();
        let fields = [
            input(&original.name, "Studio", false, w, cx),
            input(
                &original.endpoint,
                "Leave blank for Amazon S3",
                false,
                w,
                cx,
            ),
            input(&original.region, "AWS default", false, w, cx),
            input(&original.bucket, "List all buckets", false, w, cx),
            input(
                &original.aws_profile,
                "Default credential chain",
                false,
                w,
                cx,
            ),
            input(
                "",
                if original.stored_key {
                    "Keep saved keys"
                } else {
                    "Access key ID"
                },
                false,
                w,
                cx,
            ),
            input("", "Secret access key", true, w, cx),
            input("", "Optional temporary token", true, w, cx),
        ];
        let weak = cx.weak_entity();
        let path_style = Rc::new(Cell::new(original.path_style));
        let remember = Rc::new(Cell::new(original.stored_key || edit.is_none()));
        let error = Rc::new(RefCell::new(String::new()));
        w.open_alert_dialog(cx, move |d, w, _| {
            let fields = fields.clone();
            let weak = weak.clone();
            let path_style = path_style.clone();
            let remember = remember.clone();
            let original = original.clone();
            let error = error.clone();
            let msg = error.borrow().clone();
            let body = v_flex()
                .id("connection-fields")
                .overflow_y_scroll()
                .gap_3()
                .max_h(w.viewport_size().height - px(218.))
                .child(
                    h_flex()
                        .gap_3()
                        .child(field("Connection name", &fields[0]))
                        .child(field("Region", &fields[2])),
                )
                .child(field("S3 endpoint", &fields[1]))
                .child(field("Starting bucket", &fields[3]))
                .child(check("path-style", "Use path-style URLs", &path_style))
                .child(field(
                    "AWS profile · shared credentials, SSO or role",
                    &fields[4],
                ))
                .child(
                    h_flex()
                        .gap_3()
                        .child(field("Access key ID", &fields[5]))
                        .child(field("Secret access key", &fields[6])),
                )
                .child(field("Session token", &fields[7]))
                .child(check(
                    "remember",
                    "Save access keys in the system keychain",
                    &remember,
                ))
                .when(!msg.is_empty(), |el| {
                    el.child(div().text_color(rgb(WARN)).child(msg))
                });
            d.confirm()
                .width(px(554.))
                .title(if edit.is_some() {
                    "Edit connection"
                } else {
                    "Add connection"
                })
                .child(body)
                .when_some(edit, |el, i| {
                    let weak = weak.clone();
                    el.child(
                        Button::new("remove-profile")
                            .danger()
                            .small()
                            .label("Remove connection…")
                            .on_click(move |_, w, cx| {
                                w.close_dialog(cx);
                                let _ = weak.update(cx, |s, cx| s.remove_profile(i, w, cx));
                            }),
                    )
                })
                .button_props(DialogButtonProps::default().ok_text("Connect"))
                .on_ok(move |_, w, cx| {
                    let [
                        name,
                        endpoint,
                        region,
                        bucket,
                        aws_profile,
                        access,
                        secret,
                        token,
                    ] = fields
                        .each_ref()
                        .map(|f| f.read(cx).value().trim().to_owned());
                    let has_keys = !access.is_empty() || !secret.is_empty() || !token.is_empty();
                    let profile = Profile {
                        id: if original.id.is_empty() {
                            uuid::Uuid::new_v4().to_string()
                        } else {
                            original.id.clone()
                        },
                        name,
                        endpoint,
                        region,
                        bucket,
                        aws_profile,
                        path_style: path_style.get(),
                        stored_key: remember.get() && (has_keys || original.stored_key),
                    };
                    let result = weak.update(cx, |s, cx| -> Result<()> {
                        profile.validate()?;
                        ensure!(
                            !s.settings.profiles.iter().any(|p| p.id != profile.id
                                && p.name.eq_ignore_ascii_case(&profile.name)),
                            "This connection name is already in use"
                        );
                        ensure!(
                            !has_keys
                                || (profile.aws_profile.is_empty()
                                    && !access.is_empty()
                                    && !secret.is_empty()),
                            "Use an AWS profile or enter both keys"
                        );
                        ensure!(
                            !profile.stored_key
                                || has_keys
                                || original.endpoint == profile.endpoint,
                            "Re-enter keys for the new endpoint"
                        );
                        ensure!(
                            has_keys
                                || !original.stored_key
                                || profile.stored_key
                                || !profile.aws_profile.is_empty(),
                            "Re-enter keys to use them for this session only"
                        );
                        let keys = has_keys.then_some(Keys {
                            access,
                            secret,
                            token,
                        });
                        let side = if s.panes[1].location.is_none() {
                            1
                        } else {
                            s.active
                        };
                        s.store_profile(profile, keys, side, cx);
                        Ok(())
                    });
                    if let Ok(Err(e)) = result {
                        *error.borrow_mut() = format!("{e:#}");
                        w.refresh();
                        return false;
                    }
                    true
                })
        });
    }

    fn remove_profile(&self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        let p = self.settings.profiles[i].clone();
        Self::confirm(
            "Remove connection?",
            format!(
                "Forget {} and its bookmarks on this computer? Remote objects will stay in place.",
                p.name
            ),
            "Remove",
            true,
            w,
            cx,
            move |s, _, cx| {
                let mut next = s.settings.clone();
                next.profiles.retain(|v| v.id != p.id);
                next.bookmarks
                    .retain(|m| !matches!(m,Bookmark::Remote{profile,..} if profile==&p.id));
                if s.save(next, cx) {
                    s.disconnect(&p.id);
                    if p.stored_key {
                        s.forget_key(p.key_id(), cx);
                    }
                }
            },
        );
    }

    fn disconnect(&mut self, id: &str) {
        self.remotes.remove(id);
        self.buckets.remove(id);
        let keep = |l: &Location| !matches!(l,Location::S3(r,..) if r.profile.id==id);
        self.recent.retain(keep);
        for pane in &mut self.panes {
            pane.back.retain(keep);
            if pane.location.as_ref().is_some_and(|l| !keep(l)) {
                *pane = Pane {
                    generation: pane.generation + 1,
                    ..Pane::default()
                };
            }
        }
    }

    fn forget_key(&self, id: String, cx: &mut Context<Self>) {
        let task = cx.delete_credentials(&id);
        cx.spawn(async move |this, cx| {
            if let Err(e) = task.await {
                let _ = this.update(cx, |s, cx| {
                    s.error(format!("Could not remove keychain entry: {e}"), cx)
                });
            }
        })
        .detach();
    }

    fn store_profile(
        &mut self,
        p: Profile,
        keys: Option<Keys>,
        side: usize,
        cx: &mut Context<Self>,
    ) {
        if keys.is_some() && !p.stored_key {
            self.connect(p, keys, side, None, cx);
            return;
        }
        let write = keys.map(|keys| {
            cx.write_credentials(
                &p.key_id(),
                "s3",
                &serde_json::to_vec(&keys).expect("serializing strings"),
            )
        });
        cx.spawn(async move |this,cx|{
            if let Some(write)=write && let Err(e)=write.await{
                let _=this.update(cx,|s,cx|s.error(format!("Keychain unavailable: {e}. Uncheck Save access keys for a session-only connection."),cx));
                return
            }
            let _=this.update(cx,|s,cx|{
                let mut next=s.settings.clone();
                let mut old_key=None;
                if let Some(prev)=next.profiles.iter_mut().find(|old|old.id==p.id){
                    if prev.stored_key && (!p.stored_key || prev.key_id()!=p.key_id()) {old_key=Some(prev.key_id())}
                    *prev=p.clone();
                } else {
                    next.profiles.push(p.clone());
                }
                if s.save(next,cx) {
                    if let Some(key)=old_key{s.forget_key(key,cx)}
                    s.disconnect(&p.id);
                    s.open_profile(p,side,None,cx);
                }
            });
        }).detach()
    }

    pub(super) fn open_profile(
        &mut self,
        p: Profile,
        side: usize,
        target: Option<(String, String)>,
        cx: &mut Context<Self>,
    ) {
        if let Some(remote) = self.remotes.get(&p.id) {
            let (bucket, prefix) = target.unwrap_or((p.bucket, String::new()));
            self.navigate(side, Location::S3(remote.clone(), bucket, prefix), cx);
        } else if p.stored_key {
            let read = cx.read_credentials(&p.key_id());
            self.notice = Some(("Reading system keychain…".into(), false));
            cx.notify();
            cx.spawn(async move |this, cx| {
                let result = read.await.and_then(|v| {
                    let (_, bytes) = v.context(
                        "No credentials in the keychain. Edit the connection to add keys.",
                    )?;
                    Ok(serde_json::from_slice(&bytes)?)
                });
                let _ = this.update(cx, |s, cx| match result {
                    Ok(keys) => s.connect(p, Some(keys), side, target, cx),
                    Err(err) => s.error(err, cx),
                });
            })
            .detach();
        } else {
            self.connect(p, None, side, target, cx)
        }
    }

    fn connect(
        &mut self,
        p: Profile,
        keys: Option<Keys>,
        side: usize,
        target: Option<(String, String)>,
        cx: &mut Context<Self>,
    ) {
        self.notice = Some((format!("Connecting to {}…", p.name), false));
        cx.notify();
        self.task(
            async move {
                let client = p.connect(keys).await?;
                Ok(Arc::new(Remote { client, profile: p }))
            },
            move |s, result, cx| match result {
                Ok(remote) => {
                    let profile = &remote.profile;
                    let (bucket, prefix) =
                        target.unwrap_or_else(|| (profile.bucket.clone(), String::new()));
                    if !bucket.is_empty() {
                        s.buckets.insert(profile.id.clone(), vec![bucket.clone()]);
                    }
                    s.remotes.insert(profile.id.clone(), remote.clone());
                    s.notice = None;
                    s.navigate(side, Location::S3(remote, bucket, prefix), cx);
                }
                Err(err) => s.error(err, cx),
            },
            cx,
        )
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
            Location::S3(_, b, p) => ("Bucket and prefix", format!("{b}/{p}")),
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
                    Location::S3(r, ..) => {
                        let mut loc = Location::S3(r.clone(), String::new(), String::new());
                        for name in value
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

    pub(super) fn filter(&self, side: usize, w: &mut Window, cx: &mut Context<Self>) {
        Self::prompt(
            "Filter this folder",
            "Name contains",
            &self.panes[side].filter,
            "Apply",
            w,
            cx,
            move |s, value, cx| {
                s.panes[side].filter = value;
                s.reload(side, cx);
                Ok(())
            },
        );
    }

    pub(super) fn recent(&self, w: &mut Window, cx: &mut Context<Self>) {
        let recent = self.recent.clone();
        let weak = cx.weak_entity();
        w.open_dialog(cx, move |d, _, _| {
            let mut list = v_flex().gap_1();
            for (i, loc) in recent.iter().enumerate() {
                let weak = weak.clone();
                let loc = loc.clone();
                list = list.child(
                    Button::new(("place", i))
                        .ghost()
                        .label(loc.describe())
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
            return self.error("Select an item to delete", cx);
        }
        let summary = if items.len() == 1 {
            items[0].name.clone()
        } else {
            format!("{} selected items", items.len())
        };
        Self::confirm(
            "Delete permanently?",
            format!(
                "Delete {summary} from {}? Only empty folders and empty buckets can be removed here.",
                loc.describe()
            ),
            "Delete",
            true,
            w,
            cx,
            move |s, _, cx| {
                let loc = loc.clone();
                let items = items.clone();
                s.task(
                    async move {
                        for item in items {
                            loc.remove(&item)
                                .await
                                .with_context(|| format!("Could not delete {}", item.name))?;
                        }
                        Ok(())
                    },
                    Self::refresh_result,
                    cx,
                );
            },
        );
    }

    pub(super) fn rename(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let pane = &self.panes[self.active];
        let Some(loc) = pane.location.clone() else {
            return;
        };
        let selection = pane.selection();
        if selection.len() != 1 || selection[0].kind != Kind::File {
            return self.error("Select one file to rename", cx);
        }
        let item = selection[0].clone();
        Self::prompt(
            "Rename file",
            "New name",
            &item.name.clone(),
            "Rename",
            w,
            cx,
            move |s, value, cx| {
                validate_name(&value)?;
                ensure!(value != item.name, "Choose a different name");
                let mut task = Transfer::new(loc.clone(), item.clone(), loc.clone());
                task.name = value;
                task.move_source = true;
                s.enqueue(vec![task], cx);
                Ok(())
            },
        );
    }

    pub(super) fn share(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let pane = &self.panes[self.active];
        let selection = pane.selection();
        if !matches!(pane.location, Some(Location::S3(..)))
            || selection.len() != 1
            || selection[0].kind != Kind::File
        {
            return self.error("Choose one remote file to share", cx);
        }
        let loc = pane.location.clone().unwrap();
        let name = selection[0].name.clone();
        Self::prompt(
            format!("Share {name}"),
            "Expires in minutes · 1 to 10,080",
            "60",
            "Copy temporary link",
            w,
            cx,
            move |s, value, cx| {
                let minutes = value
                    .trim()
                    .parse::<u64>()
                    .context("Enter a duration in whole minutes")?;
                ensure!(
                    (1..=10080).contains(&minutes),
                    "Choose a duration between 1 minute and 7 days"
                );
                let loc = loc.clone();
                let name = name.clone();
                s.task(
                    async move { loc.link(&name, minutes * 60).await },
                    |s, result, cx| match result {
                        Ok(url) => {
                            cx.write_to_clipboard(ClipboardItem::new_string(url));
                            s.notice =
                                Some(("Temporary download link copied to clipboard".into(), false));
                        }
                        Err(err) => s.error(err, cx),
                    },
                    cx,
                );
                Ok(())
            },
        );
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

    pub(super) fn details(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let pane = &self.panes[self.active];
        let Some(loc) = pane.location.clone() else {
            return;
        };
        let selection = pane.selection();
        if selection.len() != 1 {
            return self.error("Choose one item to view its properties", cx);
        }
        let item = selection[0].clone();
        let desc = format!(
            "{}\n{}\n{}",
            loc.describe(),
            if item.kind == Kind::File {
                bytes(item.size)
            } else {
                String::new()
            },
            item.etag
                .as_ref()
                .map(|s| format!("ETag  {s}"))
                .unwrap_or_default()
        );
        w.open_alert_dialog(cx, move |d, _, _| {
            d.title(item.name.clone()).description(desc.clone())
        });
    }
}
