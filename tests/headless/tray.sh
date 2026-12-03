#!/bin/bash
# A full tray on the glass bar: no icon may land under the island (it paints that stretch
# of the band), so what doesn't fit goes behind a slot that opens the panel, whose status
# row has every icon. Needs fresh.sh 1 and full.sh; the mock is the first tray item.
H=${ISLAND_HEADLESS:-$(dirname "$(readlink -f "$0")")}; source $H/run/env; R=$XDG_RUNTIME_DIR; V=$H/vp
export DBUS_SESSION_BUS_ADDRESS=unix:path=$R/bus PATH=$H/shim:$PATH
BIN=${ISLAND_BIN:-$(readlink -f $H/../../target/release/island)}
ok(){ if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: got '$2' want '$3'"; fi; }
px(){ python3 $H/px.py "$@"; }
last(){ tail -1 $R/tray.log 2>/dev/null; }

$BIN style glass; sleep 1.5; : > $R/tray.log
nohup setsid python3 $H/faketray.py 6 $R/tray.log > /dev/null 2>&1 & echo $! > $R/faketray.pid
$V move 1500 900; sleep 1.5
# At 1920 the island's surface spans 594-1326. The well starts past it: the way to the
# rest, the mock, then A to D (24 each from 1350), and E and F only in the panel.
$V click 1410 22; sleep .4; ok "glass: the tray sits clear of the island, and its icons click" "$(last)" "tray: activate 0"
$V click 1482 22; sleep .4; ok "glass: as many as there's room for" "$(last)" "tray: activate 3"
$V click 1362 22; sleep 1.3; ok "glass: the slot for the rest opens the panel" "$(grim $R/st.png; px $R/st.png 700 300 opaque)" yes
$V click 1204 549; sleep .4; ok "glass: whose status row has the ones that didn't fit" "$(last)" "tray: activate 5"
$V move 1500 900; sleep 1.3

P=$(cat $R/faketray.pid); grep -qzxF "XDG_RUNTIME_DIR=$R" /proc/$P/environ 2>/dev/null && kill $P; rm -f $R/faketray.pid
$BIN style pill; sleep 1.5
