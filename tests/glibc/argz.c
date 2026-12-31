#include "check.h"
#include <argz.h>
#include <envz.h>
static void show(const char *z, size_t n) { printf("%zu:", n); for (size_t i = 0; i < n; i++) putchar(z[i] ? z[i] : '|'); puts(""); }
int main(void) {
    char *z, *av[] = {"a", "bb", "", "ccc", NULL}, *out[8]; size_t n; unsigned c = 0;
    I(argz_create(av, &z, &n)); show(z, n); I(argz_count(z, n)); I(argz_add(&z, &n, "dd")); I(argz_add_sep(&z, &n, ":x::y:", ':')); show(z, n);
    argz_extract(z, n, out); for (int i = 0; out[i]; i++) S(out[i]);
    argz_insert(&z, &n, argz_next(z, n, z), "INS"); show(z, n); argz_insert(&z, &n, z + n - 2, "MID"); show(z, n); I(argz_insert(&z, &n, z + n + 5, "no"));
    argz_delete(&z, &n, argz_next(z, n, z)); show(z, n); I(argz_replace(&z, &n, "c", "XY", &c)); I(c); show(z, n); argz_stringify(z, n, ','); S(z); free(z);
    I(argz_create_sep("one two  three ", ' ', &z, &n)); show(z, n); I(argz_append(&z, &n, "p\0q", 4)); show(z, n); free(z); I(argz_create_sep("", ' ', &z, &n)); I(z == NULL); I(n);
    char *e = NULL; size_t en = 0; envz_add(&e, &en, "A", "1"); envz_add(&e, &en, "B", "2"); envz_add(&e, &en, "NOVAL", NULL); envz_add(&e, &en, "A", "3"); show(e, en);
    S(envz_get(e, en, "A")); S(envz_get(e, en, "NOVAL")); S(envz_get(e, en, "ZZ")); S(envz_entry(e, en, "NOVAL")); S(envz_entry(e, en, "B=9"));
    char *f = NULL; size_t fn = 0; envz_add(&f, &fn, "A", "9"); envz_add(&f, &fn, "C", "4"); envz_merge(&e, &en, f, fn, 0); show(e, en); envz_merge(&e, &en, f, fn, 1); show(e, en);
    envz_strip(&e, &en); show(e, en); envz_remove(&e, &en, "B"); show(e, en);
}
