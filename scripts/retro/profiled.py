#!/usr/bin/env python3
"""Convert two complete kpi_track.py dry runs into a separate local snapshot. See PERFORMANCE.md."""
import argparse
import datetime
import json
import math
import os
import sys

from extract import KPI_METRICS, ROOT, git

sys.path.insert(0, os.path.join(ROOT, "bench"))
import kpi_pr
import kpi_track


def snapshot(rev, path):
    commit = git("rev-parse", "--verify", "--end-of-options", rev + "^{commit}").strip()
    if not commit:
        raise ValueError(f"Cannot resolve commit {rev}")
    values = kpi_pr.parse(path)
    names = dict(kpi_track.KPIS)
    row = {"commit": commit}
    for key, col in KPI_METRICS.items():
        name = names[col]
        value = values.get(name)
        if value is None or not math.isfinite(value) or value <= 0:
            raise ValueError(f"{path} has no positive value for {name}")
        row[key] = value
    return row


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--date", required=True, type=datetime.date.fromisoformat)
    ap.add_argument("--env", required=True, help="CPU, Rust and Valgrind versions")
    ap.add_argument("--baseline", nargs=2, required=True, metavar=("REV", "LOG"))
    ap.add_argument("--optimized", nargs=2, required=True, metavar=("REV", "LOG"))
    args = ap.parse_args()
    data = dict(date=args.date.isoformat(), env=args.env, base=snapshot(*args.baseline), current=snapshot(*args.optimized))
    print(json.dumps(data, indent=2))


if __name__ == "__main__":
    main()
