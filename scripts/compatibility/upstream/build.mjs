import { createRequire } from "node:module";
import { resolve, join } from "node:path";
import { fileURLToPath } from "node:url";

const repo = fileURLToPath(new URL("../../../", import.meta.url));
const { build } = createRequire(join(repo, "extensions/marketplace/vscode-adapter/package.json"))(
  "esbuild",
);
const source = resolve(process.argv[2]),
  out = resolve(process.argv[3]);
await build({
  entryPoints: [fileURLToPath(new URL("upstream.ts", import.meta.url))],
  outfile: join(out, "upstream.mjs"),
  bundle: true,
  platform: "node",
  target: "node24",
  format: "esm",
  alias: { vs: join(source, "src/vs") },
  packages: "external",
  tsconfigRaw: {
    compilerOptions: { experimentalDecorators: true, useDefineForClassFields: false },
  },
  logLimit: 3,
});
