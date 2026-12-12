# Image and video implementation

The embedded viewer declares its priority and file extensions in
`extensions/embedded/image-viewer/extension.yaml`. The desktop selects the
highest-priority matching registration, including patterns contributed by
QuickJS extensions through `dotdir.registerViewer` with the `media` renderer.

- The desktop owns location access, gallery navigation, file watches and
  presentation. Each new read cancels the previous request and advances the
  preview generation. A late completion cannot replace a newer image.
- The linked `dotdir-image-viewer` library accepts readers and returns BGRA
  frames for PNG, JPEG, GIF, BMP, WebP, ICO and TIFF. It preserves EXIF
  orientation and animation delays. Retained frame pixels are limited to
  256 MiB per preview. Virtual images also respect the storage preview limit.
- GPUI renders SVG. macOS uses the system decoder for AVIF and an embedded
  `AVPlayerView` for video. On Windows and Linux the provider owns the libmpv
  worker. The desktop supplies a seekable file and the profile directory,
  displays frames and sends playback controls.

The software rendering surface is limited to 960 × 540 for preview performance.
The libmpv backend also accepts MKV, AVI, MPEG, WMV and FLV. Codec support
depends on the installed playback backend.

The libmpv runtime is installed separately. On Windows, use a matching
`libmpv-2.dll` next to the executable or in the DotDir profile; on Linux, install
the package that provides `libmpv.so.2`. Set `DOTDIR_LIBMPV` to an absolute library
path to override discovery. When playback is unavailable, local files can be
opened externally.

[Apple’s native playback component](https://developer.apple.com/documentation/avkit/avplayerview).
