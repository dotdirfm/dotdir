use super::*;

impl DotDir {
    pub(super) fn run_file_operation(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(directory) = self.directory(self.active) else {
            return;
        };
        let sources: Vec<_> = if matches!(id, "copy-cursor" | "rename-move") {
            directory
                .focused()
                .filter(|e| !e.parent)
                .map(|e| e.path.clone())
                .into_iter()
                .collect()
        } else {
            directory.selected().into_iter().map(|e| e.path).collect()
        };
        if sources.is_empty() {
            return;
        }
        let from_archive = matches!(directory.path, Location::Archive { .. });
        let from_remote = matches!(&directory.path, Location::Provider(path)
            if self.filesystems.is_remote(path));
        if matches!(id, "trash" | "delete-permanently") {
            let description = crate::tr!(
                "file-ops-run-file-operation-item-s-from",
                count = sources.len(),
                path = directory.path.display().to_string()
            );
            let (kind, title, description) = if from_archive {
                (
                    PromptKind::DeleteArchive(sources),
                    tr_static!("file-ops-run-file-operation-delete-archive-entries"),
                    crate::tr!(
                        "file-ops-run-file-operation-selected-entries-will-be-permanently-removed",
                        description = description.to_string()
                    ),
                )
            } else if from_remote {
                (
                    PromptKind::DeleteRemote(sources),
                    tr_static!("file-ops-run-file-operation-delete-remote-entries"),
                    crate::tr!(
                        "file-ops-run-file-operation-selected-entries-and-their-contents-will",
                        description = description.to_string()
                    ),
                )
            } else {
                let permanent = id == "delete-permanently";
                let description = if permanent {
                    let target = if sources.len() == 1 {
                        sources[0].display()
                    } else {
                        description
                    };
                    crate::tr!(
                        "file-ops-run-file-operation-permanently-delete-this-bypasses-the",
                        target = target.to_string()
                    )
                } else {
                    description
                };
                let paths = sources
                    .into_iter()
                    .filter_map(|path| path.local().map(Path::to_path_buf))
                    .collect();
                (
                    PromptKind::RemoveLocal { paths, permanent },
                    if permanent {
                        tr_static!("file-ops-run-file-operation-delete-permanently")
                    } else {
                        tr_static!("file-ops-run-file-operation-move-to-trash")
                    },
                    description,
                )
            };
            self.prompt(kind, title, description, String::new(), window, cx);
        } else {
            let archive_destination = self
                .opposite_archive_destination()
                .cloned()
                .filter(|_| !from_remote);
            let opposite = self.pane_location(1 - self.active);
            let upload_destination = match &opposite {
                Location::Provider(path)
                    if !from_archive && self.filesystems.can_upload_to(path) =>
                {
                    Some(opposite.clone())
                }
                _ => None,
            };
            let destination = archive_destination
                .or(upload_destination)
                .or_else(|| opposite.local().map(Location::from));
            let from = directory.path.clone();
            let single = matches!(id, "copy-cursor" | "rename-move");
            self.prompt_file_transfer(
                matches!(id, "move" | "rename-move"),
                sources,
                &from,
                if single {
                    Some(from.clone())
                } else {
                    destination
                },
                single,
                window,
                cx,
            );
        }
    }
}
