#!/bin/bash
# Installs a package, and goes back to the last good one if the service does not keep running.
set -euo pipefail

package=$1
last_good=${KITTYCAM_KEPT:-/var/cache/kittycam}/last-good.deb
settling=${KITTYCAM_SETTLING:-15}

# One update at a time.
mkdir -p "$(dirname "$last_good")"
exec 9>"$(dirname "$last_good")/lock"
flock 9

install_package() {
  apt-get install --yes --reinstall --allow-downgrades \
    --option Dpkg::Options::=--force-confold --option DPkg::Lock::Timeout=300 "$1"
}

restarts() {
  systemctl show --property NRestarts --value kittycam
}

keeps_running() {
  # Before the owner has set it up, there is nothing to check.
  systemctl is-enabled --quiet kittycam || return 0
  systemctl restart kittycam
  local before
  before=$(restarts)
  sleep "$settling"
  systemctl is-active --quiet kittycam && [ "$(restarts)" = "$before" ] && kittycam phones >/dev/null
}

if install_package "$package" && keeps_running; then
  # A copy that fails halfway, as on a full disk, must not replace the last one.
  install --mode=644 "$package" "$last_good.new"
  mv "$last_good.new" "$last_good"
  exit
fi

echo "The update did not work. The end of its log:" >&2
journalctl --unit kittycam --lines 30 --no-pager >&2
if [ ! -f "$last_good" ]; then
  echo "There is nothing to go back to." >&2
  exit 1
fi
install_package "$last_good"
if keeps_running; then
  echo "The previous version is running again." >&2
else
  echo "The previous version does not work either." >&2
fi
exit 1
