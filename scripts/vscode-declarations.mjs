import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createHash } from 'node:crypto';
import assert from 'node:assert/strict';

const root = fileURLToPath(new URL('../', import.meta.url));
const dir = path.join(root, 'target', 'vscode-audit');

// Advance only after the review in docs/vscode-api-audit.md.
export const reviewed = '1.150.0';
assert.equal(
  fs.readFileSync(path.join(root, 'extensions/marketplace/vscode-adapter/vscode-version.txt'), 'utf8').trim(),
  reviewed,
  'Review host compatibility before changing the advertised version',
);
const pins = {
  '1.150.0': '2ed839b15a70a248cea4f01e88310a9d819f8a58ad6a07a1b5b33c09d8310d59',
  '1.105.0': '58a555fc1e70f9c881159c59a18ae35fbbcc9a96123d63c321580f111ea13c29',
  '1.149.0': '1100202846278445e33f466d04d98378408da78cb9a4ec0c941ccecba75b769a',
};
export async function pinned(tag) {
  fs.mkdirSync(dir, {recursive:true});
  assert.ok(Object.hasOwn(pins, tag), "Unknown VS Code declaration version");
  const file = path.join(dir, tag + '.d.ts');
  let bytes;
  if (fs.existsSync(file)) bytes = fs.readFileSync(file);
  else {
    const source = 'src/vscode-dts/vscode.d.ts';
    const download = async url => {
      const response = await fetch(url, { signal: AbortSignal.timeout(30000) });
      if (!response.ok) throw Error(tag + ' download failed ' + response.status);
      return Buffer.from(await response.arrayBuffer());
    };
    try {
      bytes = await download(`https://raw.githubusercontent.com/microsoft/vscode/${tag}/${source}`);
    } catch (error) {
      console.warn('VS Code declarations unavailable from GitHub, trying jsDelivr', error.message);
      bytes = await download(`https://cdn.jsdelivr.net/gh/microsoft/vscode@${tag}/${source}`);
    }
  }
  assert.equal(
    createHash('sha256').update(bytes).digest('hex'),
    pins[tag],
    file + ' checksum mismatch',
  );
  if (!fs.existsSync(file)) fs.writeFileSync(file, bytes);
  return file;
}
