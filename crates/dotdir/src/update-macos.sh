set -eu
PATH=/usr/bin:/bin:/usr/sbin:/sbin
export PATH
while kill -0 "$DD_PID" 2>/dev/null; do sleep 1; done
actual=$(shasum -a 256 < "$DD_PACKAGE")
test "${actual%% *}" = "$DD_SHA256"
stage=$(mktemp -d "$(dirname "$DD_TARGET")/.dotdir-update.XXXXXXXX")
mount="$stage/image"
new="$stage/new.app"
old="$stage/previous.app"
mounted=false
cleanup() {
  if "$mounted"; then hdiutil detach "$mount" || return; fi
  if [ -d "$old" ] && [ ! -e "$DD_TARGET" ]; then mv "$old" "$DD_TARGET"; fi
  if [ ! -d "$old" ]; then rm -rf "$stage"; fi
}
trap cleanup EXIT
mkdir "$mount"
hdiutil attach -readonly -nobrowse -mountpoint "$mount" "$DD_PACKAGE"
mounted=true
ditto "$mount/DotDir Native.app" "$new"
codesign --verify --deep --strict "$new"
test "$(plutil -extract CFBundleIdentifier raw "$new/Contents/Info.plist")" = dev.dotdir.native
test "$(plutil -extract CFBundleShortVersionString raw "$new/Contents/Info.plist")" = "$DD_VERSION"
test -x "$new/Contents/MacOS/dotdir"
mv "$DD_TARGET" "$old"
mv "$new" "$DD_TARGET"
if ! open "$DD_TARGET"; then
  mv "$DD_TARGET" "$new"
  mv "$old" "$DD_TARGET"
  open "$DD_TARGET"
  exit 1
fi
echo "Previous application retained at $old"
