#!/usr/bin/env python3
"""Compare two outputs of math.c: mathcmp.py REAL FLINT

Results that can be exact must be the same. The others may differ by a few units in the last
place, because glibc's own are off by that much; Bessel functions by more, near their zeros."""
import collections, sys

SIZES = {8: (24, 8), 16: (53, 11), 20: (64, 15), 32: (113, 15)}
LOOSE = {"j0", "j1", "y0", "y1", "jn", "yn"}
EXACT = set("round roundeven trunc floor ceil rint nearbyint fabs logb nextup nextdown fmod remainder remquo copysign fdim fmax fmin fmaxmag fminmag fmaximum fminimum fmaximum_mag fminimum_mag fmaximum_num fminimum_num fmaximum_mag_num fminimum_mag_num nextafter fma sqrt frexp modf scalbn ldexp scalbln canonicalize getpayload setpayload conj cproj creal cimag rounded nan".split())


def number(h):
    """(kind, sign, place on the number line)"""
    p, w = SIZES[len(h)]
    b = int(h, 16)
    if p == 64:
        e, m, neg = b >> 64 & 0x7FFF, b & (1 << 63) - 1, b >> 79
    else:
        e, m, neg = b >> (p - 1) & (1 << w) - 1, b & (1 << (p - 1)) - 1, b >> (p - 1 + w)
    kind = "number" if e != (1 << w) - 1 else "inf" if m == 0 else "nan"
    return kind, neg, e << (p - 1) if p != 64 else e << 63, m, p, e


def base(name):
    for s in ("f128", "l", "f"):
        if name.endswith(s) and name not in ("erf", "modf", "ceil"):
            name = name[: -len(s)]
            break
    return name.replace("_r", "")


def differ(name, a, b):
    if a == b:
        return None
    if len(a) not in SIZES or len(a) != len(b):
        return "not the same"
    x, y = number(a), number(b)
    if x[0] == y[0] == "nan":
        return None
    if x[0] != y[0] or x[0] == "inf":
        return "not the same"
    if x[1] != y[1] and (x[2] + x[3] == 0 or y[2] + y[3] == 0):
        return "sign of zero" if x[2] + x[3] == y[2] + y[3] else "not the same"
    n = abs((-1) ** x[1] * (x[2] + x[3]) - (-1) ** y[1] * (y[2] + y[3]))
    b_ = base(name)
    if b_ in EXACT or name.startswith(("f32", "f64")):
        return "not the same"
    allowed = 1 << 40 if b_ in LOOSE else 24
    return None if n <= allowed else f"{n} ulp"


real, flint = (open(p).read().split("\n") for p in sys.argv[1:3])
bad = collections.defaultdict(list)
count = 0
if len(real) != len(flint):
    print(f"{len(real)} lines from glibc, {len(flint)} from Flint")
for a, b in zip(real, flint):
    if not a or a == b:
        count += 1
        continue
    count += 1
    x, y = a.split(" "), b.split(" ")
    name = x[0]
    if len(x) != len(y) or x[: x.index("=")] != y[: y.index("=")]:
        bad[name, "different line"].append((a, b))
        continue
    raw = False
    for u, v in zip(x[x.index("=") + 1 : -1], y[y.index("=") + 1 : -1]):
        if raw and u != v:
            bad[name, "not the same bits"].append((a, b))
        elif not raw:
            d = differ(name, u, v)
            if d:
                bad[name, "ulp" if d.endswith("ulp") else d].append((a, b))
                break
        raw = u == "raw"
    if x[-1] != y[-1]:
        bad[name, f"errno {x[-1]}, not {y[-1]}"].append((a, b))
print(f"{count} results compared, {sum(map(len, bad.values()))} differ")
for (name, why), v in sorted(bad.items(), key=lambda i: -len(i[1])):
    print(f"{name}: {why} ({len(v)})  {v[0][0]}  |  {v[0][1][v[0][1].index('='):]}")
sys.exit(bool(bad) or len(real) != len(flint))
