#!/bin/sh
# Exercise the packaged protocol in a disposable, encrypted loopback share.
set -eu
cd "$(dirname "$0")/.."
cargo test --locked -p dotdir-remote --features smb --test provider --no-run
server=$(docker run -d --rm -p 127.0.0.1::445 alpine:3.22@sha256:49340b346798875b5592e5d420241f2f9cfba5f47e62ebb1446a1b34734e898f sleep 300)
trap 'docker rm -f "$server" >/dev/null 2>&1 || true' EXIT
trap 'exit 1' INT TERM
password=$(openssl rand -hex 16)
printf '%s\n' "$password" | docker exec -i "$server"  sh -ec '
apk add --no-cache samba-server samba-common-tools >/dev/null
adduser -D dotdir
mkdir /data
chown dotdir /data
cat >/etc/samba/smb.conf <<EOF
[global]
server min protocol = SMB3_11
server max protocol = SMB3_11
smb encrypt = required
map to guest = Never
server role = standalone server
disable netbios = yes
[fixture]
path = /data
read only = no
valid users = dotdir
EOF
read -r password
printf "%s\\n%s\\n" "$password" "$password" | smbpasswd -a -s dotdir
unset password
smbd -D
'
attempt=0
until docker exec "$server" sh -c 'test -s /run/samba/smbd.pid' 2>/dev/null; do
    attempt=$((attempt+1))
    [ "$attempt" -lt 90 ] || exit 1
    sleep 1
done
endpoint=$(docker port "$server" 445/tcp)
DOTDIR_TEST_SMB_SECRET=$password DOTDIR_TEST_SMB_PORT=${endpoint##*:} \
    cargo test --locked -p dotdir-remote --features smb --test provider smb_upload_seek_and_rename -- --ignored
docker exec "$server" sh -c 'test -z "$(ls -A /data)"'
