#include "check.h"
#include <aio.h>
#include <errno.h>
#include <fcntl.h>
#include <netdb.h>
#include <pthread.h>
#include <signal.h>
#include <time.h>
static volatile int got, value; static pthread_mutex_t m = PTHREAD_MUTEX_INITIALIZER; static pthread_cond_t c = PTHREAD_COND_INITIALIZER; static int called;
static void handler(int s, siginfo_t *i, void *u) { (void)u; got = s; value = i->si_value.sival_int; if (i->si_code != SI_ASYNCIO) got = -1; }
static void thread(union sigval v) { pthread_mutex_lock(&m); called += v.sival_int; pthread_cond_signal(&c); pthread_mutex_unlock(&m); }
static int done(struct aiocb *a) { const struct aiocb *l[1] = {a}; while (aio_error(a) == EINPROGRESS) aio_suspend(l, 1, NULL); return aio_error(a); }
int main(void) {
    char name[] = "/tmp/flint-aio-XXXXXX", b[64] = "", b2[64] = ""; int fd = mkstemp(name), p[2]; unlink(name);
    struct aiocb a = {.aio_fildes = fd, .aio_buf = "hello world", .aio_nbytes = 11, .aio_offset = 3}, r = {.aio_fildes = fd, .aio_buf = b, .aio_nbytes = 60, .aio_offset = 3};
    a.aio_sigevent.sigev_notify = r.aio_sigevent.sigev_notify = SIGEV_NONE; I(aio_write(&a)); I(done(&a)); I(aio_return(&a)); I(aio_read(&r)); I(done(&r)); I(aio_return(&r)); S(b); I(aio_fsync(O_SYNC, &a)); I(done(&a)); I(aio_fsync(O_DSYNC, &a)); I(done(&a)); E(aio_fsync(99, &a));
    struct sigaction sa = {.sa_sigaction = handler, .sa_flags = SA_SIGINFO | SA_RESTART}; sigaction(SIGUSR1, &sa, NULL); a.aio_sigevent.sigev_notify = SIGEV_SIGNAL; a.aio_sigevent.sigev_signo = SIGUSR1; a.aio_sigevent.sigev_value.sival_int = 42; I(aio_write(&a)); while (!got) usleep(1000); I(got == SIGUSR1); I(value); I(aio_error(&a));
    a.aio_sigevent.sigev_notify = SIGEV_THREAD; a.aio_sigevent.sigev_notify_function = thread; a.aio_sigevent.sigev_value.sival_int = 5; I(aio_write(&a)); pthread_mutex_lock(&m); while (!called) pthread_cond_wait(&c, &m); pthread_mutex_unlock(&m); I(called);
    struct aiocb w[4], *l[5]; memset(w, 0, sizeof w); for (int i = 0; i < 4; i++) { w[i].aio_fildes = fd; w[i].aio_lio_opcode = i == 3 ? LIO_NOP : LIO_WRITE; w[i].aio_buf = "0123456789" + i; w[i].aio_nbytes = 2; w[i].aio_offset = 2 * i; w[i].aio_sigevent.sigev_notify = SIGEV_NONE; l[i] = &w[i]; } l[4] = NULL; I(lio_listio(LIO_WAIT, l, 5, NULL)); for (int i = 0; i < 3; i++) { I(aio_error(&w[i])); I(aio_return(&w[i])); } I(pread(fd, b2, 6, 0)); S(b2); w[1].aio_fildes = -1; E(lio_listio(LIO_WAIT, l, 5, NULL)); I(aio_error(&w[1])); I(aio_error(&w[2])); E(lio_listio(7, l, 1, NULL));
    w[1].aio_fildes = fd; got = 0; struct sigevent ev = {.sigev_notify = SIGEV_SIGNAL, .sigev_signo = SIGUSR1, .sigev_value.sival_int = 7}; I(lio_listio(LIO_NOWAIT, l, 5, &ev)); while (!got) usleep(1000); I(value);
    I(pipe(p)); memset(b, 0, 64); struct aiocb q = {.aio_fildes = p[0], .aio_buf = b, .aio_nbytes = 10}, q2 = q; q.aio_sigevent.sigev_notify = q2.aio_sigevent.sigev_notify = SIGEV_NONE; q2.aio_buf = b2; I(aio_read(&q)); I(aio_read(&q2)); usleep(100000); struct timespec t = {0, 20000000}; const struct aiocb *ql[2] = {&q, NULL}; E(aio_suspend(ql, 2, &t)); I(aio_cancel(p[0], &q2)); I(aio_error(&q2)); I(aio_return(&q2)); I(aio_cancel(p[0], &q)); I(aio_error(&q) == EINPROGRESS); I(write(p[1], "abc", 3)); I(done(&q)); I(aio_return(&q)); S(b); I(aio_cancel(p[0], NULL)); E(aio_cancel(-1, NULL)); r.aio_reqprio = 99; E(aio_read(&r)); r.aio_reqprio = 0; r.aio_fildes = -1; aio_read(&r); I(done(&r)); I(aio_return(&r));
    struct addrinfo h = {.ai_family = AF_INET, .ai_socktype = SOCK_STREAM, .ai_flags = AI_NUMERICHOST}; struct gaicb g = {.ar_name = "127.0.0.1", .ar_request = &h}, g2 = {.ar_name = "bad host", .ar_request = &h}, *gl[] = {&g, NULL, &g2}; I(getaddrinfo_a(GAI_WAIT, gl, 3, NULL)); I(gai_error(&g)); I(gai_error(&g2)); I(g.ar_result != NULL); I(gai_cancel(&g)); I(gai_suspend((const struct gaicb **)gl, 3, NULL));
}
