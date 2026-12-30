#!/usr/bin/env python3
"""p50/p95 per kind from a perf.jsonl file. Usage: perf-summary.py <file>"""
import json, statistics, sys
from collections import defaultdict
rows = defaultdict(list)
for line in open(sys.argv[1]):
    e = json.loads(line)
    if e.get("value") is not None:
        rows[f"{e['kind']}/{e['name']}"].append(e["value"])
for k, v in sorted(rows.items()):
    v.sort()
    print(f"{k}: n={len(v)} p50={v[len(v)//2]:.1f} p95={v[int(len(v)*0.95)]} max={v[-1]}")
