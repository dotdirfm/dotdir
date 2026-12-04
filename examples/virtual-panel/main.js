// Review marks live for the lifetime of this extension instance.
const reviewed = new Set();

dotdir.registerVirtualPanel("review", "Review selected files", {
  provideRows(context, event) {
    if (event.type === "action" && event.id === "toggle") {
      for (const path of event.selected) {
        if (reviewed.has(path)) reviewed.delete(path);
        else reviewed.add(path);
      }
    }
    return {
      description: context.path,
      columns: [{ label: "File", width: 3 }, { label: "Bytes" }, { label: "Reviewed" }],
      rows: context.selected.map(file => ({
        id: file.path, fileRef: file.fileRef,
        icon: reviewed.has(file.path) ? "check" : (file.directory ? "folder" : "file"),
        color: reviewed.has(file.path) ? "gitDecoration.addedResourceForeground" : "foreground",
        actions: [{ id: "toggle", label: reviewed.has(file.path) ? "Mark unreviewed" : "Mark reviewed" }],
        cells: [file.name, file.directory ? "—" : file.size, reviewed.has(file.path) ? "Yes" : "No"]
      })),
      actions: [{ id: "toggle", label: "Toggle reviewed" }],
      defaultAction: "toggle"
    };
  }
});

dotdir.registerCommand("clear", "Clear review marks", () => {
  reviewed.clear();
  dotdir.refreshVirtualPanel("review");
  return { message: "Review marks cleared" };
});

// Follow the file selection while this tab is visible. Waiting yields the
// QuickJS worker so other extensions can respond independently.
dotdir.registerVirtualPanel("live", "Live selection", {
  async provideRows(context) {
    await dotdir.sleep(100);
    return {
      description: context.path + " · Updated " + new Date().toISOString(),
      refreshIntervalMs: 1000,
      columns: [{ label: "File", width: 3 }, { label: "Bytes" }],
      rows: context.selected.map(file => ({
        id: file.path,
        fileRef: file.fileRef,
        icon: file.directory ? "folder" : "file",
        cells: [file.name, file.directory ? "—" : file.size]
      }))
    };
  }
});
