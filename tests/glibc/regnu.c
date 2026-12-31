#include "check.h"
#include <regex.h>
extern char *re_comp(const char *); extern int re_exec(const char *);
static void try(const char *name, reg_syntax_t x, const char *p, const char *s) {
    struct re_pattern_buffer b; struct re_registers r; memset(&b, 0, sizeof b); memset(&r, 0, sizeof r); re_set_syntax(x); const char *e = re_compile_pattern(p, strlen(p), &b); printf("%s /%s/ '%s': ", name, p, s); if (e) { puts(e); return; }
    int n = strlen(s); int a = re_search(&b, s, n, 0, n, &r), z = re_search(&b, s, n, n, -n, NULL), m = re_match(&b, s, n, 0, NULL); printf("nsub %zu search %d back %d match %d", b.re_nsub, a, z, m); if (a >= 0) for (unsigned i = 0; i < r.num_regs; i++) printf(" (%d,%d)", r.start[i], r.end[i]); puts(""); regfree(&b);
}
int main(void) {
    static const struct { const char *n; reg_syntax_t x; } s[] = {{"emacs", RE_SYNTAX_EMACS}, {"awk", RE_SYNTAX_AWK}, {"grep", RE_SYNTAX_GREP}, {"egrep", RE_SYNTAX_EGREP}, {"basic", RE_SYNTAX_POSIX_BASIC}, {"extended", RE_SYNTAX_POSIX_EXTENDED}, {"ed", RE_SYNTAX_ED}};
    static const char *p[] = {"a+b", "a\\+b", "\\(a\\|b\\)c", "(a|b)c", "a{2}", "a\\{2\\}", "^b", "a^b", "a$", "$a", "*a", "[^a]b", "\\(.\\)\\1", "[[:digit:]]*x", "a.c", "[a-c]\\w", "(a", "a|b"};
    static const char *t[] = {"aab", "xbcaac", "a\nb", "a^b$a*a", "11aax", "a{2}(a|b)c"};
    for (int i = 0; i < 7; i++) for (int j = 0; j < 18; j++) for (int k = 0; k < 6; k++) try(s[i].n, s[i].x, p[j], t[k]);
    struct re_pattern_buffer b; memset(&b, 0, sizeof b); re_set_syntax(RE_SYNTAX_POSIX_EXTENDED); I(re_compile_pattern("bcd+", 4, &b) == NULL); I(re_search_2(&b, "abc", 3, "dde", 3, 0, 6, NULL, 6)); I(re_search_2(&b, "abc", 3, "dde", 3, 0, 6, NULL, 3)); I(re_match_2(&b, "abc", 3, "dde", 3, 1, NULL, 6)); struct re_registers r; regoff_t *st = malloc(40), *en = malloc(40); re_set_registers(&b, &r, 5, st, en); I(re_search(&b, "xbcd", 4, 0, 4, &r)); I(r.num_regs); I(r.start[0]); I(r.start[4]); char map[256]; b.fastmap = map; I(re_compile_fastmap(&b)); I(map['b']);
    S(re_comp("a.*z")); I(re_exec("xxabcz")); I(re_exec("nothing")); S(re_comp(NULL)); S(re_comp("[a")); regex_t re; I(regcomp(&re, "x", REG_NOSUB)); regmatch_t m = {5, 5}; I(regexec(&re, "axa", 1, &m, 0)); I(m.rm_so);
}
