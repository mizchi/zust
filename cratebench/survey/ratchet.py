"""The crate support ratchet: the crate profiles that must build.

passing.txt holds it: a line `top N`, then one profile per line. Every profile listed must build on its surveyed
target, and so must every profile the survey measures among the top N crates of crates.tsv: the required tier, all of
which builds. The ranks after N are measured only. Neither part shrinks. The survey on main adds the tier's profiles
and extra.tsv's that build, and raises N by STEP, rank by rank, while every measured profile of the next STEP ranks
builds."""

import argparse
import json
import re
from pathlib import Path

STEP = 100
HEADER = ("# Crate profiles that must build on their surveyed targets, kept by the crate survey on main (ratchet.py).\n"
          "# `top N`: every profile the survey measures among the top N crates of crates.tsv must build too. The survey\n"
          f"# raises N by {STEP} when every measured profile of the next {STEP} ranks builds. Neither N nor the list goes down.\n")


def profile(row):
    features = sorted(set(filter(None, row["features"].split(","))))
    return f'{row["name"]}[{",".join(features)}]' if features else row["name"]


def measured(row):
    """whether the survey counts the profile: a library probed on its target, or a proc macro with a consumer probe
    (not one without, nor a crate for another platform)"""
    return row.get("kind") == "lib" or row.get("probe") == "native-proc-macro"


def load(path):
    """passing.txt: (the required tier N, the protected profiles). A file without a `top` line requires no tier"""
    top, profiles = 0, set()
    for line in path.read_text().splitlines():
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        m = re.fullmatch(r"top (\d+)", line)
        if m:
            top = int(m[1])
        else:
            profiles.add(line)
    return top, profiles


def read(path):
    return load(path)[1]


def write(path, top, profiles):
    path.write_text(HEADER + f"top {top}\n" + "".join(f"{key}\n" for key in sorted(profiles)))


def tier(crates, lo, hi):
    """the measured profiles ranked lo+1 to hi"""
    return [row for row in crates.values() if lo < row["rank"] <= hi and measured(row)]


def advance(top, crates, n_top):
    """the required tier after these results: N, raised by STEP while every measured profile of the next ranks builds
    (to the next multiple of STEP, and to the end of the list's top N at most)"""
    while top < n_top:
        nxt = min((top // STEP + 1) * STEP, n_top)
        if any(row["status"] != "builds" for row in tier(crates, top, nxt)):
            break
        top = nxt
    return top


def tighten(path, crates, n_top):
    """add what builds of the required tier (raised first, if it can be) and of the profiles after the top N
    (extra.tsv's); keep everything already there"""
    top, passing = load(path) if path.exists() else (0, set())
    top = advance(top, crates, n_top)
    passing.update(profile(row) for row in crates.values()
                   if row["status"] == "builds" and (row["rank"] <= top or row["rank"] > n_top))
    write(path, top, passing)


def failure(row, detail=""):
    error = f' ({row["first_error"]})' if row.get("first_error") else ""
    return f'{profile(row)} {row["version"]}: {row["status"]}{detail}{error}'


def regressions(required, crates, top=0):
    by_profile = {profile(row): row for row in crates.values()}
    failures = []
    for key in sorted(required):
        row = by_profile.get(key)
        if row is None:
            failures.append(f"{key}: missing from the current survey")
        elif row["status"] != "builds":
            failures.append(failure(row))
    for row in sorted(tier(crates, 0, top), key=lambda row: row["rank"]):
        if profile(row) not in required and row["status"] != "builds":
            failures.append(failure(row, f' (rank {row["rank"]}, in the required top {top})'))
    return failures


def report(required, crates, top=0):
    if not required and not top:
        print("No crate profiles are protected by the baseline.")
        return False
    failures = regressions(required, crates, top)
    n = len(required | {profile(row) for row in tier(crates, 0, top)})
    print(f"Crate support ratchet: {n - len(failures)}/{n} protected profiles build"
          + (f" (the listed ones and every measured one of the top {top})." if top else "."))
    for line in failures:
        print(f"- {line}")
    return not failures


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("command", choices=("check", "tighten"))
    parser.add_argument("baseline", type=Path)
    parser.add_argument("results", type=Path)
    args = parser.parse_args()
    results = json.loads(args.results.read_text())
    crates = results["crates"]
    if args.command == "tighten":
        tighten(args.baseline, crates, results["top"])
        return
    top, required = load(args.baseline)
    if not report(required, crates, top):
        raise SystemExit(1)


if __name__ == "__main__":
    main()
