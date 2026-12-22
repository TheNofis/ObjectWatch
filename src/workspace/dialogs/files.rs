use super::*;

impl Workspace {
    pub(in crate::workspace) fn create(&self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(loc) = self.panes[self.active].location.clone() else {
            return;
        };
        let title = if loc.is_root() {
            tr(cx, "ow-bucket")
        } else {
            tr(cx, "ow-folder")
        };
        Self::prompt(
            title,
            tr(cx, "ow-name"),
            "",
            tr(cx, "ow-create"),
            w,
            cx,
            move |s, name, cx| {
                validate_name(&name)?;
                let target = loc.clone();
                s.write(
                    loc.profile(),
                    async move { target.create(&name).await },
                    Self::refresh_result,
                    cx,
                );
                Ok(())
            },
        );
    }

    pub(in crate::workspace) fn delete(&mut self, w: &mut Window, cx: &mut Context<Self>) {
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
        let title = match items.as_slice() {
            [item] => match item.kind {
                Kind::Bucket => tr(cx, "ow-delete-bucket"),
                Kind::Folder => tr(cx, "ow-delete-folder"),
                Kind::File => tr(cx, "ow-delete-file"),
            },
            _ => counted(catalog(cx), "ow-delete-many", items.len()).into(),
        };
        let mut details = format!("{}  {}", tr(cx, "ow-from"), loc.describe());
        if let [item] = items.as_slice() {
            details.push_str(&format!("\n\n{}", item.name));
        }
        let recursive =
            matches!(loc, Location::S3(..)) && items.iter().any(|e| e.kind == Kind::Folder);
        let mut warning = if loc.is_root() {
            tr(cx, "ow-only-empty")
        } else if matches!(loc, Location::Local(_)) {
            tr(cx, "ow-local-delete")
        } else if matches!(loc, Location::Files(..)) {
            tr(cx, "ow-server-delete")
        } else {
            tr(cx, "ow-object-delete")
        }
        .to_string();
        self.load_dialog(
            tr(cx, "ow-check-deletion"),
            objectwatch::storage::removals(loc.clone(), items),
            move |_, plan, w, cx| {
                if recursive {
                    let files = plan.iter().filter(|(_, e)| e.kind == Kind::File);
                    let count = files.clone().count();
                    let size = bytes(files.map(|(_, e)| e.size).sum());
                    let mut args = FluentArgs::new();
                    args.set("count", count);
                    args.set("size", size);
                    warning.push(' ');
                    warning.push_str(&tnengine::ui::tr_args(cx, "ow-recursive", &args));
                }
                let plan = Arc::new(plan);
                Self::confirm(
                    title,
                    (warning, details),
                    tr(cx, "ow-delete"),
                    true,
                    w,
                    cx,
                    move |s, _, cx| {
                        if s.deleting.is_some() || s.transfers.closing() {
                            return;
                        }
                        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
                        let flag = stop.clone();
                        let plan = plan.clone();
                        if s.write(
                            loc.profile(),
                            async move { objectwatch::storage::delete(&plan, &flag).await },
                            |s, result, cx| {
                                s.deleting = None;
                                s.refresh_result(result, cx);
                            },
                            cx,
                        ) {
                            s.deleting = Some(stop);
                            cx.notify();
                        }
                    },
                );
            },
            w,
            cx,
        );
    }

    pub(in crate::workspace) fn rename(&mut self, w: &mut Window, cx: &mut Context<Self>) {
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
            tr(cx, "ow-rename-folder")
        } else {
            tr(cx, "ow-rename-file")
        };
        let label = if matches!(loc, Location::S3(..)) {
            tr(cx, "ow-rename-s3")
        } else {
            tr(cx, "ow-new-name")
        };
        Self::prompt(
            title,
            label,
            &name,
            tr(cx, "ow-rename"),
            w,
            cx,
            move |s, value, cx| {
                validate_name(&value)?;
                ensure!(value != item.name, "Choose a different name");
                let target = loc.clone();
                let item = item.clone();
                if !matches!(loc, Location::S3(..)) {
                    s.write(
                        loc.profile(),
                        async move { target.rename(&item, &value).await },
                        Self::refresh_result,
                        cx,
                    );
                } else {
                    s.task(
                        objectwatch::transfer::rename_remote(target, item, value),
                        |s, result, cx| match result {
                            Ok(files) => s.enqueue(files, cx),
                            Err(e) => s.error(e, cx),
                        },
                        cx,
                    );
                }
                Ok(())
            },
        );
    }
}
