#define __STDC_WANT_IEC_60559_TYPES_EXT__ 1
#define __STDC_WANT_IEC_60559_BFP_EXT__ 1
#include "check.h"
#include <fenv.h>
#include <float.h>
#include <math.h>
#include <stddef.h>
static void hex(const void *p, int n) { const unsigned char *b = p; while (n--) printf("%02x", b[n]); }
int main(void) {
    static const char *forms[] = {"%Lf", "%.0Lf", "%.30Lf", "%Le", "%.0Le", "%#.0Le", "%.40Le", "%Lg", "%.25Lg", "%#Lg", "%La", "%.0La", "%.3La", "%.20La", "%+30.10Lf|", "%-30.10Le|", "%030.5Lg|", "% LA", "%#.0La", "%LG", "%LF"};
    static const long double v[] = {0.0L, -0.0L, 1.0L, -1.5L, 0.1L, 123456789.987654321L, 1e18L, 9.9999999999999999999L, 0.5L, 2.5L, 1e-5L, 1e4000L, 3e-4940L, 1.18973149535723176502e4932L, 3.64519953188247460253e-4951L, 1.0L / 3, 0xf.8p0L, 0xf.fffffp0L, INFINITY, -INFINITY, NAN};
    for (int r = 0; r < 4; r++) {
        static const int R[] = {FE_TONEAREST, FE_UPWARD, FE_DOWNWARD, FE_TOWARDZERO}; fesetround(R[r]);
        for (unsigned i = 0; i < sizeof v / sizeof *v; i++) for (unsigned j = 0; j < sizeof forms / sizeof *forms; j++) { static char b[6000]; int n = snprintf(b, sizeof b, forms[j], v[i]); printf("%d %s %d %.300s\n", r, forms[j], n, b); }
        printf("%.3f %.0f %.2e %.3g %a %.1a %f\n", 1.0005, 2.5, 1.255, 1.2345, 1.0 / 3, 1.0 / 3, -0.0000005);
        static const char *t[] = {"0.1", "1e4932", "1.2e4932", "1e-4951", "1e-4966", "3.3621031431120935063e-4932", "0x1.8p3", "0x1.00000000000000008p0", "0x1.000000000000000080000001p0", "nan(0x1234)", "nan(12z)", "infinity", "infix", "1e", "1e+", ".", "-.5e1x", "  \t+7", "0x", "0x.8p1", "340282356779733661637539395458142568447", "340282356779733661637539395458142568448", "1.00000005960464477539062500000001", "7.0064923216240853e-46", "7.0064923216240854e-46", "2.2250738585072011e-308", "1.797693134862315807e308", "1.797693134862315808e308", "9007199254740993", "9007199254740992.99999999999999999999999"};
        for (unsigned i = 0; i < sizeof t / sizeof *t; i++) {
            char *e; printf("%s", t[i]); errno = 0; float f = strtof(t[i], &e); printf(" "); hex(&f, 4); printf(" %td %d", e - t[i], errno); errno = 0; double d = strtod(t[i], &e); printf(" "); hex(&d, 8); printf(" %td %d", e - t[i], errno);
            errno = 0; long double l = strtold(t[i], &e); printf(" "); hex(&l, 10); printf(" %td %d", e - t[i], errno); errno = 0; _Float128 q = strtof128(t[i], &e); printf(" "); hex(&q, 16); printf(" %td %d\n", e - t[i], errno);
        }
    }
    fesetround(FE_TONEAREST); char b[200];
    static const char *sf[] = {"%f", "%.20f", "%.35e", "%.36g", "%a", "%.4a", "%G", "%.0f"}; _Float128 q = 1.0f128 / 3, tiny = 6.47517511943802511092443895822764655e-4966f128;
    for (int i = 0; i < 8; i++) { I(strfromf128(b, 200, sf[i], q)); S(b); I(strfroml(b, 200, sf[i], 1.0L / 3)); S(b); I(strfromd(b, 200, sf[i], 1.0 / 3)); S(b); I(strfromf(b, 200, sf[i], 1.0f / 3)); S(b); } I(strfromf128(b, 200, "%.5e", tiny)); S(b); I(strfromf128(b, 4, "%.5e", q)); S(b);
    int n, i1 = 0, i2 = 0; long double l; double d; float f; char s[50] = "", c[4] = "", *m = NULL; long lo; short h; signed char hh; void *p = NULL; unsigned u;
    I(sscanf("12 -0x1f 077 9999999999", "%d %i %i %ld%n", &i1, &i2, &n, &lo, (int *)&u)); I(i1); I(i2); I(n); I(lo); I(u);
    I(sscanf("0.1 0.1 0.1", "%Lf %lf %f", &l, &d, &f)); hex(&l, 10); hex(&d, 8); hex(&f, 4); puts("");
    static const char *fs[] = {"1e+q", "1eq", "0xg", "nanx", "nax", "infx", "infinitx", "infinity", "-.5.5", ".", "+", "1.5e3e", "0x1.8p+", "", " "};
    for (int i = 0; i < 15; i++) { *c = '?'; d = 0; int r = sscanf(fs[i], "%lf%c", &d, c); printf("%s: %d %a %c\n", fs[i], r, d, *c); }
    I(sscanf("abc def", "%2s%c%*s %3[c-e]", s, c, b)); S(s); printf("%c\n", *c); S(b); I(sscanf("hello world", "%ms %m[a-o]", &m, &p)); S(m); S((char *)p); I(sscanf("]-x", "%[]-]", s)); S(s); I(sscanf("abc", "%[^b]%n", s, &n)); S(s); I(n);
    I(sscanf("b a", "%2$s %1$s", s, b)); S(s); S(b); I(sscanf("300 70000", "%hhd %hd", &hh, &h)); I(hh); I(h); I(sscanf("(nil) 0x12", "%p %p", &p, &m)); I(p == NULL); I((long)m); I(sscanf("99999999999999999999", "%ld", &lo)); I(lo); I(sscanf("12345", "%3d%d", &i1, &i2)); I(i1); I(i2);
    I(sscanf("", "%d", &i1)); I(sscanf("x", "%d", &i1)); I(sscanf("5", "%d%d", &i1, &i2)); I(sscanf(" ", " %c", c)); I(sscanf("5%", "%d%%%n", &i1, &n)); I(n); I(sscanf("-", "%d", &i1)); I(sscanf("0x", "%x%n", &u, &n)); I(sscanf("ab", "%5c", s)); I(sscanf("a", "a%d", &i1));
    printf("%s %.3s|%10s|%-10s|%c|%5c|%%|%p|%p\n", "x", "abcdef", "r", "l", 'c', 'd', (void *)0, (void *)0x1234); printf("%2$s %1$d %3$*4$d|\n", 5, "two", 7, 6); printf("%hhd %hd %ld %lld %jd %zd %td %#x %#o %+d % d %05d %-5d| %.3d %x\n", 300, 70000, 1L << 40, 1LL << 40, (intmax_t)5, (size_t)6, (ptrdiff_t)7, 255, 8, 5, 5, 42, 42, 7, -1);
    printf("%w8d %w16d %w32d %w64d %wf16d %wf32d\n", 300, 70000, 1 << 30, 1L << 40, 5L, 6L); errno = 2; printf("%m %n|\n", &n); I(n); printf("%b %#b %#B %.8b\n", 5, 5, 5, 5);
}
