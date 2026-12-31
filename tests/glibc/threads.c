#include "check.h"
#include <threads.h>
#include <time.h>
static mtx_t m; static cnd_t c; static int n, ready; static once_flag once = ONCE_FLAG_INIT; static tss_t key;
static int inits;
static void init(void) { inits++; }
static void gone(void *p) { mtx_lock(&m); n += *(int *)p; mtx_unlock(&m); }
static int work(void *a) {
    static int hundred = 100;
    call_once(&once, init); tss_set(key, &hundred);
    for (int i = 0; i < 1000; i++) { mtx_lock(&m); n++; mtx_unlock(&m); }
    return *(int *)a;
}
static int waiter(void *a) { (void)a; mtx_lock(&m); while (!ready) cnd_wait(&c, &m); mtx_unlock(&m); thrd_exit(42); }
int main(void) {
    thrd_t t[4]; int arg[4], r;
    I(mtx_init(&m, mtx_plain)); I(cnd_init(&c)); I(tss_create(&key, gone));
    for (int i = 0; i < 4; i++) { arg[i] = i - 2; I(thrd_create(&t[i], work, &arg[i])); }
    for (int i = 0; i < 4; i++) { I(thrd_join(t[i], &r)); I(r); }
    I(inits); I(n); I(tss_get(key) == NULL);
    thrd_create(&t[0], waiter, NULL); mtx_lock(&m); ready = 1; mtx_unlock(&m); I(cnd_broadcast(&c)); thrd_join(t[0], &r); I(r);
    mtx_lock(&m); I(mtx_trylock(&m)); struct timespec ts;
    I(timespec_get(&ts, TIME_UTC)); I(ts.tv_sec > 1700000000); I(timespec_get(&ts, 99));
    I(cnd_timedwait(&c, &m, &ts)); mtx_unlock(&m);
    mtx_t rec, timed; I(mtx_init(&rec, mtx_recursive)); I(mtx_lock(&rec)); I(mtx_lock(&rec)); I(mtx_trylock(&rec));
    I(mtx_init(&timed, mtx_timed)); mtx_lock(&timed); I(mtx_timedlock(&timed, &ts)); I(mtx_unlock(&timed));
    ts.tv_sec = 0; ts.tv_nsec = 1000000; I(thrd_sleep(&ts, NULL)); ts.tv_nsec = -1; I(thrd_sleep(&ts, NULL));
    I(thrd_equal(thrd_current(), thrd_current())); thrd_yield();
    tss_delete(key); cnd_destroy(&c); mtx_destroy(&m);
}
