#include "check.h"
#include <langinfo.h>
#include <locale.h>
#include <monetary.h>
#include <time.h>
#include <wchar.h>
#include <wctype.h>
/* What locales say: every text, and which characters are what. */
static void show(const char *l) {
    printf("== %s %d\n", l, setlocale(LC_ALL, l) != NULL); static const int from[] = {CODESET, RADIXCHAR, THOUSEP, ABDAY_1, ERA, ERA_D_FMT, ALT_DIGITS, ERA_D_T_FMT, ERA_T_FMT, YESEXPR, NOEXPR, CRNCYSTR}, n[] = {1, 1, 1, 44, 1, 1, 1, 1, 1, 1, 1, 1};
    for (int i = 0; i < 12; i++) for (int k = 0; k < n[i]; k++) printf("%d+%d <%s>\n", i, k, nl_langinfo(from[i] + k)); struct lconv *c = localeconv();
    printf("<%s> <%s> <%s> <%s> <%s> <%s> <%s> <%s> <%s>", c->decimal_point, c->thousands_sep, c->grouping, c->int_curr_symbol, c->currency_symbol, c->mon_decimal_point, c->mon_thousands_sep, c->positive_sign, c->negative_sign); printf(" %d %d %d %d %d %d %d %d\n", c->int_frac_digits, c->frac_digits, c->p_cs_precedes, c->p_sep_by_space, c->n_cs_precedes, c->n_sep_by_space, c->p_sign_posn, c->n_sign_posn);
    int utf8 = l[1] != 0; if (utf8) I(MB_CUR_MAX); struct tm t = {.tm_year = 126, .tm_mon = 11, .tm_mday = 31, .tm_hour = 23, .tm_min = 5, .tm_wday = 4, .tm_yday = 364}; char b[300]; static const char *f = "aAbBcCdDeFgGhHIjklmMnpPrRsStTuUVwWxXyYzZ%+E"; for (const char *p = f; *p; p++) { char x[4] = {'%', *p, 0}; if (*p == 's' || *p == 'z' || *p == 'Z' || *p == '+' || *p == 'E') continue; strftime(b, 300, x, &t); printf("%s <%s>\n", x, b); } static const char *g[] = {"%Ec", "%EC", "%Ex", "%Od", "%Oy", "%-d", "%_d", "%05d", "%^a", "%#Z", "%^B", "%10Y", "%-I", "%Ob", "%OB"}; for (int i = 0; i < 15; i++) { strftime(b, 300, g[i], &t); printf("%s <%s>\n", g[i], b); }
    if (!utf8) return; /* flint-glibc knows all of Unicode in "C" too */
    int s[12] = {0}; for (unsigned c = 0; c < 0x3000; c++) { int m = !!iswalnum(c) | !!iswalpha(c) << 1 | !!iswblank(c) << 2 | !!iswcntrl(c) << 3 | !!iswdigit(c) << 4 | !!iswgraph(c) << 5 | !!iswlower(c) << 6 | !!iswprint(c) << 7 | !!iswpunct(c) << 8 | !!iswspace(c) << 9 | !!iswupper(c) << 10 | !!iswxdigit(c) << 11; for (int i = 0; i < 12; i++) s[i] += (m >> i & 1) * (c % 251 + 1); } for (int i = 0; i < 12; i++) printf(" %d", s[i]); puts(""); unsigned long up = 0, lo = 0, w = 0; for (unsigned c = 0; c < 0x20000; c++) { up = up * 31 + towupper(c); lo = lo * 31 + towlower(c); w = w * 31 + wcwidth(c); } printf("%lx %lx %lx\n", up, lo, w);
}
int main(void) { show("C"); show("C.UTF-8"); }
