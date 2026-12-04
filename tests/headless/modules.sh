#!/bin/bash
# Everything a modder touches: layouts, script modules, glyphs, live reload.
H=${ISLAND_HEADLESS:-$(dirname "$(readlink -f "$0")")}; source $H/run/env; V=$H/vp; R=$XDG_RUNTIME_DIR
ok(){ if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: got '$2' want '$3'"; fi; }
px(){ python3 $H/px.py "$@"; }
BIN=${ISLAND_BIN:-$(readlink -f $H/../../target/release/island)}
C=$R/cfg; mkdir -p $C/island; export XDG_CONFIG_HOME=$C
cat > $C/island/config.toml <<E
pill = ["custom:hello", "clock"]
panel = ["custom:hello", "stats"]
[[custom]]
name = "hello"
exec = "echo hello world"
on_click = "touch $R/clicked"
[commands]
wallpaper_pick = "touch $R/wall"
E
$H/isl; sleep .3; $V move 1500 900; sleep .8; grim $H/run/p1.png
$V move 960 22; sleep 1.2; grim $H/run/p2.png
ok "custom panel layout: two modules make a short panel" "$(px $H/run/p2.png 690 400 opaque)" no
bright=$(magick $H/run/p2.png -crop 160x24+700+20 -format '%[fx:maxima>0.6?1:0]' info:)
ok "script output draws in the panel" "$bright" 1
$V click 730 32; sleep .4
ok "script module on_click runs" "$([ -f $R/clicked ] && echo ran)" ran
$V move 1500 900; sleep .9

# Unknown module names are skipped, broken config falls back, reload needs no restart
cat > $C/island/config.toml <<E
pill = ["nonsense", "clock"]
icon_style = "color"
E
$BIN reload; sleep .6
kill -0 $(cat $R/island.pid) && echo "ok   unknown module is skipped"
$V move 960 22; sleep 1.2; grim $H/run/p3.png; $V move 1500 900; sleep .8
ok "reload swapped back to the tall default panel" "$(px $H/run/p3.png 690 400 opaque)" yes
# A broken edit (two `panel` lines, say) keeps the last good config, not the defaults, and says so.
printf 'pill = ["clock"]\npanel = ["stats"]\n' > $C/island/config.toml
$BIN reload; sleep .6
printf 'pill = ["clock"]\npanel = ["stats"]\npanel = ["stats", "audio"]\n' > $C/island/config.toml
$BIN reload; sleep .5
kill -0 $(cat $R/island.pid) && echo "ok   broken config keeps it running"
grep -q 'ignoring.*duplicate key' $R/island.log && echo "ok   broken config is reported" || echo "FAIL broken config is reported"
grim $H/run/p4.png
ok "broken config: a note on the island says so" "$(px $H/run/p4.png 757 40 opaque)" yes
sleep 7; $V move 960 22; sleep 1.2; grim $H/run/p5.png; $V move 1500 900; sleep .8
ok "broken config: the last good panel stays, not the tall default" "$(px $H/run/p5.png 690 400 opaque)" no
rm -f $C/island/config.toml; unset XDG_CONFIG_HOME
