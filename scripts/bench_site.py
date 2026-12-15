#!/usr/bin/env python3
"""The benchmark history for the site's /benchmarks/ page, from github-action-benchmark's data.js.

usage: python3 scripts/bench_site.py DATA_JS --out PATH
       (DATA_JS: gh-pages' dev/bench/data.js, e.g. `git show origin/gh-pages:dev/bench/data.js > out/bench-data.js`)

The Benchmark workflow (bench.yml) stores every push to main's numbers in dev/bench/data.js on the gh-pages branch:
`window.BENCHMARK_DATA = {entries: {suite: [{commit, date, tool, benches: [{name, value, unit}]}]}}`, the whole
commit object with each entry, tens of MB. The page needs much less: one list of the measured commits (id, when, the
first line of the message), and for each suite and bench one array of values in that order (null where a commit has
none). The Pages workflow writes it after each benchmark run.
"""
import argparse
import json
import sys


def read_data_js(path):
    text = open(path, encoding="utf-8").read()
    start = text.index("{")
    return json.loads(text[start:].rstrip().rstrip(";"))


def compact(data):
    entries = data.get("entries", {})
    # (a commit measured again keeps its last measurement; its time is the first suite's measurement of it)
    when, message = {}, {}
    for suite, rows in entries.items():
        for e in rows:
            cid = e["commit"]["id"]
            when.setdefault(cid, e["date"])
            message[cid] = (e["commit"].get("message") or "").split("\n", 1)[0][:100]
    order = sorted(when, key=lambda c: (when[c], c))
    index = {c: i for i, c in enumerate(order)}
    suites = {}
    for suite, rows in entries.items():
        benches = {}
        for e in rows:
            i = index[e["commit"]["id"]]
            for b in e["benches"]:
                s = benches.setdefault(b["name"], {"unit": b.get("unit", ""), "v": [None] * len(order)})
                s["v"][i] = b["value"]
        tool = rows[-1].get("tool", "") if rows else ""
        suites[suite] = {"bigger": tool == "customBiggerIsBetter", "benches": benches}
    return {
        "updated": data.get("lastUpdate"),
        "repo": data.get("repoUrl", ""),
        "commits": [[c[:8], when[c], message[c]] for c in order],
        "suites": suites,
    }


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("data_js")
    ap.add_argument("--out", required=True)
    a = ap.parse_args()
    out = compact(read_data_js(a.data_js))
    with open(a.out, "w", encoding="utf-8") as f:
        json.dump(out, f, ensure_ascii=False, separators=(",", ":"))
    n = sum(len(s["benches"]) for s in out["suites"].values())
    print(f"{a.out}: {len(out['commits'])} commits, {len(out['suites'])} suites, {n} benches")
    return 0


if __name__ == "__main__":
    sys.exit(main())
