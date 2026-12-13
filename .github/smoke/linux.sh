#!/usr/bin/env bash
# Runs the released Linux app on a virtual screen, clicks through it and takes screenshots.
# Used only by the smoke-test workflow; needs Xvfb, xdotool, ImageMagick and AT-SPI.
set -u
app="$1"; out="$2"
mkdir -p "$out"
here="$(cd "$(dirname "$0")" && pwd)"
n=0
shot() { n=$((n+1)); sleep "${2:-2}"; import -window root "$out/$(printf %02d $n)-$1.png"; echo "shot $n $1"; }
# Press by accessible name; if a name is missing, say so and click where the control sits.
press() { python3 "$here/atspi.py" "$1" || { echo "FAILED to press $1"; [ -n "${2:-}" ] && xdotool mousemove ${2/,/ } click 1; }; }
click() { xdotool mousemove "$1" "$2" click 1; }

"$app" > "$out/app.log" 2>&1 &
pid=$!
shot library 5
press "Add Sample Book"
shot library-with-book
click 48 73  # the first library row (AT-SPI reports wrong positions for rows under Xvfb)
shot opened 6
click 860 500; shot next-page
click 860 500; shot next-page-2
xdotool mousemove 450 500 keydown --delay 0 Right keyup Right 2>/dev/null; shot key-right
click 450 500; shot middle-tap-shows-bar
press "Sepia"; press "Larger text" 594,943; press "Larger text" 594,943; shot sepia-larger 3
press "Night"; shot night 2
click 450 300; shot middle-tap-hides-bar
press "Contents"; shot contents
xdotool key Escape; shot after-contents
click 40 500; click 40 500; click 40 500; shot back-three
press "Library"; shot back-in-library
kill "$pid"; wait "$pid" 2>/dev/null
"$app" >> "$out/app.log" 2>&1 &
pid=$!
sleep 4
click 48 73  # the first library row (AT-SPI reports wrong positions for rows under Xvfb)
shot resumed 6
kill "$pid"
