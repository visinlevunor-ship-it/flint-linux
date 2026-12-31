#include "check.h"
#include <fcntl.h>
#include <poll.h>
#include <pthread.h>
#include <semaphore.h>
#include <signal.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <time.h>
static int p[2]; static pthread_mutex_t m = PTHREAD_MUTEX_INITIALIZER; static pthread_cond_t c = PTHREAD_COND_INITIALIZER; static sem_t s, ready; static pthread_key_t key; static volatile int stage; static char trail[200];
static void note(void *a) { strcat(trail, a); } static void gone(void *a) { strcat(trail, a); } static void unlock(void *a) { strcat(trail, pthread_mutex_unlock(a) ? "?" : "u"); }
static void *in_read(void *a) { char b; pthread_setspecific(key, "K"); pthread_cleanup_push(note, "1"); pthread_cleanup_push(note, "2"); sem_post(&ready); read(p[0], &b, 1); strcat(trail, "!"); pthread_cleanup_pop(0); pthread_cleanup_pop(1); return a; }
static void *in_cond(void *a) { pthread_mutex_lock(&m); pthread_cleanup_push(unlock, &m); sem_post(&ready); while (1) pthread_cond_wait(&c, &m); pthread_cleanup_pop(1); return a; }
static void *in_sem(void *a) { sem_post(&ready); sem_wait(&s); return a; } static void *in_nap(void *a) { struct timespec t = {100, 0}; sem_post(&ready); nanosleep(&t, NULL); return a; } static void *in_poll(void *a) { sem_post(&ready); poll(NULL, 0, -1); return a; } static void *in_pause(void *a) { sem_post(&ready); pause(); return a; }
static void *nap(void *a) { usleep(200000); return a; } static void *in_join(void *a) { sem_post(&ready); pthread_join(*(pthread_t *)a, NULL); return a; }
static void *off(void *a) { int o; pthread_setcancelstate(PTHREAD_CANCEL_DISABLE, &o); I(o); sem_post(&ready); while (!stage) usleep(1000); strcat(trail, "a"); pthread_testcancel(); strcat(trail, "b"); pthread_setcancelstate(PTHREAD_CANCEL_ENABLE, &o); I(o); strcat(trail, "c"); pthread_testcancel(); strcat(trail, "d"); return a; }
static void *spin(void *a) { int o; pthread_cleanup_push(note, "s"); pthread_setcanceltype(PTHREAD_CANCEL_ASYNCHRONOUS, &o); sem_post(&ready); for (volatile long i = 0;; i++); pthread_cleanup_pop(0); return a; }
static void deep(int n) { if (n) deep(n - 1); else pthread_exit("out"); } static void *leaves(void *a) { pthread_cleanup_push(note, "x"); pthread_cleanup_push(note, "y"); deep(5); pthread_cleanup_pop(0); pthread_cleanup_pop(0); return a; }
static void *self(void *a) { I(pthread_cancel(pthread_self())); strcat(trail, "still"); pthread_testcancel(); strcat(trail, "no"); return a; } static void again(void *a) { (void)a; pthread_cleanup_push(note, "in"); pthread_testcancel(); pthread_cleanup_pop(1); } static void *nested(void *a) { pthread_cleanup_push(again, NULL); sem_post(&ready); pause(); pthread_cleanup_pop(0); return a; }
static void *normal(void *a) { pthread_cleanup_push(note, "n1"); pthread_cleanup_pop(1); pthread_cleanup_push(note, "n2"); pthread_cleanup_pop(0); return a; } static void *late(void *a) { usleep(50000); fflush(stdout); puts("the other thread goes on"); return a; }
static void run(const char *n, void *(*f)(void *), void *arg, int cancel) { pthread_t t; void *r; *trail = 0; pthread_create(&t, NULL, f, arg); if (cancel) { sem_wait(&ready); usleep(20000); if (cancel > 1) { pthread_cancel(t); usleep(10000); stage = 1; } else printf("cancel %d ", pthread_cancel(t)); } int e = pthread_join(t, &r); printf("%s: %d %s trail %s\n", n, e, r == PTHREAD_CANCELED ? "cancelled" : r == NULL ? "null" : r == arg ? "returned" : (char *)r, trail); }
int main(void) {
    pipe(p); sem_init(&s, 0, 0); sem_init(&ready, 0, 0); pthread_key_create(&key, gone); pthread_t other;
    run("read", in_read, &m, 1); run("cond", in_cond, &m, 1); I(pthread_mutex_trylock(&m)); pthread_mutex_unlock(&m); run("sem", in_sem, &m, 1); I(sem_trywait(&s)); run("nanosleep", in_nap, &m, 1); run("poll", in_poll, &m, 1); run("pause", in_pause, &m, 1); pthread_create(&other, NULL, nap, &m); run("join", in_join, &other, 1); I(pthread_join(other, NULL));
    run("disabled", off, &m, 2); run("async", spin, &m, 1); run("exit", leaves, &m, 0); run("self", self, &m, 0); run("nested", nested, &m, 1); run("normal", normal, &m, 0); write(p[1], "z", 1); run("ready", in_read, &m, 0); sem_wait(&ready); I(pthread_setcancelstate(7, NULL)); I(pthread_setcanceltype(7, NULL)); E(sigaction(32, NULL, NULL)); sigset_t all; sigfillset(&all); I(sigismember(&all, 32)); I(sigismember(&all, 34));
    fflush(stdout); int st; if (!fork()) { pthread_create(&other, NULL, late, NULL); pthread_exit(NULL); } wait(&st); I(st); if (!fork()) { atexit(({ void bye(void) { puts("atexit ran"); } bye; })); pthread_exit(NULL); } wait(&st); I(st);
}
