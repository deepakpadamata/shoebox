import json, subprocess, sys, tempfile, pathlib
def run(rows, budgets):
    with tempfile.TemporaryDirectory() as d:
        p = pathlib.Path(d)/"perf.jsonl"; p.write_text("\n".join(json.dumps(r) for r in rows))
        b = pathlib.Path(d)/"b.json"; b.write_text(json.dumps({"budgets": budgets}))
        return subprocess.run([sys.executable, "scripts/perf-gate.py", str(p), "--budgets", str(b)], capture_output=True, text=True)
def test_p95_breach_fails():
    rows = [{"kind":"search","name":"query","value":200.0,"unit":"ms"}]*10
    assert run(rows, {"search/query": {"p95": 150}}).returncode == 1
def test_within_budget_passes():
    rows = [{"kind":"search","name":"query","value":10.0,"unit":"ms"}]*10
    assert run(rows, {"search/query": {"p95": 150}}).returncode == 0
def test_rate_floor():
    rows = [{"kind":"index","name":"photos_per_min","value":100.0,"unit":"per_min"}]*10
    assert run(rows, {"index/photos_per_min": {"p5": 300}}).returncode == 1

if __name__ == "__main__":
    import traceback
    ok = True
    for name, fn in sorted(globals().items()):
        if name.startswith("test_"):
            try: fn(); print("ok", name)
            except Exception: ok = False; traceback.print_exc()
    raise SystemExit(0 if ok else 1)
