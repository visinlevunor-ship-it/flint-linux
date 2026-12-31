#include "check.h"
#include <search.h>
static int cmp(const void *a, const void *b) { return *(const int *)a - *(const int *)b; }
static int seen, last, depth_ok = 1;
static void visit(const void *n, VISIT v, int depth) {
    if (v == postorder || v == leaf) { int k = **(int *const *)n; if (k < last) puts("out of order"); last = k; seen++; }
    if (depth > 20) depth_ok = 0;
}
static void visit_r(const void *n, VISIT v, void *arg) { if (v == postorder || v == leaf) *(long *)arg += **(int *const *)n; }
static int freed;
static void drop(void *p) { (void)p; freed++; }
struct q { struct q *next, *prev; int v; };
int main(void) {
    static int keys[2000]; void *root = NULL; int none = 5000;
    for (int i = 0; i < 2000; i++) { keys[i] = i * 7919 % 2000; int **n = tsearch(&keys[i], &root, cmp); if (**n != keys[i]) puts("bad node"); }
    I(tsearch(&keys[5], &root, cmp) == tfind(&keys[5], &root, cmp));
    I(tfind(&none, &root, cmp) == NULL);
    last = -1; twalk(root, visit); I(seen); I(depth_ok);
    I(tdelete(&none, &root, cmp) == NULL);
    for (int i = 0; i < 2000; i += 3) if (!tdelete(&keys[i], &root, cmp)) puts("not deleted");
    last = -1; seen = 0; twalk(root, visit); I(seen);
    for (int i = 0; i < 2000; i++) if (!!tfind(&keys[i], &root, cmp) == (i % 3 == 0)) puts("wrong membership");
    long sum = 0; twalk_r(root, visit_r, &sum); I(sum);
    tdestroy(root, drop); I(freed);
    int a[10] = {5, 3, 9}; size_t n = 3; int k = 9, m = 4;
    I((int *)lfind(&k, a, &n, sizeof *a, cmp) - a); I(lfind(&m, a, &n, sizeof *a, cmp) == NULL);
    I((int *)lsearch(&m, a, &n, sizeof *a, cmp) - a); I(n); I(a[3]);
    struct q x = {.v = 1}, y = {.v = 2}, z = {.v = 3};
    insque(&x, NULL); insque(&z, &x); insque(&y, &x);
    for (struct q *p = &x; p; p = p->next) I(p->v);
    remque(&y); I(x.next->v); I(z.prev->v);
}
