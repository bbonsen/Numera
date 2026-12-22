#!/usr/bin/env python3
"""Run the shared corpus of .m snippets through Numera and through GNU Octave, and compare.

Each snippet in crates/numera-core/tests/oracle/ names the variables to compare on a line
`% check: a b c`. A line `% octave-pkg: control statistics` names Octave packages to load
first (Numera has those functions built in). A line `% matlab: f` names variables where Octave
is known to differ from MATLAB, and Numera follows MATLAB: their differences are shown but do
not fail the run.

Each line of a snippet runs in its own `try`, so a function one program lacks costs only the
variables that line sets. (A snippet with a multi-line block, such as `for`, `if` or `%{`, runs
in one `try` as a whole.) A failing line prints `error|LINE|message`; the messages are shown,
and the variables it would have set print as `name|missing`. The script then prints each
checked variable as one line, `name|class|size|values` (numbers with 15 significant digits),
and compares the two programs variable by variable: class and size exactly, numbers to a
relative 1e-9. Octave's NA counts as NaN.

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
    """Code that prints one variable as `name|class|size|values`, or `name|missing`."""
    v = name
    return (
        f"if ~exist('{name}', 'var'), fprintf('{name}|missing\\n'); else\n"
        f"fprintf('%s|%s|%s|', '{name}', class({v}), mat2str(size({v})));\n"
        f"if ischar({v}), fprintf('%s', {v}(:)');\n"
        f"elseif isnumeric({v}) || islogical({v})\n"
        f"  fprintf('%.15g ', real(double({v}(:))));\n"
        f"  if ~isreal({v}), fprintf('i '); fprintf('%.15g ', imag(double({v}(:)))); end\n"
        f"end\n"
        f"fprintf('\\n'); end\n"
    )


BLOCK = re.compile(r"^\s*(for|parfor|if|while|do|switch|try|function|unwind_protect)\b|%\{|\.\.\.\s*(%.*)?$")


def catcher(line_no):
    return (f"catch oracle_err__, fprintf('error|{line_no}|%s\\n', "
            f"strrep(oracle_err__.message, char(10), ' ')); end\n")


def wrapped(src, prelude=""):
    lines = src.rstrip().splitlines()
    if any(BLOCK.search(l) for l in lines):
        body = "try\n" + "\n".join(lines) + "\n" + catcher(0)
    else:
        body = ""
        for k, l in enumerate(lines, 1):
            if l.strip() and not l.strip().startswith("%"):
                body += f"try, {l}\n{catcher(k)}"
    return prelude + body + "".join(printer(n) for n in checked_names(src))


def octave_prelude(src):
    """`pkg load` lines for the packages a snippet names (Octave only)."""
    return "".join(f"try, pkg('load', '{p}');\n{catcher(0)}" for p in names_on(src, "octave-pkg"))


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


def as_number(t):
    return math.nan if t == "NA" else float(t)


def same_number(a, b):
    if a == b:
        return True
    try:
        x, y = as_number(a), as_number(b)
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


def by_name(lines):
    """The variable lines by name, and the error lines."""
    values, errors = {}, []
    for l in lines:
        name = l.split("|", 1)[0]
        if name == "error":
            errors.append(l)
        else:
            values[name] = l
    return values, errors


def compare(name, names, got, want, matlab):
    (gv, ge), (wv, we) = by_name(got), by_name(want)
    diffs, known = [], []
    for n in names:
        g, w = gv.get(n, "(nothing)"), wv.get(n, "(nothing)")
        if not same_line(g, w):
            (known if n in matlab else diffs).append(f"    Numera: {g}\n    Octave: {w}")
    print(f"{'DIFFERS' if diffs else 'same   '} {name}")
    if diffs:
        print("\n".join(diffs))
    for who, errors in (("Numera", ge), ("Octave", we)):
        for e in errors:
            _, line, msg = (e.split("|", 2) + ["", ""])[:3]
            where = f"line {line}" if line != "0" else "the snippet"
            print(f"  {who} error in {where}: {msg}")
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
        ok &= compare(stem, checked_names(src), run(numera, src, stem), want, set(names_on(src, "matlab")))
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
