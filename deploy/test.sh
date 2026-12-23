#!/bin/bash
# Checks the Raspberry Pi package without a Raspberry Pi. Needs qemu-user and libc6-arm64-cross.
set -euo pipefail

package=$1
unpacked=$(mktemp -d)
trap 'rm -rf "$unpacked"' EXIT

fail() {
  echo "FAIL: $1" >&2
  exit 1
}

[ "$(dpkg-deb -f "$package" Architecture)" = arm64 ] || fail "it is for a 64-bit Raspberry Pi"
dpkg-deb -R "$package" "$unpacked"

# Raspberry Pi OS 12 (Bookworm) has glibc 2.36.
newest=$(grep -aoE 'GLIBC_2\.[0-9]+' "$unpacked/usr/bin/kittycam" | sort -uV | tail -1)
[ "$(printf '%s\nGLIBC_2.36\n' "$newest" | sort -V | tail -1)" = GLIBC_2.36 ] ||
  fail "it needs $newest, which Raspberry Pi OS 12 does not have"

[ "$(cat "$unpacked/DEBIAN/conffiles")" = /etc/kittycam.conf ] || fail "updates keep the settings"
[ "$(stat -c %a "$unpacked/etc/kittycam.conf")" = 600 ] || fail "the settings are private"

# systemd only warns about misspelt settings, so any remark about this file is a failure.
sed "s#=/usr/bin/#=$unpacked/usr/bin/#" "$unpacked/usr/lib/systemd/system/kittycam.service" \
  >"$unpacked/kittycam.service"
remarks=$(systemd-analyze verify --man=no "$unpacked/kittycam.service" 2>&1 || true)
[[ $remarks != *kittycam.service* ]] || fail "the service file is not valid: $remarks"

kittycam=(qemu-aarch64 -L /usr/aarch64-linux-gnu "$unpacked/usr/bin/kittycam"
  --data-dir "$unpacked/data")
"${kittycam[@]}" --help >/dev/null || fail "the program starts on ARM"
"${kittycam[@]}" serve --addr 127.0.0.1:18600 --origin http://localhost:18600 &
service=$!
trap 'kill $service 2>/dev/null || true; rm -rf "$unpacked"' EXIT
for _ in $(seq 100); do
  curl -fs http://127.0.0.1:18600/api/status >/dev/null && break
  sleep 0.2
done
curl -fsS http://127.0.0.1:18600/ | grep kitty-cam >/dev/null || fail "it serves the web app"
# Without -q, grep reads to the end, so that the program never meets a closed pipe.
"${kittycam[@]}" pair | grep '#pair=' >/dev/null || fail "it can pair a phone"
kill $service
wait $service || fail "it stops cleanly"

echo "The package works."
