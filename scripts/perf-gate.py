#!/usr/bin/env python3
"""Gate perf.jsonl against perf/budgets.json. Exit 1 on any breach.
Usage: scripts/perf-gate.py <perf.jsonl> [--budgets perf/budgets.json]"""
import json, sys
from collections import defaultdict
from pathlib import Path

def pct(vals, q):
    vals = sorted(vals)
    return vals[min(len(vals) - 1, int(len(vals) * q))] if vals else None

def main():
    path = sys.argv[1]
    budgets_path = Path(sys.argv[sys.argv.index("--budgets") + 1]) if "--budgets" in sys.argv else Path("perf/budgets.json")
    budgets = json.loads(budgets_path.read_text())["budgets"]
    rows = defaultdict(list)
    for line in Path(path).read_text().splitlines():
        if line.strip():
            e = json.loads(line)
            if e.get("value") is not None:
                rows[f"{e['kind']}/{e['name']}"].append(e["value"])
    bad = []
    for key, b in budgets.items():
        vals = rows.get(key, [])
        if not vals:
            print(f"{key}: no samples (budget skipped)")
            continue
        if "p95" in b and (v := pct(vals, 0.95)) is not None and v > b["p95"]:
            bad.append(f"{key}: p95={v} > {b['p95']} {b.get('unit','')}")
        if "p5" in b and (v := pct(vals, 0.05)) is not None and v < b["p5"]:
            bad.append(f"{key}: p5={v} < {b['p5']} {b.get('unit','')}")
    for m in bad: print("FAIL", m)
    sys.exit(1 if bad else 0)

if __name__ == "__main__": main()
