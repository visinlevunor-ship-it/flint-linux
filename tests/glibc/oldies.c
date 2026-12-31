#include "check.h"
#include <arpa/inet.h>
#include <fcntl.h>
#include <grp.h>
#include <signal.h>
#include <sys/resource.h>
#include <sys/stat.h>
#include <sys/uio.h>
#include <ulimit.h>
static volatile int got;
static void h(int s) { got = s; }
int main(void) {
    const char *words[] = {"", "/", "a", "zzzzzz", "ab.c", "zzzzzzz", "a!b"};
    for (int i = 0; i < 7; i++) I(a64l(words[i]));
    long nums[] = {0, 1, 63, 64, 12345678, -1, 2147483647}; for (int i = 0; i < 7; i++) S(l64a(nums[i]));
    char f[] = "frob"; memfrob(f, 4); for (int i = 0; i < 4; i++) I(f[i]); char mix[] = "abcdef"; strfry(mix); int sum = 0; for (int i = 0; i < 6; i++) sum += mix[i]; I(sum);
    char o[] = "ro,size=10,,bad=1,rw"; char *p = o, *v; char *const tok[] = {"ro", "rw", "size", NULL}; while (*p) { v = NULL; I(getsubopt(&p, tok, &v)); S(v); }
    I(rpmatch("yes")); I(rpmatch("No")); I(rpmatch("what"));
    I(htonl(0x12345678)); I(htons(0x1234)); I(ntohl(0x12345678)); I(ntohs(0x1234)); struct in_addr a = {htonl(0xc0a80105)}; I(inet_lnaof(a)); I(inet_netof(a)); a.s_addr = htonl(0x0a010203); I(inet_lnaof(a)); I(inet_netof(a)); a.s_addr = htonl(0x8c010203); I(inet_lnaof(a)); I(inet_netof(a));
    I(inet_makeaddr(10, 5).s_addr); I(inet_makeaddr(0xc0a801, 7).s_addr); I(inet_makeaddr(0x8c01, 7).s_addr);
    I(bsd_signal(SIGUSR1, h) == SIG_DFL); raise(SIGUSR1); I(got); I(sigset(SIGUSR2, h) == SIG_DFL); I(sighold(SIGUSR2)); got = 0; raise(SIGUSR2); I(got); I(sigset(SIGUSR2, SIG_HOLD) == SIG_HOLD); I(sigrelse(SIGUSR2)); I(got == SIGUSR2);
    I(sigignore(SIGUSR2)); got = 0; raise(SIGUSR2); I(got); E(sighold(99)); E((long)sigset(99, h)); E((long)bsd_signal(0, h)); I(sysv_signal(SIGUSR1, h) == h); raise(SIGUSR1); struct sigaction sa; sigaction(SIGUSR1, NULL, &sa); I(sa.sa_handler == SIG_DFL);
    I(sigblock(sigmask(SIGUSR1)) == 0); I(siggetmask() == sigmask(SIGUSR1)); I(sigsetmask(0) == sigmask(SIGUSR1)); alarm(0);
    struct rlimit r; getrlimit(RLIMIT_NOFILE, &r); I(getdtablesize() == (int)r.rlim_cur); I(ulimit(UL_GETFSIZE)); E(ulimit(99)); I(ulimit(UL_SETFSIZE, 1000L)); I(ulimit(UL_GETFSIZE)); getrlimit(RLIMIT_FSIZE, &r); I(r.rlim_cur);
    E(seteuid(-1)); E(setegid(-1)); I(seteuid(geteuid())); char b[64]; I(getdomainname(b, 64)); S(b); void *brk0 = sbrk(0); I(sbrk(4096) == brk0); I((char *)sbrk(0) - (char *)brk0); I(brk(brk0)); I(group_member(getgid()));
    I(ualarm(500000, 0)); I(ualarm(0, 0) > 100000);
    char dir[] = "/tmp/flint-old-XXXXXX"; mkdtemp(dir); int d = open(dir, O_RDONLY | O_DIRECTORY); I(mkfifoat(d, "pipe", 0600)); struct stat st; fstatat(d, "pipe", &st, 0); I(S_ISFIFO(st.st_mode)); E(mkfifoat(d, "pipe", 0600)); unlinkat(d, "pipe", 0);
    snprintf(b, 64, "%s/../%s/.", dir, dir + 5); char *c = canonicalize_file_name(b); I(strcmp(c, dir)); free(c); S(canonicalize_file_name("/nope/x")); rmdir(dir);
    setenv("TMPDIR", "/", 1); char *t = tempnam(NULL, "abcdefgh"); I(!strncmp(t, "//abcde", 7) || !strncmp(t, "/abcde", 6)); I(access(t, F_OK)); free(t); I(!strncmp(tmpnam(b), "/tmp/file", 9)); I(strlen(b));
    int fd = open("/tmp", O_TMPFILE | O_RDWR, 0600); struct iovec io[2] = {{"ab", 2}, {"cde", 3}}; I(pwritev2(fd, io, 2, 0, 0)); char x[6] = ""; struct iovec in = {x, 5}; I(preadv2(fd, &in, 1, 0, 0)); S(x); I(isfdtype(fd, S_IFREG)); I(isfdtype(fd, S_IFSOCK)); E(isfdtype(-1, S_IFREG));
    closefrom(3); E(fcntl(fd, F_GETFD)); E(tgkill(getpid(), 0, 0)); fflush(stdout);
}
