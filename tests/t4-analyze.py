"""T4 analysis: what does the Scribe digitizer report, and how often?

Reads tests/t4-data/pen2.bin (WacomDigitizer, event2) and pen4.bin
(stylus-custom, event4): raw 32-bit ARM input_event records, 16 bytes each.
Prints a timeline of state changes (proximity, contact, tool, buttons),
per-mode packet rates and intervals, axis ranges, pressure distribution and
the extreme positions reached (screen corners).
"""
import struct
import sys
from pathlib import Path

# Data dir: first argument, default tests/t4-data (T6 reuses this with t6-data).
DATA = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).parent / "t4-data"
EV_SYN, EV_KEY, EV_ABS = 0, 1, 3
ABS = {0: "x", 1: "y", 24: "pressure", 25: "distance", 26: "tilt_x", 27: "tilt_y"}
KEY = {320: "tool_pen", 321: "tool_rubber", 330: "touch", 331: "stylus_btn", 332: "stylus_btn2"}
FB_SCALE = 8.4  # pen units per screen pixel: 15624/1860 = 20832/2480 (T7)


def read_events(path):
    buf = path.read_bytes() if path.exists() else b""
    for off in range(0, len(buf) - 15, 16):
        sec, usec, typ, code, val = struct.unpack_from("<iiHHi", buf, off)
        yield sec + usec / 1e6, typ, code, val


def packets(path):
    """Collapse events into (t, state, changed_keys) at each SYN_REPORT."""
    state, changed, out = {}, [], []
    for t, typ, code, val in read_events(path):
        if typ == EV_ABS:
            state[ABS.get(code, f"abs{code}")] = val
        elif typ == EV_KEY:
            name = KEY.get(code, f"key{code}")
            if state.get(name) != val:
                changed.append((name, val))
            state[name] = val
        elif typ == EV_SYN and code == 0:
            out.append((t, dict(state), changed))
            changed = []
    return out


def mode(st):
    if not (st.get("tool_pen") or st.get("tool_rubber")):
        return "out"
    tool = "rubber" if st.get("tool_rubber") else "pen"
    return f"{tool}-{'contact' if st.get('touch') else 'hover'}"


def pct(vals, q):
    vals = sorted(vals)
    return vals[min(len(vals) - 1, int(q * len(vals)))] if vals else None


def main():
    pk = packets(DATA / "pen2.bin")
    if not pk:
        print("no events in pen2.bin")
        return 1
    t0 = pk[0][0]
    dur = pk[-1][0] - t0
    print(f"event2: {len(pk)} packets in {dur:.1f}s")

    print("\n== timeline (state changes)")
    prev_mode = None
    for t, st, ch in pk:
        m = mode(st)
        if ch or m != prev_mode:
            what = ", ".join(f"{k}={v}" for k, v in ch) or ""
            print(f"  t+{t - t0:6.2f}  {m:15s} {what:35s} "
                  f"x={st.get('x')} y={st.get('y')} p={st.get('pressure')} d={st.get('distance')}")
        prev_mode = m

    print("\n== rate and interval per mode")
    by_mode = {}
    for (t1, st1, _), (t2, _, _) in zip(pk, pk[1:]):
        by_mode.setdefault(mode(st1), []).append(t2 - t1)
    for m, dts in sorted(by_mode.items()):
        dts_ms = [1000 * d for d in dts if d < 0.5]  # ignore gaps between sessions
        if not dts_ms:
            continue
        print(f"  {m:15s} {len(dts_ms):6d} pkts  median {pct(dts_ms, .5):5.2f} ms "
              f"(~{1000 / pct(dts_ms, .5):4.0f}/s)  p95 {pct(dts_ms, .95):5.2f} ms  max {max(dts_ms):6.1f} ms")

    print("\n== axis ranges observed")
    for name in ("x", "y", "pressure", "distance", "tilt_x", "tilt_y"):
        vals = [st[name] for _, st, _ in pk if name in st and mode(st) != "out"]
        if vals:
            print(f"  {name:9s} min {min(vals):6d}  max {max(vals):6d}")

    contact = [st for _, st, _ in pk if mode(st).endswith("contact")]
    if contact:
        ps = [st["pressure"] for st in contact if "pressure" in st]
        print(f"\n== pressure in contact: p5 {pct(ps, .05)}  p50 {pct(ps, .5)}  p95 {pct(ps, .95)}  max {max(ps)}")
    hover = [st for _, st, _ in pk if mode(st).endswith("hover")]
    if hover:
        ds = [st["distance"] for st in hover if "distance" in st]
        print(f"== distance while hovering: min {min(ds)}  p50 {pct(ds, .5)}  max {max(ds)}")

    near = [st for _, st, _ in pk if mode(st) != "out" and "x" in st and "y" in st]
    if near:
        print("\n== extreme positions (corners), pen units -> approx screen px")
        for label, key in (("top-left", lambda s: s["x"] + s["y"]),
                           ("bottom-right", lambda s: -(s["x"] + s["y"])),
                           ("top-right", lambda s: -s["x"] + s["y"]),
                           ("bottom-left", lambda s: s["x"] - s["y"])):
            s = min(near, key=key)
            print(f"  {label:12s} x={s['x']:6d} y={s['y']:6d}  ->  "
                  f"({s['x'] / FB_SCALE:6.0f}, {s['y'] / FB_SCALE:6.0f})  {mode(s)}")

    for name in ("stylus_btn", "stylus_btn2", "tool_rubber"):
        presses = [t - t0 for t, _, ch in pk for k, v in ch if k == name and v == 1]
        print(f"{name}: {len(presses)} press(es)" + (f" at t+{presses[0]:.1f}s" if presses else ""))

    ev4 = list(read_events(DATA / "pen4.bin"))
    print(f"\n== event4 (stylus-custom): {len(ev4)} events")
    for t, typ, code, val in ev4[:40]:
        print(f"  t+{t - t0:6.2f} type={typ} code={code} value={val}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
