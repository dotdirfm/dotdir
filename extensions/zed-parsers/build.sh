#!/bin/bash
# Build the independent parser distributions from the pinned upstream archives.
set -euo pipefail
out=$(cd "$(dirname "$0")" && pwd)
linker="$(rustc --print sysroot)/lib/rustlib/$(rustc -vV | sed -n 's/^host: //p')/bin/gcc-ld/wasm-ld"
build() (
    name=$1
    url=$2
    sha=$3
    work=$(mktemp -d)
    cd "$work"
    mkdir bundle source
    if [[ -f "$out/parser.tar.gz" ]]; then
        cp "$out/parser.tar.gz" bundle/
    else
        curl --fail --location "$url" -o bundle/parser.tar.gz
    fi
    echo "$sha  bundle/parser.tar.gz" | shasum -a 256 -c -
    tar xzf bundle/parser.tar.gz -C source --strip-components=1
    cd source
    objects=()
    for file in src/*.c; do
        obj="$(basename "$file" .c).o"
        zig cc -target wasm32-wasi -Os -UNDEBUG -Isrc -fPIC -fvisibility=hidden -c "$file" -o "$obj"
        objects+=("$obj")
    done
    "$linker" -shared -Bsymbolic --no-entry --export="tree_sitter_$name" --allow-undefined -o ../bundle/parser.wasm "${objects[@]}"
    cd ../bundle
    cp "$out/build.sh" .
    if [[ "$name" == nginx ]]; then
        cat ../source/LICENSE.md "$out/GPL-3.0.txt" > parser.LICENSE
        cp "$out/GPL-3.0.txt" .
    else
        cp ../source/LICENSE parser.LICENSE
    fi
    printf '%s\nBuilt from unmodified C sources with Zig 0.15.2 and Rust 1.100.0 on macOS ARM64.\nRebuild with bash build.sh %s\n' "$url" "$name" > parser.SOURCE
    chmod 644 ./*
    TZ=UTC touch -t 202501010000 ./*
    cd ..
    LC_ALL=C TZ=UTC zip -q -X -0 "$name.zip" bundle/*
    cp "$name.zip" "$out/"
    shasum -a 256 "$name.zip" bundle/parser.wasm
)
case "$1" in
    just) build just https://codeload.github.com/IndianBoy42/tree-sitter-just/tar.gz/bb0c898a80644de438e6efe5d88d30bf092935cd a29dfac61663211dbacb357ab253f5706dd59a5d4c478ab6c86552720c9263d9 ;;
    nginx) build nginx https://gitlab.com/joncoole/tree-sitter-nginx/-/archive/9413233132d1787aa8d7e8f295ee20b55ba991de/tree-sitter-nginx-9413233132d1787aa8d7e8f295ee20b55ba991de.tar.gz 66ac13b849a9747e47cadb8fa69baa88e9fbac9f7cf4839ada70d1243e75b852 ;;
    *) exit 2 ;;
esac
