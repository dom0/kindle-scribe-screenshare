#!/bin/sh
# T3: how fast can /dev/fb0 be read? (read() path via dd; mmap needs a
# compiled helper, see later). Runs on the Kindle via `ssh ... sh -s`.
# Read-only: everything goes to /dev/null. Timing from /proc/uptime (10 ms
# resolution), so each measurement is sized to take ~0.5 s or more.
STRIDE=1872; ROWS=2480; FRAME=$((STRIDE * ROWS))

now() { cut -d" " -f1 /proc/uptime; }
# run <label> <bytes_per_read> <passes>: each pass reads the visible frame
# (first FRAME bytes) in reads of the given size, in one dd process.
run() {
    n=$((FRAME / $2)); i=0
    a=$(now)
    while [ $i -lt $3 ]; do
        dd if=/dev/fb0 of=/dev/null bs=$2 count=$n 2>/dev/null; i=$((i + 1))
    done
    b=$(now)
    awk -v l="$1" -v a="$a" -v b="$b" -v bs="$2" -v n="$((n * $3))" 'BEGIN {
        t = b - a; mb = bs * n / 1048576
        printf "%-30s %6.2fs %7.1f MB/s %9.3f ms/read  (%d reads)\n", l, t, mb / t, 1000 * t / n, n }'
}

echo "== cpu"; grep -m1 -i -E "model name|Processor" /proc/cpuinfo; grep -c ^processor /proc/cpuinfo
echo "== cpufreq"; cat /sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq /sys/devices/system/cpu/cpu0/cpufreq/scaling_governor 2>/dev/null
echo "== mounts (exec?)"; mount | grep -E " on /(var|tmp|mnt/us) "

echo "== full frame (4.43 MiB per read)"
for k in 1 2 3; do run "full frame, 20 passes (#$k)" $FRAME 20; done

echo "== band-sized reads (contiguous rows)"
run "256 rows (468 KiB)" $((STRIDE * 256)) 20
run "128 rows (234 KiB)" $((STRIDE * 128)) 20
run "64 rows (117 KiB)"  $((STRIDE * 64))  20

echo "== small reads (syscall overhead)"
run "1 row (1872 B)" $STRIDE 10
run "256 B"          256 3

echo "== load while idle"; cat /proc/loadavg
