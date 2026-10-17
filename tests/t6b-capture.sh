#!/bin/sh
# T6b: pen coordinates in landscape (PDF, fb rotate 2): corners.
# Runs on the Kindle via `ssh ... sh -s`. Read-only on the device except for
# /tmp/t6b (tmpfs). Logs raw evdev from the digitizer (event2) and the virtual
# "stylus-custom" (event4). Waits up to 5 min for the pen, then records at
# least 60 s and stops after 15 s without pen events (hard cap 180 s).
rm -rf /tmp/t6b; mkdir /tmp/t6b; cd /tmp/t6b || exit 1

cat /dev/input/stylus > pen2.bin & C1=$!
cat /dev/input/event4 > pen4.bin & C2=$!

echo "waiting for pen..."
n=0
while [ ! -s pen2.bin ] && [ $n -lt 3000 ]; do usleep 100000; n=$((n + 1)); done
if [ $n -ge 3000 ]; then
    echo "timeout: no pen events"; kill $C1 $C2 2>/dev/null; exit 1
fi

echo "recording (min 60 s, stops after 15 s of no pen events, max 180 s)"
last=$(wc -c < pen2.bin); idle=0; t=0
while { [ $idle -lt 30 ] || [ $t -lt 120 ]; } && [ $t -lt 360 ]; do
    usleep 500000; t=$((t + 1))
    cur=$(wc -c < pen2.bin)
    if [ "$cur" = "$last" ]; then idle=$((idle + 1)); else idle=0; last=$cur; fi
done
kill $C1 $C2 2>/dev/null
cat /sys/class/graphics/fb0/rotate > rotate.txt; ls -la /tmp/t6b; echo "done after $((t / 2)) s, fb rotate $(cat rotate.txt)"
