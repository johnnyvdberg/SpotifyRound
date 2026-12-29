#!/usr/bin/env python3
"""The figures of a benchmark report (`spotify-round benchmark`, or "Run
benchmark" in the app), beside an earlier one's.

    deploy/benchmark-report.py REPORT.json [--against OLD.json] [--all]

Without --against it is set beside the last whole report before it in the same
folder. Steps are matched by scene and label. --all lists every step. Exits 1
if anything makes the figures doubtful. A scene with no lowest frame rate had
no step that took half a refresh or more, so none was played live.
"""
import argparse
import json
import statistics
from pathlib import Path

# A step has changed when its mean moved by more than this, ms and share: steps
# no change touched have moved by up to about 0.6 ms between two runs.
MOVED_MS, MOVED = 0.7, 0.04
# Below this a scene played live misses refreshes that can be seen.
SMOOTH = 58.5


def doubts(report):
    steps = report["steps"]
    if report["aborted"]:
        yield "the run was stopped before its end"
    if report["machine"]["debug_build"]:
        yield "a debug build"
    # The flags since the Pi started count only if they rose while it ran.
    flags = [int(s["machine"]["throttled"] or "0x0", 16) for s in steps]
    if any(f & 0xF for f in flags) or len(set(flags)) > 1:
        yield f"the Pi throttled ({', '.join(sorted({hex(f) for f in flags}))})"
    hot = max((s["machine"]["temperature_c"] or 0 for s in steps), default=0)
    if hot > 75:
        yield f"the Pi reached {hot:.0f} °C"
    slow = [s for s in steps if s["load_timed_out"]]
    if slow:
        yield f"{len(slow)} steps timed before they had loaded"
    if sum(s["gpu_timeouts"] for s in steps):
        yield "the GPU did not finish some frames in time"


def previous(path, report):
    """The last whole report before this one, of the same seed."""
    for old in sorted(path.parent.glob("bench-*.json"), reverse=True):
        if old.name >= path.name:
            continue
        try:
            data = json.loads(old.read_text())
        except (OSError, ValueError):
            continue
        if not data.get("aborted") and data.get("seed") == report["seed"] and data.get("steps"):
            return old, data
    return None, None


def main():
    args = argparse.ArgumentParser(description="a benchmark report's figures")
    args.add_argument("report", type=Path)
    args.add_argument("--against", type=Path)
    args.add_argument("--all", action="store_true")
    args = args.parse_args()
    report = json.loads(args.report.read_text())
    steps = report["steps"]
    if not steps:
        print("no steps in the report")
        return 1
    if args.against:
        old_path, old = args.against, json.loads(args.against.read_text())
    else:
        old_path, old = previous(args.report, report)
    before = {(s["scene"], s["label"]): s["frame_ms"]["mean"] for s in old["steps"]} if old else {}

    print(args.report)
    if old:
        print(f"beside {old_path}")
    temps = [s["machine"]["temperature_c"] for s in steps if s["machine"]["temperature_c"]]
    if temps:
        print(f"{len(steps)} steps in {report['seconds']:.0f} s, {min(temps):.0f}-{max(temps):.0f} °C")

    print(f"\n{'scene':12} {'steps':>5} {'mean ms':>8} {'change':>7} {'lowest fps':>10}  at")
    for scene in dict.fromkeys(s["scene"] for s in steps):
        own = [s for s in steps if s["scene"] == scene]
        moved = [s["frame_ms"]["mean"] - before[scene, s["label"]] for s in own if (scene, s["label"]) in before]
        live = [s for s in own if s.get("live_fps")]
        lowest = min(live, key=lambda s: s["live_fps"], default=None)
        print(
            f"{scene:12} {len(own):5} {statistics.mean(s['frame_ms']['mean'] for s in own):8.1f} "
            f"{f'{statistics.median(moved):+.2f}' if moved else '-':>7} "
            f"{f'''{lowest['live_fps']:.0f}''' if lowest else '-':>10}  {lowest['label'] if lowest else ''}"
        )

    def line(s):
        mean = s["frame_ms"]["mean"]
        was = before.get((s["scene"], s["label"]))
        fps = f"{s['live_fps']:.0f} fps" if s.get("live_fps") else ""
        change = f"{mean - was:+.1f}" if was is not None else "new" if before else ""
        return f"  {mean:6.1f} ms {fps:>7} {change:>6}  {s['scene']} · {s['label']}"

    missing = sorted((s for s in steps if (s.get("live_fps") or 60) < SMOOTH), key=lambda s: s["live_fps"])
    if report["format"] < 4:
        print("\nThis report is from before steps were timed as the kiosk shows them.")
    else:
        print(f"\nBelow {SMOOTH} fps as the kiosk shows them: {len(missing)} of {len(steps)}")
    shown = missing if args.all else missing[:25]
    print("\n".join(map(line, shown)))
    if len(missing) > len(shown):
        print(f"  ... and {len(missing) - len(shown)} more (--all)")

    changed = []
    for s in steps:
        was = before.get((s["scene"], s["label"]))
        by = s["frame_ms"]["mean"] - was if was is not None else 0
        if was and abs(by) > max(MOVED_MS, MOVED * was):
            changed.append((by, s))
    if before:
        print(f"\nChanged since: {len(changed)}")
        for by, s in sorted(changed, key=lambda c: -abs(c[0]))[: None if args.all else 25]:
            print(line(s))
    if args.all:
        print("\nEvery step")
        print("\n".join(map(line, steps)))

    found = list(doubts(report))
    print("\n" + ("\n".join(f"DOUBTFUL: {d}" for d in found) if found else "Nothing makes these figures doubtful."))
    return 1 if found else 0


if __name__ == "__main__":
    raise SystemExit(main())
