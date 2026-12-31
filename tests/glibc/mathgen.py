#!/usr/bin/env python3
"""Write math.c: every libm function in every format, on special and ordinary values.

  mathgen.py > math.c       (run.sh does this)

Each line it prints is "function arguments = result errno", numbers as raw bytes; mathcmp.py
compares two such outputs, allowing for the last bits of values that cannot be exact."""
ONE = "sin cos tan asin acos atan sinh cosh tanh asinh acosh atanh exp exp2 exp10 expm1 log log2 log10 log1p cbrt sqrt erf erfc tgamma lgamma j0 j1 y0 y1 round roundeven trunc floor ceil rint nearbyint fabs logb nextup nextdown".split()
TWO = "atan2 hypot pow fmod remainder copysign fdim fmax fmin fmaxmag fminmag fmaximum fminimum fmaximum_mag fminimum_mag fmaximum_num fminimum_num fmaximum_mag_num fminimum_mag_num nextafter".split()
CPX = "cacos cacosh casin casinh catan catanh ccos ccosh cexp clog clog10 conj cproj csin csinh csqrt ctan ctanh".split()
F = [("f", "float", "f", 4), ("d", "double", "", 8), ("l", "long double", "l", 10), ("q", "_Float128", "f128", 16)]
o = print
o('''#define _GNU_SOURCE
#define __STDC_WANT_IEC_60559_TYPES_EXT__ 1
#define __STDC_WANT_IEC_60559_FUNCS_EXT__ 1
#define __STDC_WANT_IEC_60559_BFP_EXT__ 1
#include <complex.h>
#include <errno.h>
#include <fenv.h>
#include <math.h>
#include <stdio.h>
#include <string.h>
static void hex(const void *p, int n) { const unsigned char *b = p; putchar(' '); while (n--) printf("%02x", b[n]); }
#define START(name) errno = 0; fputs(name, stdout)
#define END printf(" %d\\n", errno)
static const _Float128 v[] = {0.0f128, -0.0f128, 1.0f128, -1.0f128, 0.5f128, -0.5f128, 2.0f128, -2.0f128, 3.0f128, -3.0f128, 1.5f128, 2.5f128, -2.5f128, 0.1f128, -0.7f128, 0.9999f128, -1.0001f128,
  7.25f128, -11.375f128, 30.1f128, 100.7f128, -150.3f128, 1e-3f128, -1e-9f128, 1e-20f128, 1e10f128, -1e18f128, 88.8f128, 709.5f128, -745.3f128, 11350.0f128, 1e30f128, 4503599627370497.5f128, __builtin_inff128(), -__builtin_inff128(), __builtin_nanf128("")};
#define N (int)(sizeof v / sizeof *v)''')
for k, t, s, n in F:
    o(f"static void one_{k}(void) {{ for (int i = 0; i < N; i++) {{ {t} x = v[i], r; long long m; int e;")
    for f in ONE:
        o(f'  START("{f}{s}"); hex(&x, {n}); r = {f}{s}(x); fputs(" =", stdout); hex(&r, {n}); END;')
    for f, c in (("lrint", ""), ("llrint", ""), ("lround", ""), ("llround", ""), ("ilogb", ""), ("llogb", "")):
        o(f'  START("{f}{s}"); hex(&x, {n}); m = {f}{s}(x); printf(" = %lld", m); END;')
    for how in range(5):
        for w in (1, 8, 64):
            for f in ("fromfp", "fromfpx", "ufromfp", "ufromfpx"):
                o(f'  START("{f}{s}"); hex(&x, {n}); m = {f}{s}(x, {how}, {w}); printf(" {how} {w} = %lld", m); END;')
    o(f'  START("frexp{s}"); hex(&x, {n}); e = 0; r = frexp{s}(x, &e); if (!isfinite(x)) e = 0; printf(" = %d", e); hex(&r, {n}); END;')
    o(f'  START("modf{s}"); hex(&x, {n}); {t} w; r = modf{s}(x, &w); fputs(" =", stdout); hex(&r, {n}); hex(&w, {n}); END;')
    o(f'  START("sincos{s}"); hex(&x, {n}); {t} a, b; sincos{s}(x, &a, &b); fputs(" =", stdout); hex(&a, {n}); hex(&b, {n}); END;')
    o(f'  START("lgamma{s}_r"); hex(&x, {n}); e = 9; r = lgamma{s}_r(x, &e); printf(" = %d", isnan(x) ? 0 : e); hex(&r, {n}); END;')
    o(f'  START("class{s}"); hex(&x, {n}); printf(" = %d %d %d %d", __fpclassify{s}(x), !!__signbit{s}(x), __isinf{s}(x), !!__isnan{s}(x)); END;')
    o(f'  START("canonicalize{s}"); hex(&x, {n}); e = canonicalize{s}(&r, &x); printf(" = %d", e); hex(&r, {n}); END;')
    o(f'  START("getpayload{s}"); hex(&x, {n}); r = getpayload{s}(&x); fputs(" =", stdout); hex(&r, {n}); END;')
    o(f'  START("setpayload{s}"); hex(&x, {n}); e = setpayload{s}(&r, x); printf(" = %d raw", e); hex(&r, {n}); e = setpayloadsig{s}(&r, x); printf(" %d raw", e); hex(&r, {n}); END;')
    for m in (-3, 0, 1, 40, -20000, 20000):
        for f in ("scalbn", "ldexp", "scalbln"):
            o(f'  START("{f}{s}"); hex(&x, {n}); r = {f}{s}(x, {m}); fputs(" {m} =", stdout); hex(&r, {n}); END;')
    for m in (0, 1, 2, -3, 9, 60):
        for f in ("jn", "yn"):
            o(f'  START("{f}{s}"); hex(&x, {n}); r = {f}{s}({m}, x); fputs(" {m} =", stdout); hex(&r, {n}); END;')
    o("}}")
    o(f"static void two_{k}(void) {{ for (int i = 0; i < N; i++) for (int j = 0; j < N; j++) {{ {t} x = v[i], y = v[j], z = v[(i * 7 + j) % N], r; int e;")
    for f in TWO:
        o(f'  START("{f}{s}"); hex(&x, {n}); hex(&y, {n}); r = {f}{s}(x, y); fputs(" =", stdout); hex(&r, {n}); END;')
    o(f'  START("remquo{s}"); hex(&x, {n}); hex(&y, {n}); e = 0; r = remquo{s}(x, y, &e); printf(" = %d", isfinite(x) && y != 0 && !isnan(y) ? e & 7 : 0); hex(&r, {n}); END;')
    o(f'  START("fma{s}"); hex(&x, {n}); hex(&y, {n}); hex(&z, {n}); r = fma{s}(x, y, z); fputs(" =", stdout); hex(&r, {n}); END;')
    o(f'  START("order{s}"); hex(&x, {n}); hex(&y, {n}); printf(" = %d %d %d", !!totalorder{s}(&x, &y), !!totalordermag{s}(&x, &y), !!__iseqsig{s}(x, y)); END;')
    o("}}")
    c = {"f": "_Complex float", "d": "_Complex double", "l": "_Complex long double", "q": "_Complex _Float128"}[k]
    m = {"f": "CMPLXF", "d": "CMPLX", "l": "CMPLXL", "q": "CMPLXF128"}[k]
    o(f"static void cpx_{k}(void) {{ for (int i = 0; i < N; i++) for (int j = 0; j < N; j++) {{ {t} p[2] = {{v[i], v[j]}}, r; {c} z, w, u; memcpy(&z, p, sizeof z); {t} q[2] = {{v[(i * 5 + j) % N], v[(i + 3 * j) % N]}}; memcpy(&u, q, sizeof u);")
    for f in CPX:
        o(f'  START("{f}{s}"); hex(p, {n}); hex(p + 1, {n}); w = {f}{s}(z); fputs(" =", stdout); hex(&w, {n}); hex(({t} *)&w + 1, {n}); END;')
    for f in ("cabs", "carg", "creal", "cimag"):
        o(f'  START("{f}{s}"); hex(p, {n}); hex(p + 1, {n}); r = {f}{s}(z); fputs(" =", stdout); hex(&r, {n}); END;')
    o(f'  if (isfinite(p[0]) && isfinite(p[1]) && isfinite(q[0]) && isfinite(q[1]) && (p[0] || p[1])) {{ START("cpow{s}"); hex(p, {n}); hex(p + 1, {n}); hex(q, {n}); hex(q + 1, {n}); w = cpow{s}(z, u); fputs(" =", stdout); hex(&w, {n}); hex(({t} *)&w + 1, {n}); END; }}')
    o("}}")
