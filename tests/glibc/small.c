#include "check.h"
#include <arpa/inet.h>
#include <dirent.h>
#include <math.h>
#include <netinet/in.h>
#include <pthread.h>
#include <sched.h>
#include <signal.h>
#include <spawn.h>
#include <sys/resource.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <time.h>
static void hex(const void *p, int n) { const unsigned char *b = p; while (n--) printf("%02x", *b++); puts(""); }
static char stack[1 << 17] __attribute__((aligned(64)));
static void *look(void *a) { sigset_t s; cpu_set_t c; int p; struct sched_param q; pthread_sigmask(0, NULL, &s); sched_getaffinity(0, sizeof c, &c); pthread_getschedparam(pthread_self(), &p, &q); printf("mask %d cpus %d policy %d priority %d own stack %d\n", sigismember(&s, SIGUSR2), a ? CPU_COUNT(&c) : -1, p, q.sched_priority, (char *)&s >= stack && (char *)&s < stack + sizeof stack); return a; }
static void *nap(void *a) { usleep(300000); return a; }
static volatile int got; static void on(int s, siginfo_t *i, void *c) { got = i->si_value.sival_int; (void)s; (void)c; }
int main(void) {
    pthread_attr_t a; pthread_t t; int i, st; void *r; sigset_t m, m2; cpu_set_t c, c2; struct sched_param p = {0};
    pthread_attr_init(&a); I(pthread_attr_getinheritsched(&a, &i)); I(i); I(pthread_attr_getschedpolicy(&a, &i)); I(i); I(pthread_attr_setschedpolicy(&a, 9)); I(pthread_attr_setinheritsched(&a, 5)); p.sched_priority = 3; I(pthread_attr_setschedparam(&a, &p)); p.sched_priority = 0; I(pthread_attr_setschedparam(&a, &p));
    I(pthread_attr_getsigmask_np(&a, &m)); sigemptyset(&m); sigaddset(&m, SIGUSR2); I(pthread_attr_setsigmask_np(&a, &m)); I(pthread_attr_getsigmask_np(&a, &m2)); I(sigismember(&m2, SIGUSR2)); CPU_ZERO(&c); CPU_SET(0, &c); I(pthread_attr_setaffinity_np(&a, sizeof c, &c)); I(pthread_attr_getaffinity_np(&a, sizeof c2, &c2)); I(CPU_COUNT(&c2)); i = pthread_create(&t, &a, look, &t); st = pthread_join(t, &r); I(i); I(st); I(r == &t);
    I(pthread_attr_setschedpolicy(&a, SCHED_FIFO)); p.sched_priority = 5; I(pthread_attr_setschedparam(&a, &p)); I(pthread_attr_setinheritsched(&a, PTHREAD_EXPLICIT_SCHED)); i = pthread_create(&t, &a, look, &t); if (!i) pthread_join(t, NULL); I(i); pthread_attr_destroy(&a);
    pthread_attr_init(&a); I(pthread_attr_setstack(&a, stack, 100)); I(pthread_attr_setstack(&a, stack, sizeof stack)); i = pthread_create(&t, &a, look, NULL); st = pthread_join(t, NULL); I(i); I(st); I(pthread_attr_getstackaddr(&a, &r)); I(r == stack + sizeof stack); pthread_attr_destroy(&a);
    struct timespec ts; pthread_create(&t, NULL, nap, &t); clock_gettime(CLOCK_REALTIME, &ts); ts.tv_nsec += 20000000; if (ts.tv_nsec > 999999999) { ts.tv_sec++; ts.tv_nsec -= 1000000000; } I(pthread_tryjoin_np(t, &r)); I(pthread_timedjoin_np(t, &r, &ts)); clock_gettime(CLOCK_MONOTONIC, &ts); ts.tv_sec += 5; I(pthread_clockjoin_np(t, &r, CLOCK_MONOTONIC, &ts)); I(r == &t);
    struct sigaction sa = {.sa_sigaction = on, .sa_flags = SA_SIGINFO}; sigaction(SIGUSR1, &sa, NULL); I(pthread_sigqueue(pthread_self(), SIGUSR1, (union sigval){.sival_int = 77})); I(got); clockid_t ck; I(clock_getcpuclockid(0, &ck)); I(clock_gettime(ck, &ts)); I(clock_getcpuclockid(999999999, &ck)); pthread_barrierattr_t ba; pthread_barrierattr_init(&ba); I(pthread_barrierattr_setpshared(&ba, 1)); I(pthread_barrierattr_getpshared(&ba, &i)); I(i); I(pthread_barrierattr_setpshared(&ba, 7)); pthread_mutexattr_t ma; pthread_mutexattr_init(&ma); pthread_mutexattr_setrobust(&ma, 1); I(pthread_mutexattr_getrobust(&ma, &i)); I(i);
    posix_spawnattr_t sp; short fl; posix_spawnattr_init(&sp); posix_spawnattr_setflags(&sp, 12); posix_spawnattr_getflags(&sp, &fl); I(fl); posix_spawnattr_setpgroup(&sp, 5); posix_spawnattr_getpgroup(&sp, &i); I(i); I(posix_spawnattr_setschedpolicy(&sp, 1)); posix_spawnattr_getschedpolicy(&sp, &i); I(i); I(posix_spawnattr_setschedpolicy(&sp, 44));
    double v[] = {0, 1, -1.5, 123.456, 0.000123456, 99.9996, 1e22, 1e-10, INFINITY, -INFINITY, NAN, 5, 0.5}; for (int k = 0; k < 13; k++) for (int n = -3; n < 20; n += 3) { int d = 9, s = 9; char b[400], *q; q = ecvt(v[k], n, &d, &s); printf("e %g %d %s %d %d\n", v[k], n, q, d, s); q = fcvt(v[k], n, &d, &s); printf("f %g %d %s %d %d\n", v[k], n, q, d, s); if (n >= 0) { S(gcvt(v[k], n, b)); S(qgcvt(v[k], n, b)); q = qecvt(v[k], n, &d, &s); printf("qe %s %d %d\n", q, d, s); q = qfcvt(v[k], n, &d, &s); printf("qf %s %d %d\n", q, d, s); } }
    char b[8]; int d, s; I(ecvt_r(1.5, 5, &d, &s, b, 3)); I(fcvt_r(1.5, 5, &d, &s, b, 8)); S(b);
    unsigned char o[64]; void *data; socklen_t len; unsigned char kind; memset(o, 0xee, 64); int cur = inet6_opt_init(o, 24); I(cur); cur = inet6_opt_append(o, 24, cur, 0x1e, 4, 4, &data); I(cur); unsigned val = 0x11223344; I(inet6_opt_set_val(data, 0, &val, 4)); cur = inet6_opt_append(o, 24, cur, 0x1f, 8, 8, &data); I(cur); memset(data, 7, 8); I(inet6_opt_finish(o, 24, cur)); hex(o, 24); I(inet6_opt_append(o, 24, 20, 0x1f, 9, 8, &data)); I(inet6_opt_init(o, 7)); cur = 0; while ((cur = inet6_opt_next(o, 24, cur, &kind, &len, &data)) > 0) printf("%d %x %d %td\n", cur, kind, len, (unsigned char *)data - o); I(inet6_opt_find(o, 24, 0, 0x1f, &len, &data)); I(len); I(inet6_opt_find(o, 24, 0, 0x33, &len, &data)); I(inet6_opt_append(NULL, 0, 2, 5, 4, 4, NULL));
    unsigned char rh[100], rv[100]; struct in6_addr x; I(inet6_rth_space(0, 3)); I(inet6_rth_space(5, 1)); I(inet6_rth_init(rh, 100, 0, 2) != NULL); inet_pton(AF_INET6, "fe80::1", &x); I(inet6_rth_add(rh, &x)); inet_pton(AF_INET6, "fe80::2", &x); I(inet6_rth_add(rh, &x)); I(inet6_rth_add(rh, &x)); I(inet6_rth_segments(rh)); I(inet6_rth_reverse(rh, rv)); hex(rh, 40); hex(rv, 40); I(inet6_rth_getaddr(rh, 2) == NULL);
    for (int e = -1; e < 136; e++) S(strerrorname_np(e)); I(__libc_allocate_rtsig(1)); I(__libc_allocate_rtsig(0)); int fd = socket(AF_INET, SOCK_DGRAM, 0); struct in_addr g = {inet_addr("224.0.0.77")}, lo = {htonl(INADDR_LOOPBACK)}, list[4] = {{htonl(0x7f000005)}}; unsigned mode, n = 4; struct ip_mreq mr = {g, lo}; I(setsockopt(fd, IPPROTO_IP, IP_ADD_MEMBERSHIP, &mr, sizeof mr)); I(setipv4sourcefilter(fd, lo, g, MCAST_EXCLUDE, 1, list)); memset(list, 0, 16); I(getipv4sourcefilter(fd, lo, g, &mode, &n, list)); I(mode); I(n); I(ntohl(list[0].s_addr)); E(chflags("/", 0)); E(setlogin("x")); E(revoke("/x"));
    DIR *dir = opendir("/proc/self/task"); struct dirent de, *dp; n = 0; while (!readdir_r(dir, &de, &dp) && dp) n++; I(n); closedir(dir); FILE *f = tmpfile(); I(putw(0x1234567, f)); rewind(f); I(getw(f)); I(getw(f)); if (!fork()) _exit(9); I(wait3(&st, 0, NULL) > 0); I(WEXITSTATUS(st)); char w[4096], w2[4096]; I(getwd(w) && getcwd(w2, 4096) && !strcmp(w, w2)); I(gethostid() == gethostid()); E(mknod("/tmp/no/such", S_IFREG | 0600, 0));
}
