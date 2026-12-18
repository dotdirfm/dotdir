# Panel and editor visual checks

On macOS 26 arm64 with a Metal display, use a virtual environment with Pillow
11.3.0. Run `cargo test --locked -p dotdir --lib` and
`python3 scripts/visual/check.py`. The manual **Panel and editor visual checks**
workflow stores expected, actual, shifted control and magenta diff PNGs in the
visual-macos-26-arm64 artifact. The display must support Metal readback.

Each locale and theme runs twice in fresh processes. The fixture uses Menlo,
system CJK fallback, a 224 × 158 point crop at 2× scale, the production row
frame, caption, gutter and editor, and fixed data. The editor is read-only and
unfocused. No blinking caret, timestamps, animations or user settings enter
the crop. Inlay label interactions are checked in the desktop semantic suite.
A pixel differs if any RGB channel changes by more than 12. The maximum is
40 such pixels per crop. A one-row vertical shift must fail every time.

For an intentional change inspect both renders, the diff, clipping at the
right edge, deletion strike, gutter spacing and hint placement. Copy only
the reviewed actual PNGs from target/visual into this platform's directory
under their original baseline names. Include the reason and before/after
crops in the PR for a second review. Rerun the checks. Never update
baselines automatically or share them between platforms.
