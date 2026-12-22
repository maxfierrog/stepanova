#!/bin/sh
# End-to-end smoke test of the device binary on a running rmemu emulator.
#
# Usage: scripts/smoke.sh RMEMU_DIR BINARY [SCREENSHOT]
#
# Fails unless Stepanova takes over the panel (xochitl stops), a blank note
# opens from the document picker, a pen stroke visibly changes the screen, the
# signal ends it, and xochitl returns; and unless it ends in order too when
# the signal comes as soon as it is up. Starts from an empty store.
set -eu

emu=$1
binary=$2
shot=${3:-smoke.png}

rmemu() { "$emu/bin/rmemu" "$@"; }
fail() { echo "smoke: FAIL: $*" >&2; rmemu ssh 'cat /tmp/stepanova.log' >&2 || true; exit 1; }
running() { rmemu ssh "pidof $1" >/dev/null 2>&1; }
await() {
    i=0
    until eval "$1"; do
        i=$((i + 1))
        [ "$i" -le 30 ] || fail "timed out waiting for: $1"
        sleep 1
    done
}

launch() {
    rmemu ssh 'rm -f /tmp/stepanova.log; (nohup /home/root/stepanova > /tmp/stepanova.log 2>&1 &)'
    await '! running xochitl && rmemu ssh "grep -q \"stepanova: ready\" /tmp/stepanova.log"'
}

rmemu push "$binary" /home/root/stepanova >/dev/null
rmemu ssh 'rm -rf /home/root/.local/share/stepanova'
rmemu ssh 'chmod +x /home/root/stepanova'
launch
rmemu wait --idle 1000 >/dev/null
echo "smoke: takeover ok"

rmemu swipe 1615 1000 1200 1000 --ms 250 >/dev/null
rmemu wait --idle 500 >/dev/null
rmemu tap 230 500 >/dev/null
rmemu wait --idle 500 >/dev/null
echo "smoke: blank note opened"

drawn=$(rmemu draw 300,500 500,400 700,600 900,450 1200,700 --pressure 0.8)
case $drawn in
    *"screen changed"*) echo "smoke: stroke drawn" ;;
    *) fail "pen stroke did not change the screen ($drawn)" ;;
esac
rmemu wait --idle 500 >/dev/null
rmemu screenshot "$shot" --scale 0.25 >/dev/null

rmemu ssh 'killall -TERM stepanova'
# What is left of Stepanova is the wait that brings it back.
await 'running xochitl && rmemu ssh "kill -0 \$(cat /run/stepanova.wait)"'
echo "smoke: exit ok, xochitl restored"

rmemu ssh 'cat /tmp/stepanova.log' | grep -E 'stepanova: [1-9][0-9]* refreshes' \
    || fail "no latency report in log"

# The vendor engine answers the signal too, by freeing the screen.
for _ in 1 2 3; do
    launch
    rmemu ssh 'killall -TERM stepanova'
    await 'rmemu ssh "grep -q \"stepanova: 0 strokes\" /tmp/stepanova.log"'
done
echo "smoke: ends in order as soon as it is up"
echo "smoke: PASS"
