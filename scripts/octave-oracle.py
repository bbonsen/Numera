#!/usr/bin/env python3
"""Run the shared corpus of .m snippets through Numera and through GNU Octave, and compare.

Each snippet in crates/numera-core/tests/oracle/ names the variables to compare on a line
`% check: a b c`. A line `% octave-pkg: control statistics` names Octave packages to load
first (Numera has those functions built in). A line `% matlab: f` names variables where Octave is known to differ from
MATLAB, and Numera follows MATLAB: their differences are shown but do not fail the run. The script appends code that prints each of them as one line,
`name|class|size|values` (numbers with 15 significant digits), runs the result in both
programs and compares the lines: name, class and size exactly, numbers to a relative
1e-9. A snippet that stops with an error prints `error|` instead, in either program.

    scripts/octave-oracle.py                 compare Numera with Octave (both must be installed)
    scripts/octave-oracle.py --record        write Octave's lines to tests/oracle/expected/
    scripts/octave-oracle.py --expected      compare Numera with the recorded lines (no Octave)
    scripts/octave-oracle.py la1 gl3         only the snippets whose names start with these

Options: --numera PATH (default target/debug/numera), --octave PATH (default octave-cli).
The exit status is 1 when any snippet differs. CI runs it on Linux with Octave from apt.
"""

import argparse
import math
import os
import re
import shutil
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
CORPUS = os.path.join(ROOT, "crates", "numera-core", "tests", "oracle")
EXPECTED = os.path.join(CORPUS, "expected")


def names_on(src, key):
    names = []
    for line in src.splitlines():
        m = re.match(r"\s*%\s*" + key + r":\s*([^(]*)", line)
        if m:
            names += m.group(1).split()
    return names


def checked_names(src):
    return names_on(src, "check")


def printer(name):
    """Code that prints one variable as `name|class|size|values`."""
    v = name
    return (
        f"fprintf('%s|%s|%s|', '{name}', class({v}), mat2str(size({v})));\n"
        f"if ischar({v}), fprintf('%s', {v}(:)');\n"
        f"elseif isnumeric({v}) || islogical({v})\n"
        f"  fprintf('%.15g ', real(double({v}(:))));\n"
        f"  if ~isreal({v}), fprintf('i '); fprintf('%.15g ', imag(double({v}(:)))); end\n"
        f"end\n"
        f"fprintf('\\n');\n"
    )


def wrapped(src, prelude=""):
    body = src.rstrip() + "\n" + "".join(printer(n) for n in checked_names(src))
    return prelude + "try\n" + body + "catch oracle_err__\n  fprintf('error|\\n');\nend\n"


def octave_prelude(src):
    """`pkg load` lines for the packages a snippet names (Octave only)."""
    return "".join(f"pkg load {p}\n" for p in names_on(src, "octave-pkg"))


def run(cmd, src, stem, prelude=""):
    with tempfile.TemporaryDirectory() as tmp:
        # an Octave script's file name must be a valid identifier
        path = os.path.join(tmp, f"oracle_{stem}.m")
        with open(path, "w") as f:
            f.write(wrapped(src, prelude))
        try:
            p = subprocess.run(cmd + [path], cwd=tmp, capture_output=True, text=True, timeout=120)
        except subprocess.TimeoutExpired:
            return ["error|timeout"]
    lines = [l.rstrip() for l in p.stdout.splitlines()]
    # only the lines the printer wrote: everything else is the program's own output
    return [l for l in lines if "|" in l]


def same_number(a, b):
    if a == b:
        return True
    try:
        x, y = float(a), float(b)
    except ValueError:
        return False
    if math.isnan(x) and math.isnan(y):
        return True
    return abs(x - y) <= 1e-9 * max(abs(x), abs(y)) + 1e-300


def same_line(a, b):
    pa, pb = a.split("|", 3), b.split("|", 3)
    if len(pa) != len(pb) or pa[:3] != pb[:3]:
        return False
    if len(pa) < 4:
        return True
    if pa[1] == "char":
        return pa[3] == pb[3]
    ta, tb = pa[3].split(), pb[3].split()
    return len(ta) == len(tb) and all(same_number(x, y) for x, y in zip(ta, tb))


def compare(name, got, want, matlab):
    diffs, known = [], []
    for k in range(max(len(got), len(want))):
        g = got[k] if k < len(got) else "(nothing)"
        w = want[k] if k < len(want) else "(nothing)"
        if not same_line(g, w):
            text = f"    Numera: {g}\n    Octave: {w}"
            (known if g.split("|")[0] in matlab else diffs).append(text)
    if diffs:
        print(f"DIFFERS {name}")
        print("\n".join(diffs))
    else:
        print(f"same    {name}")
    if known:
        print("  where Octave differs from MATLAB (not a failure):")
        print("\n".join(known))
    return not diffs


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("only", nargs="*", help="snippet name prefixes")
    ap.add_argument("--numera", default=os.path.join(ROOT, "target", "debug", "numera"))
    ap.add_argument("--octave", default="octave-cli")
    mode = ap.add_mutually_exclusive_group()
    mode.add_argument("--record", action="store_true", help="write Octave's lines to the expected folder")
    mode.add_argument("--expected", action="store_true", help="compare with the recorded lines, without Octave")
    args = ap.parse_args()

    stems = sorted(f[:-2] for f in os.listdir(CORPUS) if f.endswith(".m"))
    stems = [s for s in stems if not args.only or any(s.startswith(p) for p in args.only)]
    octave = [args.octave, "--no-gui", "--no-init-file", "--quiet"]
    # the snippets run in a scratch folder, so a relative path would not be found there
    numera = [os.path.abspath(args.numera), "run"]
    if not args.expected and shutil.which(args.octave) is None:
        sys.exit(f"{args.octave} not found: install GNU Octave, or use --expected")
    if not args.record and not os.path.exists(args.numera):
        sys.exit(f"{args.numera} not found: build it with cargo build -p numera-cli, or pass --numera")

    ok = True
    for stem in stems:
        with open(os.path.join(CORPUS, stem + ".m")) as f:
            src = f.read()
        if args.record:
            os.makedirs(EXPECTED, exist_ok=True)
            lines = run(octave, src, stem, octave_prelude(src))
            with open(os.path.join(EXPECTED, stem + ".out"), "w") as f:
                f.write("".join(l + "\n" for l in lines))
            print(f"recorded {stem}")
            continue
        if args.expected:
            path = os.path.join(EXPECTED, stem + ".out")
            if not os.path.exists(path):
                print(f"no record {stem}")
                continue
            with open(path) as f:
                want = [l.rstrip("\n") for l in f]
        else:
            want = run(octave, src, stem, octave_prelude(src))
        ok &= compare(stem, run(numera, src, stem), want, set(names_on(src, "matlab")))
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
