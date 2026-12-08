import type { Uri, ThemeIcon } from "vscode";

type FileIcon = string | Pick<Uri, "scheme" | "fsPath">;
type Icon = FileIcon | Pick<ThemeIcon, "id"> | { light: FileIcon; dark: FileIcon };

function file(uri: FileIcon) {
  return typeof uri === "string" ? uri : uri?.scheme === "file" ? uri.fsPath : undefined;
}

export function quickIcon(icon?: Icon) {
  if (!icon) return undefined;
  if (typeof icon === "object" && "id" in icon)
    return { name: icon.id, light: undefined, dark: undefined };
  if (typeof icon === "object" && "light" in icon)
    return { name: undefined, light: file(icon.light), dark: file(icon.dark) };
  return { name: undefined, light: file(icon), dark: file(icon) };
}
