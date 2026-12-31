#include "check.h"
#include <locale.h>
#include <math.h>
#include <uchar.h>
#include <wchar.h>
#include <wctype.h>
extern size_t mbrtoc8(unsigned char *, const char *, size_t, mbstate_t *), c8rtomb(char *, unsigned char, mbstate_t *);
static void W(const char *n, const wchar_t *s) { printf("%s =", n); if (!s) printf(" null"); else while (*s) printf(" %x", *s++); puts(""); }
static void all(void) {
    wchar_t b[200], c[20], *e, *p; int n, x; char s[50]; double d; long double l; float f; long lo;
    E(swprintf(b, 200, L"%d %5.2f|%-6ls|%6s|%lc|%c|%x", 42, 3.14159, L"wd", "nr", L'z', 'c', 255)); W("b", b); E(swprintf(b, 5, L"123456")); W("b", b); E(swprintf(b, 6, L"12345")); E(swprintf(b, 200, L"%ls|%10ls|%.2ls|%n", L"\u017c\u00f3\u0142\u0107", L"\u017c\u00f3", L"\u20ac\u20ac\u20ac", &n)); W("b", b); I(n);
    E(swprintf(b, 200, L"%s|%.3s|%6s", "\xc5\xbc\xc3\xb3\xc5\x82", "\xe2\x82\xac\xe2\x82\xac\xe2\x82\xac\xe2\x82\xac", "\xc3\xb3")); W("b", b); E(swprintf(b, 200, L"%s", "\xff")); E(swprintf(b, 200, L"%Lf %La %e", 1.0L / 3, 1.0L / 3, 1.0 / 3)); W("b", b);
    E(snprintf(s, 50, "%ls|%.4ls|%lc|%8ls", L"\u017c\u00f3", L"\u20ac\u20ac", L'\u0142', L"\u00f3")); S(s); E(snprintf(s, 50, "%lc", (wint_t)0xd800)); E(snprintf(s, 50, "%lc", (wint_t)0x110000));
    E(swscanf(L"12 3.5 abc \u017c\u00f3\u0142 0x1f", L"%d %lf %s %ls %li%n", &x, &d, s, b, &lo, &n)); I(x); D(d); S(s); W("b", b); I(lo); I(n); E(swscanf(L"\u017c\u00f3\u0142w", L"%2l[\u0100-\u01ff\u00f3]%lc%s", b, c, s)); b[2] = 0; c[1] = 0; W("b", b); W("c", c); S(s); E(sscanf("\xc5\xbc\xc3\xb3x", "%2ls%c", b, s)); W("b", b); printf("%c\n", *s); E(sscanf("\xc5\xbc\xc3\xb3x", "%lc%ls", c, b)); W("b", b); E(swscanf(L"", L"%d", &x)); E(swscanf(L"q", L"%d", &x)); E(swscanf(L"inf 1e5x", L"%Lf %f%lc", &l, &f, c)); I(isinf(l)); D(f);
    const wchar_t *t[] = {L"  -123x", L"0x7f", L"077", L"99999999999999999999", L"zz", L"\u2003 5", L"0b101", L""}; for (int i = 0; i < 8; i++) { E(wcstol(t[i], &e, 0)); I(e - t[i]); E(wcstoul(t[i], &e, 0)); I(e - t[i]); E(wcstol(t[i], &e, 36)); I(e - t[i]); D(wcstod(t[i], &e)); I(e - t[i]); D(wcstof(t[i], &e)); D(wcstold(t[i], NULL)); }
    wcscpy(b, L"one,,two;three"); for (p = wcstok(b, L",;", &e); p; p = wcstok(NULL, L",;", &e)) W("tok", p); I(e == NULL); wmemset(c, L'#', 20); I(wcpncpy(c, L"abc", 6) - c); I(c[5]); I(c[6]); I(wcschrnul(L"abc", L'b') - L"abc" >= 0); I(wcsncasecmp(L"ABC", L"abd", 2)); I(wcsncasecmp(L"ABC", L"abd", 3) < 0); I(wcscasecmp(L"\u017b", L"\u017c"));
    static const char *m[] = {"a", "\xc3\xb3", "\xe2\x82\xac", "\xf0\x9f\x98\x80", "", "\xff", "\xe2\x82"};
    for (int i = 0; i < 7; i++) { mbstate_t st = {0}; char16_t c16 = 0; char32_t c32 = 0; unsigned char c8 = 0; size_t z = strlen(m[i]) + 1; I(mbrtoc32(&c32, m[i], z, &st)); I(c32); memset(&st, 0, sizeof st); for (int k = 0; k < 2; k++) { I(mbrtoc16(&c16, m[i], z, &st)); I(c16); } memset(&st, 0, sizeof st); for (int k = 0; k < 4; k++) { I((int)mbrtoc8(&c8, m[i], z, &st)); I(c8); } memset(&st, 0, sizeof st); if (i == 6) { I(mbrtoc16(&c16, m[i], 2, &st)); I(mbrtoc16(&c16, "\xac", 1, &st)); I(c16); } }
    static const char16_t u[] = {0x61, 0x20ac, 0xd83d, 0xde00, 0xde00, 0xd83d, 0x61}; mbstate_t st = {0}; for (int i = 0; i < 7; i++) { memset(s, 0, 8); E(c16rtomb(s, u[i], &st)); if (i != 4) for (int k = 0; k < 4; k++) printf("%02x", (unsigned char)s[k]); puts(""); if (i == 4) memset(&st, 0, sizeof st); }
    static const unsigned char u8[] = {0x61, 0xe2, 0x82, 0xac, 0xf0, 0x9f, 0x98, 0x80, 0xc0}; memset(&st, 0, sizeof st); for (int i = 0; i < 9; i++) { memset(s, 0, 8); E(c8rtomb(s, u8[i], &st)); } memset(&st, 0, sizeof st); E(c32rtomb(s, 0x1f600, &st)); E(c32rtomb(s, 0xd800, &st));
}
int main(void) {
    printf("locale %s\n", setlocale(LC_ALL, "C.UTF-8")); all();
    wchar_t *w = NULL, b[50]; size_t n = 99; FILE *f = open_wmemstream(&w, &n); I(n); I(fwprintf(f, L"%ls %d", L"\u017c\u00f3\u0142", 7)); fflush(f); W("w", w); I(n); fputwc(L'\u20ac', f); fflush(f); I(n); I(fseek(f, 1, SEEK_SET)); fputwc(L'X', f); I(fclose(f)); W("w", w); I(n); free(w);
    f = tmpfile(); I(fwide(f, 0)); I(fwprintf(f, L"\u017c\u00f3 12\nline two\n")); I(fwide(f, 0) > 0); I(fprintf(f, "x")); rewind(f); int x; I(fwscanf(f, L"%ls %d", b, &x)); W("b", b); I(x); I(fgetwc(f)); W("line", fgetws(b, 50, f)); I(fgetwc(f) == WEOF); I(feof(f) != 0); fclose(f);
}
