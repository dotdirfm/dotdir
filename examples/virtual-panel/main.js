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