o("static void narrow(void) { for (int i = 0; i < N; i++) for (int j = 0; j < N; j++) { double d = v[i], e = v[j], g = v[(i + j) % N]; long double l = v[i], m = v[j], h = v[(i + j) % N]; _Float128 q = v[i], p = v[j], u = v[(i + j) % N]; float f; double x; _Float64x y;")
for op in ("add", "sub", "mul", "div", "sqrt", "fma"):
    a = lambda *x: ", ".join(x[: {"sqrt": 1, "fma": 3}.get(op, 2)])
    for name, res, size, args, asize in [(f"f{op}", "f", 4, a("d", "e", "g"), 8), (f"f{op}l", "f", 4, a("l", "m", "h"), 10), (f"d{op}l", "x", 8, a("l", "m", "h"), 10), (f"f32{op}f128", "f", 4, a("q", "p", "u"), 16), (f"f64{op}f128", "x", 8, a("q", "p", "u"), 16), (f"f64x{op}f128", "y", 10, a("q", "p", "u"), 16)]:
        shown = " ".join(f"hex(&{z}, {asize});" for z in args.split(", "))
        o(f'  START("{name}"); {shown} {res} = {name}({args}); fputs(" =", stdout); hex(&{res}, {size}); END;')
o("}}")
o("int main(void) { " + " ".join(f"one_{k}(); two_{k}(); cpx_{k}();" for k, *_ in F) + ''' narrow();
  const char *tags[] = {"", "1", "0x1234", "017", "junk", "99999999999"}; for (int i = 0; i < 6; i++) { float f = nanf(tags[i]); double d = nan(tags[i]); long double l = nanl(tags[i]); _Float128 q = nanf128(tags[i]); printf("nan %d = raw", i); hex(&f, 4); fputs(" raw", stdout); hex(&d, 8); fputs(" raw", stdout); hex(&l, 10); fputs(" raw", stdout); hex(&q, 16); puts(" 0"); }
  femode_t m; fesetround(FE_UPWARD); fegetmode(&m); fesetmode(FE_DFL_MODE); printf("mode = %d", fegetround()); fesetmode(&m); printf(" %d 0\\n", fegetround());
  for (int i = 0; i < 4; i++) { static const int R[] = {FE_TONEAREST, FE_UPWARD, FE_DOWNWARD, FE_TOWARDZERO}; fesetround(R[i]); narrow(); for (int j = 0; j < N; j++) { long double x = rintl(v[j]), y = nearbyintl(v[j]); _Float128 q = rintf128(v[j]), s = sqrtf128(v[j]); START("rounded"); printf(" %d %d =", i, j); hex(&x, 10); hex(&y, 10); hex(&q, 16); hex(&s, 16); printf(" %lld", llrintl(v[j])); END; } } }''')
