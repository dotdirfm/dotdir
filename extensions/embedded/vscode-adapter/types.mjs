import { copyFile, mkdir } from 'node:fs/promises';
import { pinned, reviewed } from '../../../scripts/vscode-declarations.mjs';

await mkdir('.types', { recursive: true });
await copyFile(await pinned(reviewed), '.types/vscode.d.ts');
