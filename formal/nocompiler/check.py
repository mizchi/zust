#!/usr/bin/env python3
"""Checks the functions of one object (from zust-ncspike) against a contracts file with NoCompiler.

usage: check.py <nocompiler> <aarch64|riscv64> <outdir> <file.contracts>

For each `expect NAME VERDICT`: `safe skeleton` writes the function as text, the signature and loop invariants
of the contracts file are added as `#:` lines, and `safe check` gives the verdict. A checked function's text is
then tied to the object's bytes with `safe verify-text`.

A panic reporter gets a `where false` exit contract when every reference to it in the function is a call followed
by the call of `__zust_trap` (nops between). The contract treats the reporter and the following trap as a single
non-returning operation. NoCompiler rejects calls without contracts (`call-sig`).
"""
import re, subprocess, sys

NORETURN = "#: extern fn {} [] out {}: int where false stack 64"
# per target: the comment that ends an instruction line, a call, a nop, the result register
TARGETS = {
    "riscv64": ("#", r"call\s+(\w+)|jal\s+ra,\s*(\w+)", r"addi\s+zero,\s*zero,\s*0|nop", "a0"),
    "aarch64": ("//", r"bl\s+(\w+)", r"nop", "x0"),
}


def parse(path):
    sigs, invs, expects, cur = {}, {}, [], None
    for line in open(path, encoding="utf-8"):
        line = line.rstrip("\n")
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        word = line.split()[0]
        if word == "fn":
            cur = line.split()[1]
            sigs[cur] = [line]
        elif word == "inv":
            _, label, ann = line.split(None, 2)
            invs.setdefault(cur, []).append((label, ann))
            cur = None
        elif word == "expect":
            parts = line.split()
            expects.append((parts[1], parts[2:]))
            cur = None
        elif cur is not None and line.startswith(" "):
            sigs[cur].append(line.strip())
        else:
            sys.exit(f"{path}: cannot read: {line}")
    return sigs, invs, expects


def panic_callees(lines, target):
    comment, call, nop, _ = TARGETS[target]
    ins = [l.split(comment)[0].strip() for l in lines]
    ins = [l for l in ins if l and not l.endswith(":") and not l.startswith(".") and not re.fullmatch(nop, l)]
    callee = lambda l: (m := re.fullmatch(call, l)) and (m.group(1) or m.group(m.lastindex))
    panic_sites = {}
    for index, (a, b) in enumerate(zip(ins, ins[1:])):
        if (callee(a) or "").startswith("zust_") and callee(b) == "__zust_trap":
            panic_sites.setdefault(callee(a), set()).add(index)
    callers = []
    for name, sites in panic_sites.items():
        reference = re.compile(rf"\b{re.escape(name)}\b")
        if all(index in sites for index, instruction in enumerate(ins) if reference.search(instruction)):
            callers.append(name)
    return sorted(callers)


def run(*args):
    p = subprocess.run(args, capture_output=True, text=True)
    return p.returncode, p.stdout + p.stderr


def main():
    nc, target, outdir, contracts = sys.argv[1:5]
    sigs, invs, expects = parse(contracts)
    obj = f"{outdir}/{target}.o"
    fail = False
    for name, want in expects:
        rc, text = run(nc, "safe", "skeleton", "--function", name, obj)
        if rc != 0:
            print(f"FAIL {target} {name}: skeleton: {text.strip()}")
            fail = True
            continue
        lines = text.splitlines()
        body = []
        for l in lines:
            body.append(l)
            for label, ann in invs.get(name, []):
                if l == f"{label}:":
                    body.append(f"#: {ann}")
        missing = [lb for lb, _ in invs.get(name, []) if f"{lb}:" not in lines]
        if missing:
            print(f"FAIL {target} {name}: the skeleton has no label {', '.join(missing)} (the code moved: update the contracts)")
            fail = True
            continue
        head = ["#: " + l for l in sigs[name]]
        externs = [NORETURN.format(c, TARGETS[target][3]) for c in panic_callees(lines, target) + ["__zust_trap"]]
        path = f"{outdir}/{name}.s"
        with open(path, "w", encoding="utf-8") as f:
            f.write("\n".join(externs + head + body) + "\n")
        rc, out = run(nc, "safe", "check", path)
        got = ["checked"] if rc == 0 else ["reject", m.group(1)] if (m := re.search(r"REJECTED \S+ \[([\w-]+)\]", out)) else ["error"]
        out = out.strip()
        first = out.splitlines()[0] if out else ""
        if got != want:
            print(f"FAIL {target} {name}: expected {' '.join(want)}, got {' '.join(got)}\n{out}")
            fail = True
            continue
        if got == ["checked"]:
            rc, vt = run(nc, "safe", "verify-text", path, obj)
            if rc != 0:
                print(f"FAIL {target} {name}: verify-text: {vt.strip()}")
                fail = True
                continue
            first += "; " + vt.strip().splitlines()[-1].split(": ", 1)[-1]
        print(f"ok   {target} {name} ({' '.join(want)}): {first}")
    sys.exit(1 if fail else 0)


main()
