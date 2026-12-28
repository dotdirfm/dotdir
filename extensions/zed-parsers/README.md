# Optional Tree-sitter parsers

These standalone downloads accompany the Zed catalog importer. They stay outside the desktop executable. Each ZIP contains the module, original source tarball, notice and build script. DotDir verifies both the archive and parser hashes. The Rust host only loads the WebAssembly module through Tree-sitter.

- Just uses Anshuman Medhi’s tree-sitter-just at bb0c898, under the repository’s Apache-2.0 LICENSE.
- Nginx uses Jonathan Coole’s tree-sitter-nginx at 9413233. Follow the repository’s LICENSE.md (GPL-3.0-or-later). Its package metadata says MIT. The download includes the full GPL and corresponding source.

To reproduce, use Zig 0.15.2 and Rust 1.100.0 on macOS arm64 with Info-ZIP. Run `bash build.sh just` or `bash build.sh nginx` here or from the extracted bundle. The script uses the included sources when available and verifies the upstream SHA-256 before compilation. Only objects rebuilt from the C files are linked.
