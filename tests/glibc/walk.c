#include "check.h"
#include <fcntl.h>
#include <ftw.h>
#include <sys/stat.h>
static char *seen[100]; static int n, stop = -1, how; static const char *what;
static int add(const char *p, const struct stat *s, int t, int base, int level) { char b[300]; if (!strncmp(p, "/tmp/flint-walk-", 16)) p += 22; snprintf(b, 300, "%s type %d base %d level %d size %lld", p, t, base, level, S_ISREG(s->st_mode) ? (long long)s->st_size : -1); seen[n++] = strdup(b); return what && strstr(p, what) ? how : 0; }
static int one(const char *p, const struct stat *s, int t) { return add(p, s, t, 0, 0); }
static int two(const char *p, const struct stat *s, int t, struct FTW *f) { if (stop == 1 && access(p + f->base, F_OK) && t != FTW_SLN && t != FTW_NS && errno != ENOENT) puts("not there"); return add(p, s, t, f->base, f->level); }
static int cmp(const void *a, const void *b) { return strcmp(*(char **)a, *(char **)b); }
static void show(const char *t, int r) { printf("%s = %d, %d entries\n", t, r, n); qsort(seen, n, sizeof *seen, cmp); for (int i = 0; i < n; i++) { puts(seen[i]); free(seen[i]); } n = 0; }
int main(void) {
    char d[] = "/tmp/flint-walk-XXXXXX"; I(mkdtemp(d) != NULL); I(chdir(d)); mkdir("t", 0755); mkdir("t/a", 0755); mkdir("t/a/b", 0755); mkdir("t/shut", 0755); int f = open("t/one", O_CREAT | O_WRONLY, 0644); write(f, "123", 3); close(f); close(open("t/a/b/two", O_CREAT, 0644)); close(open("t/shut/x", O_CREAT, 0644)); symlink("one", "t/link"); symlink("nowhere", "t/lost"); symlink("../t", "t/loop"); symlink("a", "t/adir");
    show("ftw", ftw("t", one, 5)); show("nftw", nftw("t", two, 5, 0)); show("phys", nftw("t//", two, 5, FTW_PHYS)); show("depth", nftw("./t", two, 1, FTW_PHYS | FTW_DEPTH)); stop = 1; show("chdir", nftw("t", two, 5, FTW_PHYS | FTW_CHDIR)); stop = 0; show("mount", nftw("t", two, 5, FTW_PHYS | FTW_MOUNT)); show("file", nftw("t/one", two, 5, 0)); show("abs", nftw(d, two, 5, FTW_PHYS));
    errno = 0; int r = nftw("nope", two, 5, 0); printf("%d %d\n", r, errno); show("nope", 0); E(nftw("t", two, 5, 1 << 20)); E(ftw("", one, 5)); what = "/b"; how = FTW_SKIP_SUBTREE; show("skip", nftw("t", two, 5, FTW_PHYS | FTW_ACTIONRETVAL)); how = 77; I(nftw("t/a", two, 5, FTW_PHYS)); show("stopped", 0); what = NULL; static char b[5000], w[5000]; I(getcwd(b, 5000) != NULL); I(realpath(d, w) && !strcmp(b, w)); snprintf(b, 300, "rm -r %s", d); I(system(b));
}
