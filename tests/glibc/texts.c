#include "check.h"
#include <netdb.h>
#include <pthread.h>
#include <signal.h>
#include <spawn.h>
static void *other(void *p) { return strerror(1234); }
int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    for (int i = -1; i < 140; i++) { S(strerror(i)); S(strerrordesc_np(i)); S(strerrorname_np(i)); char b[12] = "xxxx"; char *r = strerror_r(i, b, 12); printf("%s %s %d\n", r, b, r == b); extern int __xpg_strerror_r(int, char *, size_t); char c[20] = ""; I(__xpg_strerror_r(i, c, 20)); S(c); }
    for (int i = -1; i < 67; i++) { S(strsignal(i)); S(sigdescr_np(i)); S(sigabbrev_np(i)); } for (int i = -13; i < 2; i++) S(gai_strerror(i)); for (int i = -106; i < -99; i++) S(gai_strerror(i)); for (int i = -2; i < 6; i++) S(hstrerror(i)); S(strerror(999999)); S(strerror(-2147483647 - 1));
    dup2(1, 2); errno = 5; perror("x"); errno = 12; perror(NULL); errno = 1000; perror(""); errno = 16; printf("%m %5.3m|%-40m|\n"); psignal(11, "p"); psignal(99, NULL); siginfo_t si = {0}; si.si_signo = SIGSEGV; si.si_code = SEGV_MAPERR; si.si_addr = (void *)0x10; psiginfo(&si, "q"); for (int s = 0; s < 67; s++) for (int c = -7; c < 10; c++) { si.si_signo = s; si.si_code = c; psiginfo(&si, NULL); } pthread_t t; void *r; char *a = strerror(4321); pthread_create(&t, NULL, other, NULL); pthread_join(t, &r); S(a);
}
