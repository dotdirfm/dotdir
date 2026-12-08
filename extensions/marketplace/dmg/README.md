# DMG Images

Browse an Apple disk image without mounting it. Press **Enter** on a DMG, then use
**F3** to preview a file or **F5** to copy it out. The image stays read-only.

Install a recent **7-Zip executable** (`7zz` or `7z`) on PATH. On macOS, run `brew
install sevenzip`. The separate 7-Zip Archives extension handles `.7z` files and does
not supply this executable.

Allow temporary space for a copy of the image. Filesystem support depends on the
decoder. Encrypted images, links and alternate streams are unsupported.
