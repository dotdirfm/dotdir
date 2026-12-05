// A single synchronous function expression. Keep offsets in JS string units.
(name, source) => {
  const start = source.indexOf("{{");
  if (start < 0) return { text: "export {};", spans: [] };
  const end = source.indexOf("}}", start + 2);
  const body = source.slice(start + 2, end < 0 ? undefined : end);
  const prefix = "export {};\n";
  return {
    text: prefix + body,
    spans: body.length ? [[start + 2, prefix.length, body.length]] : []
  };
}
