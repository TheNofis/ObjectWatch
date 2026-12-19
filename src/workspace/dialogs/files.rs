use super::*;

impl Workspace {
    pub(in crate::workspace) fn create(&self, w: &mut Window, cx: &mut Context<Self>) {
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
            let target = loc.clone();
            s.write(
                loc.profile(),
                async move { target.create(&name).await },
                Self::refresh_result,
                cx,
            );
            Ok(())
        });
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
            "Checking items to delete…", objectwatch::storage::removals(loc.clone(), items),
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
                    if s.deleting.is_some() || s.transfers.closing() { return; }
                    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
                    let flag = stop.clone();
                    let plan = plan.clone();
                    if s.write(loc.profile(), async move {
                        objectwatch::storage::delete(&plan, &flag).await
                    }, |s, result, cx| {
                        s.deleting = None;
                        s.refresh_result(result, cx);
                    }, cx) {
                        s.deleting = Some(stop);
                        cx.notify();
                    }
                });
            }, w, cx,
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
        });
    }
}
