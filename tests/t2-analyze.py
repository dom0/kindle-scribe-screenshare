"""T2 analysis: does the framebuffer show the stroke while it is being drawn?

Reads tests/t2-data (from t2-capture.sh): gzip'd 8bpp frames (stride 1872,
2480 rows), idx.txt and raw evdev log pen2.bin (32-bit ARM input_event,
16 bytes). For each frame prints the newly changed region and the pen state
at capture time, and writes PNGs to tests/t2-data/png/.
"""
import gzip
import struct
import sys
from pathlib import Path

import numpy as np
from PIL import Image

DATA = Path(__file__).parent / "t2-data"
W, STRIDE, H = 1860, 1872, 2480
EV_SYN, EV_KEY, EV_ABS = 0, 1, 3
ABS_NAMES = {0: "x", 1: "y", 24: "p", 25: "dist", 26: "tx", 27: "ty"}
KEY_NAMES = {320: "pen", 321: "rubber", 330: "touch", 331: "btn1", 332: "btn2"}


def load_frame(path, rows=H):
    raw = gzip.decompress(path.read_bytes())
    return np.frombuffer(raw, np.uint8).reshape(rows, STRIDE)[:, :W]


def pen_states(path):
    """List of (byte_offset_after_syn, t, state dict) at each SYN_REPORT."""
    buf = path.read_bytes()
    state, out = {}, []
    for off in range(0, len(buf) - 15, 16):
        sec, usec, typ, code, val = struct.unpack_from("<iiHHi", buf, off)
        if typ == EV_ABS:
            state[ABS_NAMES.get(code, code)] = val
        elif typ == EV_KEY:
            state[KEY_NAMES.get(code, code)] = val
        elif typ == EV_SYN and code == 0:
            out.append((off + 16, sec + usec / 1e6, dict(state)))
    return out


def state_at(states, offset):
    last = None
    for off, t, st in states:
        if off > offset:
            break
        last = (t, st)
    return last


def bbox(mask):
    ys, xs = np.nonzero(mask)
    if len(xs) == 0:
        return None
    return int(xs.min()), int(ys.min()), int(xs.max()), int(ys.max()), len(xs)


def main():
    rows = [l.split() for l in (DATA / "idx.txt").read_text().splitlines()
            if l and not l.startswith("#") and not l.startswith("final")]
    frames = [load_frame(DATA / f"f{r[0]}.gz") for r in rows]
    states = pen_states(DATA / "pen2.bin")
    t0 = states[0][1]
    print(f"pen packets: {len(states)} over {states[-1][1] - t0:.2f}s "
          f"(~{len(states) / (states[-1][1] - t0):.0f}/s)")
    keys = sorted({k for _, _, s in states for k in s}, key=str)
    for k in keys:
        vals = [s[k] for _, _, s in states if k in s]
        print(f"  {k}: min {min(vals)} max {max(vals)}")

    vals, counts = np.unique(frames[0], return_counts=True)
    top = sorted(zip(counts, vals), reverse=True)[:5]
    print("frame0 top pixel values:", [(int(v), int(c)) for c, v in top])

    print("\n i  t_cap   new-change bbox (x0,y0,x1,y1,npx)        pen at capture")
    first_seen = np.full((H, W), -1, np.int16)
    for i, (r, fr) in enumerate(zip(rows, frames)):
        if i:
            changed = frames[i - 1] != fr
            first_seen[(first_seen < 0) & changed] = i
            bb = bbox(changed)
        else:
            bb = None
        st = state_at(states, int(r[4]))
        pen = ""
        if st:
            t, s = st
            pen = (f"t+{t - t0:5.2f} x={s.get('x')} y={s.get('y')} "
                   f"p={s.get('p')} touch={s.get('touch')} dist={s.get('dist')}")
        print(f"{r[0]} {float(r[1]):7.2f}  {str(bb):42s} {pen}")

    out = DATA / "png"
    out.mkdir(exist_ok=True)
    for i in (0, len(frames) // 2, len(frames) - 1):
        Image.fromarray(frames[i]).save(out / f"f{rows[i][0]}.png")
    full = load_frame(DATA / "final_full.gz", rows=2 * H)
    Image.fromarray(full[:H]).save(out / "final_top.png")
    Image.fromarray(full[H:]).save(out / "final_bottom.png")
    print("\nfinal bottom half: unique values", np.unique(full[H:])[:10],
          "| top==last frame:", bool((full[:H] == frames[-1]).all()))

    # Progress map: grey = already there at frame 0, colour = frame index
    # in which the pixel first changed (blue early -> red late).
    rgb = np.stack([frames[0]] * 3, -1).astype(np.uint8)
    n = len(frames) - 1
    idx = first_seen >= 0
    f = first_seen[idx].astype(float) / max(n, 1)
    rgb[idx] = np.stack([255 * f, 40 + 0 * f, 255 * (1 - f)], -1).astype(np.uint8)
    Image.fromarray(rgb).save(out / "progress.png")
    ys, xs = np.nonzero(idx)
    if len(xs):
        pad = 40
        crop = rgb[max(ys.min() - pad, 0):ys.max() + pad, max(xs.min() - pad, 0):xs.max() + pad]
        Image.fromarray(crop).save(out / "progress_crop.png")
    print("wrote", sorted(p.name for p in out.iterdir()))


if __name__ == "__main__":
    sys.exit(main())
