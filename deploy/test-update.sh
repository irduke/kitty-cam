#!/bin/bash
# Checks that updates install, and undo themselves, without a Raspberry Pi. The system's own
# commands are played by small fakes, which keep their state in files.
set -euo pipefail
cd "$(dirname "$0")"

pi=$(mktemp -d)
trap 'rm -rf "$pi"' EXIT
export pi PATH="$pi/bin:$PATH" KITTYCAM_KEPT="$pi/kept" KITTYCAM_SETTLING=0
mkdir "$pi/bin"

fake() {
  printf '#!/bin/bash\n%s\n' "$2" >"$pi/bin/$1"
  chmod +x "$pi/bin/$1"
}
# "Installing" a package copies it, and its contents say how the service then behaves. Like the real
# one, it needs flags to go back a version, install the same one again, not ask about
# settings, and wait for other installs.
fake apt-get 'for flag in --yes --allow-downgrades --reinstall --force-confold Lock::Timeout; do
  [[ "$*" == *$flag* ]] || { echo "apt-get needs $flag"; exit 100; }
done
grep -q unusable "${@: -1}" && exit 100
rm -f "$pi/restarted"
cp "${@: -1}" "$pi/installed"'
fake systemctl 'case "$*" in
  *is-enabled*) [ -f "$pi/enabled" ] ;;
  *is-active*) [ -f "$pi/restarted" ] && ! grep -q crashes "$pi/installed" ;;
  *restart*) touch "$pi/restarted" ;;
  *NRestarts*) grep -q restarts "$pi/installed" && echo x >>"$pi/count"; wc -l <"$pi/count" ;;
esac'
fake kittycam '! grep -q silent "$pi/installed"'
fake journalctl 'echo "the log of $(cat "$pi/installed")"'

start_with() {
  rm -rf "$pi/kept"
  : >"$pi/count"
  touch "$pi/enabled"
  echo "$1" >"$pi/installed"
}
update() {
  echo "$1" >"$pi/new.deb"
  ./update.sh "$pi/new.deb" >"$pi/output" 2>&1
}
expect() {
  [ "$(cat "$pi/installed")" = "$1" ] || {
    echo "FAIL: $2" >&2
    cat "$pi/output" >&2
    exit 1
  }
}
refused() {
  if update "$1"; then
    echo "FAIL: an update that $1 must be reported" >&2
    exit 1
  fi
}

start_with nothing
update "version 1" || true
expect "version 1" "a good update is installed"
update "version 2" || true
expect "version 2" "the next one too"

for problem in crashes restarts silent unusable; do
  refused "$problem"
  expect "version 2" "an update that $problem is undone"
done
refused crashes
grep -q "the log of crashes" "$pi/output" || {
  echo "FAIL: the log explains what went wrong" >&2
  exit 1
}

fake install 'echo half a pack >"${@: -1}"; exit 1' # As on a full disk.
refused "version 3"
rm "$pi/bin/install"
refused crashes
expect "version 2" "a version that could not be kept does not spoil the one that was"

start_with nothing
refused crashes
grep -q "nothing to go back to" "$pi/output" || {
  echo "FAIL: a first version that fails says so" >&2
  exit 1
}

start_with nothing
rm "$pi/enabled"
update "crashes" || true
expect "crashes" "a service that is not set up yet is only installed"

echo "Updates work."
