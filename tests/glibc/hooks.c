#include "check.h"
#include <printf.h>
struct point { int x, y; };
static int pt; static int bit;
static void read_point(void *mem, va_list *ap) { *(struct point *)mem = va_arg(*ap, struct point); }
static int show_point(FILE *f, const struct printf_info *i, const void *const *a) { const struct point *p = *(const struct point *const *)a[0]; return fprintf(f, "(%*d,%d)%s%s", i->width, p->x, p->y, i->left ? "L" : "", i->alt ? "#" : ""); }
static int info_point(const struct printf_info *i, size_t n, int *t, int *s) { if (n) { t[0] = pt; s[0] = sizeof(struct point); } return 1; }
static int show_two(FILE *f, const struct printf_info *i, const void *const *a) { return fprintf(f, "<%s:%d:%d:%d:%d:%c>", *(const char *const *)a[0], *(const int *)a[1], i->prec, i->is_long, !!(i->user & bit), i->pad); }
static int info_two(const struct printf_info *i, size_t n, int *t, int *s) { if (n > 1) { t[0] = PA_STRING; t[1] = PA_INT; s[0] = sizeof(char *); s[1] = sizeof(int); } return 2; }
int main(void) {
    pt = register_printf_type(read_point); I(pt >= PA_LAST); I(register_printf_specifier('P', show_point, info_point)); I(register_printf_specifier('Y', show_two, info_two)); bit = register_printf_modifier(L"QQ"); I(bit > 0); E(register_printf_specifier(300, show_two, info_two));
    struct point p = {3, -4}; I(printf("a %P b %-#5P c %d\n", p, p, 9)); I(printf("%.7lY %QQY %05Y\n", "one", 1, "two", 2, "three", 3)); char b[100]; I(snprintf(b, 100, "%P!", p)); S(b);
    I(register_printf_specifier('H', printf_size, printf_size_info)); I(register_printf_specifier('W', printf_size, printf_size_info)); register_printf_specifier('h' + 0, NULL, NULL);
    double v[] = {0, 1, 999, 1000, 1024, 1536, 123456789, -5e6, 1e30, 0.5}; for (int i = 0; i < 10; i++) I(printf("%H|%.1H|%12H|%-12.0H|\n", v[i], v[i], v[i], v[i])); register_printf_specifier('k', printf_size, printf_size_info); for (int i = 0; i < 10; i++) I(printf("%k|%.0k|%012.2k|%+k\n", v[i], v[i], v[i], v[i])); I(printf("%LH\n", 2.5e6L));
}
