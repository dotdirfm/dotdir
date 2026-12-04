set -eu
original_path=$PATH
PATH=/usr/bin:/bin
export PATH
while kill -0 "$DD_PID" 2>/dev/null; do sleep 1; done
stage=$(mktemp -d "$(dirname "$DD_TARGET")/.dotdir-update.XXXXXXXX")
trap 'rm -f "$stage/new"' EXIT
cp "$DD_PACKAGE" "$stage/new"
if command -v sha256sum >/dev/null; then
  actual=$(sha256sum < "$stage/new")
else
  actual=$(shasum -a 256 < "$stage/new")
fi
test "${actual%% *}" = "$DD_SHA256"
chmod 755 "$stage/new"
cp -p "$DD_TARGET" "$stage/previous"
mv -f "$stage/new" "$DD_TARGET"
echo "Previous AppImage retained at $stage/previous"
unset DD_PID DD_PACKAGE DD_SHA256 DD_VERSION
PATH=$original_path
exec "$DD_TARGET"
