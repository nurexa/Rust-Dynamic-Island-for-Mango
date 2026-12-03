#!/bin/bash
# No hairlines mid-morph: with animations at a twentieth of their speed, frames grabbed while
# the panel grows out of glass and frame (blur on, so see-through) must have their straight
# sides on whole pixels. A side between two pixels is a column of half-covered ones, which the
# compositor's blur frosts whole: a 1 px line down the menu. Needs fresh.sh 1 and full.sh.
H=${ISLAND_HEADLESS:-$(dirname "$(readlink -f "$0")")}; source $H/run/env; R=$XDG_RUNTIME_DIR; V=$H/vp
export DBUS_SESSION_BUS_ADDRESS=unix:path=$R/bus PATH=$H/shim:$PATH
BIN=${ISLAND_BIN:-$(readlink -f $H/../../target/release/island)}
ok(){ if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: got '$2' want '$3'"; fi; }
# Under the panel, clear of the band and the corners: the window behind is one flat colour.
AREA="640,60 640x340"
grab(){ for i in 1 2 3 4 5 6 7 8; do grim -g "$AREA" $R/seam-$1-$i.png; sleep .35; done; }
seams(){ python3 $H/seams.py $R/seam-rest.png $R/seam-$1-*.png | tail -1 | cut -d' ' -f2; }

ISLAND_TIME_SCALE=0.05 $H/isl
$BIN set blur on; sleep 1
for s in glass frame; do
    $BIN style $s; sleep 3; $V move 1500 900; sleep 2
    grim -g "$AREA" $R/seam-rest.png
    $BIN pin; grab open; sleep 7
    $BIN pin; grab close; sleep 7
    ok "$s: opening, its sides are never half-covered pixels" "$(seams open)" 0
    ok "$s: closing, the same" "$(seams close)" 0
done
$BIN set blur auto; $BIN style pill; sleep 1
$H/isl
kill -0 $(cat $R/island.pid) && echo "ok   alive"
