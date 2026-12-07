export function quickIcon(icon) {
  if (!icon) return undefined;
  const file = uri => typeof uri === 'string' ? uri : uri?.scheme === 'file' ? uri.fsPath : undefined;
  return {name:icon.id, light:file(icon.light ?? icon), dark:file(icon.dark ?? icon)};
}
