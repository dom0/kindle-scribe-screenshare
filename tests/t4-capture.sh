#!/bin/sh
# T4: pen events (hover, pressure, tilt, side button, eraser, screen corners).
# Runs on the Kindle via `ssh ... sh -s`. Read-only on the device except for
# /tmp/t4 (tmpfs). Logs raw evdev from the digitizer (event2) and the virtual
# "stylus-custom" (event4). Waits up to 5 min for the pen, then records at
# least 60 s and stops after 20 s without pen events (hard cap 240 s).
rm -rf /tmp/t4; mkdir /tmp/t4; cd /tmp/t4 || exit 1

cat /dev/input/stylus > pen2.bin & C1=$!
cat /dev/input/event4 > pen4.bin & C2=$!

echo "waiting for pen..."
n=0
while [ ! -s pen2.bin ] && [ $n -lt 3000 ]; do usleep 100000; n=$((n + 1)); done
if [ $n -ge 3000 ]; then
    echo "timeout: no pen events"; kill $C1 $C2 2>/dev/null; exit 1
fi

echo "recording (min 60 s, stops after 20 s of no pen events, max 240 s)"
last=$(wc -c < pen2.bin); idle=0; t=0
while { [ $idle -lt 40 ] || [ $t -lt 120 ]; } && [ $t -lt 480 ]; do
    usleep 500000; t=$((t + 1))
    cur=$(wc -c < pen2.bin)
    if [ "$cur" = "$last" ]; then idle=$((idle + 1)); else idle=0; last=$cur; fi
done
kill $C1 $C2 2>/dev/null
ls -la /tmp/t4; echo "done after $((t / 2)) s"
