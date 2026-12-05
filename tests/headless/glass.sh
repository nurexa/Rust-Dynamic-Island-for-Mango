#!/bin/bash
# Glass levels and tints, and colors from the wallpaper: a capture of each, the bar following
# the pick, the pick surviving a restart, and on_change run again with {colors}.
# Needs fresh.sh 1, gslapper, awww, ffmpeg. Touches no real config: all of it is under run/.
H=${ISLAND_HEADLESS:-$(dirname "$(readlink -f "$0")")}; source $H/run/env; V=$H/vp; R=$XDG_RUNTIME_DIR
ok(){ if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1: got '$2' want '$3'"; fi; }
px(){ python3 $H/px.py "$@"; }
BIN=${ISLAND_BIN:-$(readlink -f $H/../../target/release/island)}
WALL=${WALL:-$(readlink -f $H/../../wall/wall)}
G=$R/glass; mkdir -p $R/bin $R/walls $G $R/xdg/island; ln -sf $BIN $R/bin/island
cp $H/../../docs/wall/*.jpg $R/walls/
export PATH=$R/bin:$PATH XDG_CONFIG_HOME=$R/xdg XDG_STATE_HOME=$R XDG_CACHE_HOME=$R/cache
cat > $R/xdg/island/config.toml <<E
style = "glass"
panel = ["header", "colors", "audio"]
[ui]
blur = "on"
[wallpaper]
dir = "$R/walls"
on_change = "echo {colors} \$ISLAND_COLORS {image} >> $R/hook.log"
E
rm -f $R/hook.log $R/island/state
$H/isl; sleep .3
mmsg dispatch "view,5,0" >/dev/null; $V move 1500 1050
$WALL set $R/walls/azure.jpg; sleep 2.5
ok "wall hands on_change {colors} and \$ISLAND_COLORS" "$(tail -1 $R/hook.log | cut -d' ' -f1-2)" "palette palette"
still=$(tail -1 $R/hook.log | cut -d' ' -f3-)
ok "and tells the island which still it was" "$(grep '^image ' $R/island/state | cut -d' ' -f2-)" "$still"

bar(){ px $G/$1.png 560 20; }
shot(){ grim $G/full.png; magick $G/full.png -crop 1920x56+0+0 +repage $G/$1.png; }
panel(){ island pin; sleep 1.4; grim $G/full.png; magick $G/full.png -crop 760x420+580+0 +repage $G/panel-$1.png; island pin; sleep 1; }
last=""
for g in clear light frosted heavy; do
  island set glass $g; sleep 1; shot glass-$g; panel glass-$g
  now=$(bar glass-$g); echo "     glass $g: bar $now"
  [ -n "$last" ] && ok "glass $g repaints the bar" "$([ "$now" != "$last" ] && echo changed)" changed
  last=$now
done
# Lower alpha lets more of the bright sky through: clear is the lightest over it, heavy the most solid.
l(){ bar glass-$1 | awk '{print $1+$2+$3}'; }
ok "clear lets the most through, light more than heavy" "$([ $(l clear) -gt $(l light) ] && [ $(l light) -ne $(l heavy) ] && echo ordered)" ordered
island set glass light
# A warm palette over the blue sky, so the tint has somewhere to go.
P=$R/home/.config/theme/generated/colors.toml; cp $P $R/palette.bak
printf 'accent = "#ff8a5c"\non_accent = "#561f0f"\nsurface = "#1a110f"\non_surface = "#f1dfda"\nmuted = "#a08c87"\nerror = "#ffb4ab"\n' > $P; sleep .6
for t in neutral accent; do island set tint $t; sleep 1; shot tint-$t; panel tint-$t; echo "     tint $t: bar $(bar tint-$t)"; done
ok "the accent tint warms the glass" "$(bar tint-accent | awk -v n="$(bar tint-neutral)" '{split(n, a, " "); print ($1 - $3 > a[1] - a[3]) ? "warmer" : "not warmer"}')" warmer
# Filled, the bar is the orange accent itself, over the blue sky: red well above blue.
island set tint fill; sleep 1; shot tint-fill; panel tint-fill; echo "     tint fill: bar $(bar tint-fill)"
ok "the fill tint makes the bar the accent, as glass" "$(bar tint-fill | awk '{print ($1 - $3 > 40) ? "accent" : "not accent"}')" accent
island set tint neutral; cp $R/palette.bak $P; sleep .6

for a in dominant vibrant brightest muted palette; do
  island set colors $a; sleep 1.5; shot colors-$a; panel colors-$a
  echo "     colors $a: bar $(bar colors-$a)"
  ok "on_change runs again with $a" "$(tail -1 $R/hook.log | cut -d' ' -f1-3)" "$a $a $still"
done
ok "a picked color reaches the bar" "$([ "$(bar colors-vibrant)" != "$(bar colors-palette)" ] && echo seeded)" seeded
island set colors vibrant; sleep 1.5; island set seed accent; sleep 1; shot seed-accent; panel seed-accent
ok "seeding the accent leaves the bar the palette's" "$(bar seed-accent)" "$(bar colors-palette)"
island set seed bar; sleep 1; shot seed-bar

# The still is remembered: a restart reads it again and paints the same bar.
$H/isl; sleep 2; shot restarted
ok "a restart keeps the pick" "$(bar restarted)" "$(bar seed-bar)"
ok "the state file holds the still" "$(grep -c '^image ' $R/island/state)" 1
# A path handed over by hand: a flat orange picture turns the blue-sky bar warm (vibrant
# picks orange; the sky behind still shows through the glass).
magick -size 640x360 xc:'#ff7a00' $R/flat.png
warm(){ bar $1 | awk '{print $1 - $3}'; }
island wall $R/flat.png; sleep 1.5; shot flat
ok "island wall <image> is read and picked" "$([ $(warm flat) -gt $(($(warm seed-bar) + 40)) ] && echo warmer)" warmer
island set colors palette; sleep .5
pss(){ awk '/^Pss:/{s+=$2} END{print s}' /proc/$(cat $R/island.pid)/smaps_rollup; }
echo "     PSS with colors read: $(pss) kB"
mmsg dispatch "view,1,0" >/dev/null
tail -3 $R/island.log
