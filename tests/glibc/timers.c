#include "check.h"
#include <mqueue.h>
#include <pthread.h>
#include <semaphore.h>
#include <signal.h>
#include <sys/msg.h>
#include <time.h>
static sem_t sem; static volatile int hits; static pthread_t main_thread; static int other;
static void in_thread(union sigval v) { hits += v.sival_int; other = !pthread_equal(pthread_self(), main_thread); sem_post(&sem); }
static void handler(int s, siginfo_t *i, void *c) { (void)s; (void)c; hits += i->si_value.sival_int; }
int main(void) {
    main_thread = pthread_self(); sem_init(&sem, 0, 0);
    struct sigevent ev = {.sigev_notify = SIGEV_THREAD, .sigev_notify_function = in_thread, .sigev_value.sival_int = 5};
    struct itimerspec it = {.it_value.tv_nsec = 2000000, .it_interval.tv_nsec = 2000000}, left;
    timer_t a, b;
    I(timer_create(CLOCK_MONOTONIC, &ev, &a)); I(timer_settime(a, 0, &it, NULL));
    for (int i = 0; i < 3; i++) sem_wait(&sem);
    I(timer_gettime(a, &left)); I(left.it_interval.tv_nsec); I(timer_delete(a)); I(hits >= 15); I(other);
    struct sigaction sa = {.sa_sigaction = handler, .sa_flags = SA_SIGINFO}; sigaction(SIGUSR1, &sa, NULL); hits = 0;
    ev = (struct sigevent){.sigev_notify = SIGEV_SIGNAL, .sigev_signo = SIGUSR1, .sigev_value.sival_int = 7};
    it.it_interval.tv_nsec = 0; I(timer_create(CLOCK_REALTIME, &ev, &b)); I(timer_settime(b, 0, &it, NULL));
    while (!hits) usleep(1000);
    I(hits); I(timer_getoverrun(b)); I(timer_delete(b)); E(timer_delete(b)); E(timer_create(1234, &ev, &b));
    char name[64], buf[64]; unsigned prio; struct mq_attr at = {.mq_maxmsg = 4, .mq_msgsize = 32}, got;
    snprintf(name, sizeof name, "/flint-test-%d", getpid());
    mqd_t q = mq_open(name, O_CREAT | O_RDWR | O_EXCL | O_NONBLOCK, 0600, &at); I(q >= 0);
    I(mq_send(q, "low", 4, 1)); I(mq_send(q, "high", 5, 9)); I(mq_getattr(q, &got)); I(got.mq_curmsgs); I(got.mq_maxmsg);
    I(mq_receive(q, buf, sizeof buf, &prio)); S(buf); I(prio); I(mq_receive(q, buf, sizeof buf, &prio)); S(buf);
    E(mq_receive(q, buf, sizeof buf, &prio)); E(mq_receive(q, buf, 3, &prio)); at.mq_flags = 0; I(mq_setattr(q, &at, &got)); I(got.mq_flags == O_NONBLOCK);
    I(mq_close(q)); I(mq_unlink(name)); E(mq_unlink(name)); E(mq_open("noslash", O_RDWR)); E(mq_open("/flint-none", O_RDWR));
    struct { long t; char s[16]; } msg = {3, "hello"}; int id = msgget(IPC_PRIVATE, 0600 | IPC_CREAT); I(id >= 0);
    I(msgsnd(id, &msg, 6, 0)); memset(&msg, 0, sizeof msg); I(msgrcv(id, &msg, 16, 0, 0)); I(msg.t); S(msg.s); E(msgrcv(id, &msg, 16, 0, IPC_NOWAIT)); I(msgctl(id, IPC_RMID, NULL));
}
