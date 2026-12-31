#!/usr/bin/env python3
"""Write vector.c: every libmvec function on a few numbers. glibc's own are right to about 4 units
in the last place, so only the first digits are printed."""
ONE = "acos acosh asin asinh atan atanh cbrt cos cosh erf erfc exp exp10 exp2 expm1 log log10 log1p log2 sin sinh tan tanh".split()
print('''#include <immintrin.h>
#include <stdio.h>
#define SHOW(name, type, n, fmt, v) do { type r_[n]; memcpy(r_, &(v), sizeof r_); printf("%s", name); for (int k = 0; k < n; k++) printf(fmt, r_[k]); puts(""); } while (0)
#include <string.h>''')
calls = []
for isa, target, bits, reg in (("b", "sse4.2", 128, "__m128"), ("c", "avx", 256, "__m256"), ("d", "avx2", 256, "__m256"), ("e", "avx512f", 512, "__m512")):
    body = []
    for f, t, size, vt, fmt in (("", "double", 64, reg + "d", '" %.12g"'), ("f", "float", 32, reg, '" %.4g"')):
        n = bits // size
        body.append(f"{t} a{f}[{n}], b{f}[{n}]; {vt} x{f}, y{f}, r{f};")
        for lo in (0.11, 1.3):
            body.append(f"for (int i = 0; i < {n}; i++) {{ a{f}[i] = {lo} + i * 0.05; b{f}[i] = 2.5 - i * 0.11; }} memcpy(&x{f}, a{f}, sizeof x{f}); memcpy(&y{f}, b{f}, sizeof y{f});")
            for name in ONE:
                if lo > 1 and name in ("acos", "asin", "atanh") or lo < 1 and name == "acosh":
                    continue
                s = f"_ZGV{isa}N{n}v_{name}{f}"
                print(f"extern {vt} {s}({vt});") if lo < 1 or name == "acosh" else None
                body.append(f'r{f} = {s}(x{f}); SHOW("{s}", {t}, {n}, {fmt}, r{f});')
        for name in ("atan2", "hypot", "pow"):
            s = f"_ZGV{isa}N{n}vv_{name}{f}"
            print(f"extern {vt} {s}({vt}, {vt});")
            body.append(f'r{f} = {s}(x{f}, y{f}); SHOW("{s}", {t}, {n}, {fmt}, r{f});')
    print(f'__attribute__((target("{target}"))) static void isa_{isa}(void) {{ {" ".join(body)} }}')
    calls.append(f'if (__builtin_cpu_supports("{target}")) isa_{isa}();')
# sincos through the loops compilers make of it
print("int main(void) { " + " ".join(calls) + " }")
