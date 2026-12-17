"""Track the crate profiles that have built in the survey."""

import argparse
import json
from pathlib import Path

HEADER = "# Crate profiles that have built on their surveyed targets. Maintained by the crate survey.\n"


def profile(row):
    features = sorted(set(filter(None, row["features"].split(","))))
    return f'{row["name"]}[{",".join(features)}]' if features else row["name"]


def read(path):
    return {line.strip() for line in path.read_text().splitlines()
            if line.strip() and not line.lstrip().startswith("#")}


def tighten(path, crates):
    passing = read(path) if path.exists() else set()
    passing.update(profile(row) for row in crates.values() if row["status"] == "builds")
    path.write_text(HEADER + "".join(f"{key}\n" for key in sorted(passing)))


def regressions(required, crates):
    by_profile = {profile(row): row for row in crates.values()}
    failures = []
    for key in sorted(required):
        row = by_profile.get(key)
        if row is None:
            failures.append(f"{key}: missing from the current survey")
        elif row["status"] != "builds":
            detail = f' ({row["first_error"]})' if row.get("first_error") else ""
            failures.append(f'{key} {row["version"]}: {row["status"]}{detail}')
    return failures


def report(required, crates):
    if not required:
        print("No crate profiles are protected by the baseline.")
        return False
    failures = regressions(required, crates)
    print(f"Crate support ratchet: {len(required) - len(failures)}/{len(required)} protected profiles build.")
    for failure in failures:
        print(f"- {failure}")
    return not failures


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=("check", "tighten"))
    parser.add_argument("baseline", type=Path)
    parser.add_argument("results", type=Path)
    args = parser.parse_args()
    crates = json.loads(args.results.read_text())["crates"]
    if args.command == "tighten":
        tighten(args.baseline, crates)
    elif not report(read(args.baseline), crates):
        raise SystemExit(1)


if __name__ == "__main__":
    main()
