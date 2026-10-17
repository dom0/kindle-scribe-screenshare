#!/bin/sh
# T2: are pen strokes in /dev/fb0 while writing, or only at end of stroke?
# Runs on the Kindle (piped via `ssh ... sh -s`). Read-only on the device
# except for /tmp/t2 (tmpfs). Waits for pen activity, then grabs ~40 frames
# (gzip -1, ~0.27 s each) while logging raw pen events. Each idx.txt row ties a
# frame to the pen log byte offsets at capture time, for exact correlation.
FRAME=4642560          # 1872 stride * 2480 rows
FULL=9285120           # both halves of the 1872x4960 virtual fb
rm -rf /tmp/t2; mkdir /tmp/t2; cd /tmp/t2 || exit 1

cat /dev/input/stylus > pen2.bin & C1=$!
cat /dev/input/event4 > pen4.bin & C2=$!

echo "waiting for pen..."
n=0
while [ ! -s pen2.bin ] && [ ! -s pen4.bin ] && [ $n -lt 1800 ]; do
    usleep 100000; n=$((n+1))
done
[ $n -ge 1800 ] && echo "timeout: no pen events"

echo "# i t_start t_end pan pen2_bytes pen4_bytes" > idx.txt
for i in $(seq -w 0 39); do
    s2=$(wc -c < pen2.bin); s4=$(wc -c < pen4.bin)
    t=$(cut -d" " -f1 /proc/uptime); pan=$(cat /sys/class/graphics/fb0/pan)
    dd if=/dev/fb0 bs=$FRAME count=1 2>/dev/null | gzip -1 > f$i.gz
    t2=$(cut -d" " -f1 /proc/uptime)
    echo "$i $t $t2 $pan $s2 $s4" >> idx.txt
done

sleep 2
dd if=/dev/fb0 bs=$FULL count=1 2>/dev/null | gzip -1 > final_full.gz
echo "final $(cut -d" " -f1 /proc/uptime) $(cat /sys/class/graphics/fb0/pan) $(wc -c < pen2.bin) $(wc -c < pen4.bin)" >> idx.txt
kill $C1 $C2 2>/dev/null
du -sh /tmp/t2; echo "done"
