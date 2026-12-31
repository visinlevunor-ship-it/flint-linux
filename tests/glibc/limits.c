#include "check.h"
#include <iconv.h>
#include <limits.h>
#include <malloc.h>
#include <signal.h>
/* What the system says about itself, character sets, and memory at round addresses. */
int main(void) {
    for (int i = -1; i < 256; i++) { errno = 0; long v = sysconf(i); if (i == 86 || i == 197) v = v > 0; printf("sysconf %d = %ld errno %d\n", i, v, errno); }
    static const char *p[] = {"/", "/tmp", "/proc", "/dev/null", "/nope", ""}; for (int j = 0; j < 6; j++) for (int i = -1; i < 23; i++) { errno = 0; long v = pathconf(p[j], i); printf("pathconf %s %d = %ld errno %d\n", p[j], i, v, errno); } errno = 0; I(fpathconf(-1, 3)); I(errno); char b[300]; for (int i = 0; i < 1160; i++) { if (i == 8) i = 990; size_t n = confstr(i, b, 300); printf("confstr %d = %zu %s\n", i, n, n ? b : ""); }
    static const char *cs[] = {"ISO-8859-1", "ISO-8859-2", "ISO-8859-3", "ISO-8859-5", "ISO-8859-7", "ISO-8859-8", "ISO-8859-9", "ISO-8859-13", "ISO-8859-15", "ISO-8859-16", "LATIN2", "CP1250", "CP1251", "CP1252", "CP1253", "CP1254", "CP1255", "CP1256", "CP1257", "CP1258", "WINDOWS-1250", "CP437", "CP850", "CP852", "CP866", "IBM852", "KOI8-R", "KOI8-U", "MACINTOSH", "TIS-620", "ASCII"};
    for (int i = 0; i < 31; i++) { iconv_t c = iconv_open("UTF-8", cs[i]), d = iconv_open(cs[i], "UTF-8"); printf("%s %d %d:", cs[i], c != (iconv_t)-1, d != (iconv_t)-1); if (c == (iconv_t)-1 || d == (iconv_t)-1) { puts(""); continue; } for (int k = 128; k < 256; k++) { char in = k, out[10] = "", back = 0, *ip = &in, *op = out; size_t il = 1, ol = 9; size_t r = iconv(c, &ip, &il, &op, &ol); if (r == (size_t)-1) { printf(" -%d", errno); iconv(c, NULL, NULL, NULL, NULL); continue; } iconv(c, NULL, NULL, &op, &ol); ip = out; il = op - out; char bb[8]; op = bb; ol = 8; iconv(d, &ip, &il, &op, &ol); iconv(d, NULL, NULL, &op, &ol); printf(" %s%s", out, bb[0] == in ? "" : "!"); } puts(""); iconv_close(c); iconv_close(d); } errno = 0; I(iconv_open("UTF-8", "NONSENSE") == (iconv_t)-1); I(errno);
    static const size_t al[] = {16, 64, 4096, 32768, 65536, 1 << 20, 1 << 24}; void *q[7]; for (int i = 0; i < 7; i++) { q[i] = NULL; I(posix_memalign(&q[i], al[i], 100)); I((size_t)q[i] % al[i]); memset(q[i], 7, 100); I(malloc_usable_size(q[i]) >= 100); } for (int i = 0; i < 7; i++) { q[i] = realloc(q[i], 70000); I(((char *)q[i])[99]); free(q[i]); } I(posix_memalign(&q[0], 24, 8)); I((size_t)memalign(65536, 1) % 65536); I((size_t)valloc(5) % 4096);
}
