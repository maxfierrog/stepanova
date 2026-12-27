#!/bin/sh
# End-to-end smoke test of the device binary on a running rmemu emulator.
#
# Usage: scripts/smoke.sh RMEMU_DIR BINARY [SCREENSHOT]
#
# Fails unless Stepanova takes over the panel (xochitl stops), a blank note
# opens from the document picker, a pen stroke visibly changes the screen, the
# signal ends it, and xochitl returns; unless it ends in order too when the
# signal comes as soon as it is up; and unless it steps into another library,
# but is in the one before, with xochitl back, if it is killed on the way.
# Starts from an empty store.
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

# A library with a server of its own, so that it is listed.
store=/home/root/.local/share/stepanova
other=36363636363636363636363636363636
rmemu ssh "mkdir -p $store/libraries/$other; cd $store/libraries/$other
    printf 6666666666666666 > device
    printf 'https://192.0.2.1:7830\n\n\n' > bond"

step() {
    rmemu swipe 2 1000 800 1000 --ms 250 >/dev/null
    rmemu wait --idle 500 >/dev/null
    rmemu tap 170 390 >/dev/null
    rmemu wait --idle 500 >/dev/null
    rmemu tap 1450 208 >/dev/null
}

# It may be there before it is killed, which tells nothing: then once more.
tries=0
while
    launch
    rmemu wait --idle 1000 >/dev/null
    rmemu ssh '(nohup sh -c "until grep -q \"stepping into\" /tmp/stepanova.log
        do sleep 0.02; done; killall -KILL stepanova" >/dev/null 2>&1 &)'
    step
    await 'running xochitl && rmemu ssh "grep -q \"stepping into\" /tmp/stepanova.log"'
    rmemu ssh "test -e $store/inside"
do
    tries=$((tries + 1))
    [ "$tries" -lt 5 ] || fail "it is taken to be inside"
    rmemu ssh "rm $store/inside"
done
echo "smoke: killed on its way to another library, xochitl restored"

launch
rmemu wait --idle 1000 >/dev/null
step
await "rmemu ssh 'grep -q $other $store/inside'"
running xochitl && fail "xochitl came between two libraries"
rmemu ssh 'killall -TERM stepanova'
await 'running xochitl'
echo "smoke: stepped into another library"
echo "smoke: PASS"
