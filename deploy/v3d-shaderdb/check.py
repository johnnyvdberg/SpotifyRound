"""Check a shaderdb table against the committed baseline.

    check.py baseline.txt new.txt

Fails (exit 1) when any pipeline's shader:

- runs at fewer threads than in the baseline, or spills where it did not: on
  the Pi's V3D a shader that drops from four threads to two costs about twice
  as much for every pixel or vertex it shades, and that is the cliff a change
  can fall off without a visible difference in the code;
- grew by more than a quarter (`GROWTH`): growth under those cliffs is still
  paid for every pixel or vertex, and it is how the cliffs are reached. A
  branch for one kind of object compiled into a pipeline every object uses
  is the usual cause: give that kind a pipeline of its own (an `override`)
  instead;
- is larger than its stage's `BUDGET`, whatever the baseline says, unless it
  is a one-off bake (`BAKES`);
- or is missing: in the baseline but not compiled (a test crashed or timed
  out), so not checked.

`check.sh --update` accepts the new table as the baseline, growth and all:
make that a decision, with the growth list read.

Exit status: 0 ok, 1 a shader failed one of the above, 2 no shaders at all
(the build or the run failed).
"""
import sys

STAGES = ("FS", "VS", "VS-bin", "CS")
# A shader is listed as grown past this ratio, by at least MIN_GROWTH
# instructions (a few added to a tiny shader are nothing).
GROWTH = 1.25
MIN_GROWTH = 20
# The most instructions a shader run every frame may have, by stage (CS: a
# compute pass, once an item): a
# little over the largest there are (2026-12-28). A shader over these needs
# splitting, not a higher budget.
BUDGET = {"FS": 1250, "VS": 1300, "VS-bin": 750, "CS": 1250}
# Entry points run once, to bake a map, which the budget leaves alone.
BAKES = ("fs_bake_", "vs_bake_")


def load(path):
    rows = {}
    for line in open(path):
        parts = line.split()
        stage = next((s for s in STAGES if s in parts), None)
        if stage is None:
            continue
        i = parts.index(stage)
        key = (" ".join(parts[: i - 1]), parts[i - 1], stage)
        spills = int(parts[i + 6].split(":")[0])
        rows[key] = (int(parts[i + 1]), int(parts[i + 2]), spills)
    return rows


base, new = load(sys.argv[1]), load(sys.argv[2])
if not new:
    print("no shaders in the new table: the build or the run failed", file=sys.stderr)
    sys.exit(2)
failures, changes, grown = [], [], []
for key in sorted(set(base) | set(new)):
    name = f"{key[0]:32} {key[1]:16} {key[2]:6}"
    if key not in new:
        failures.append(f"{name} not compiled (a test crashed or timed out?), or removed")
        continue
    if new[key][0] > BUDGET[key[2]] and not key[1].startswith(BAKES):
        failures.append(f"{name} {new[key][0]} inst, over the {key[2]} budget of {BUDGET[key[2]]}")
    if key not in base:
        changes.append(f"{name} new: {new[key][0]} inst, {new[key][1]} threads, {new[key][2]} spills")
        continue
    (bi, bt, bs), (ni, nt, ns) = base[key], new[key]
    if ni > bi * GROWTH and ni - bi >= MIN_GROWTH:
        grown.append((ni / bi, f"{name} {bi} -> {ni} inst ({ni / bi:.2f}x)"))
        failures.append(f"{name} grew {bi} -> {ni} inst ({ni / bi:.2f}x)")
    if nt < bt or ns > bs:
        failures.append(f"{name} {bi} inst {bt} threads {bs} spills -> {ni} inst {nt} threads {ns} spills")
    elif (bi, bt, bs) != (ni, nt, ns):
        changes.append(f"{name} {bi} -> {ni} inst, {bt} -> {nt} threads, {bs} -> {ns} spills")

for stage in STAGES:
    b = sum(v[0] for k, v in base.items() if k[2] == stage)
    n = sum(v[0] for k, v in new.items() if k[2] == stage)
    print(f"{stage:6} instructions, all pipelines: {b} -> {n} ({n - b:+})")
if changes:
    print(f"\n{len(changes)} changed:")
    print("\n".join(changes))
if grown:
    grown.sort(key=lambda g: -g[0])
    print(f"\nGREW by more than {GROWTH - 1:.0%}: {len(grown)} shaders, the most first:")
    print("\n".join(line for _, line in grown))
if failures:
    print(f"\nFAILED: {len(failures)} shaders lost threads, spilled, grew, are over budget or were not compiled:")
    print("\n".join(failures))
    sys.exit(1)
print("\nok: no shader lost a thread, spilled, grew or is over budget")
