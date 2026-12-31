#include "check.h"
#include <arpa/inet.h>
#include <cpuid.h>
#include <fcntl.h>
#include <fpu_control.h>
#include <malloc.h>
#include <mcheck.h>
#include <netdb.h>
#include <netinet/in.h>
#include <printf.h>
#include <pthread.h>
#include <signal.h>
#include <sys/gmon.h>
#include <sys/platform/x86.h>
#include <sys/profil.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/time.h>
#include <sys/wait.h>
extern int bindresvport(int, struct sockaddr_in *), ruserpass(const char *, const char **, const char **), __nss_configure_lookup(const char *, const char *), __libc_sa_len(sa_family_t), h_nerr, __cxa_at_quick_exit(void (*)(void *), void *), __check_rhosts_file, iruserok(uint32_t, int, const char *, const char *); extern unsigned __res_randomid(void); extern const char *const h_errlist[]; extern void *__curbrk; extern int __profile_frequency(void); extern int __printf_fp(FILE *, const struct printf_info *, const void *const *);
static void put(const char *p, const char *t, int mode) { int f = open(p, O_CREAT | O_TRUNC | O_WRONLY, 0600); write(f, t, strlen(t)); close(f); chmod(p, mode); }
static int port; static void *serve(void *l) { for (int i = 0; i < 3; i++) { int s = accept(*(int *)l, NULL, NULL); char b[200]; int n = 0; while (n < 199 && read(s, b + n, 1) == 1) { n++; int z = 0; for (int j = 0; j < n; j++) z += !b[j]; if (z == 4) break; } printf("got"); for (int j = 0; j < n; j++) putchar(b[j] ? b[j] : '|'); puts(""); fflush(stdout); if (i == 1) write(s, "\1no way\n", 8); else write(s, "\0data", 5); close(s); } return NULL; }
static int fp(FILE *f, const struct printf_info *i, const void *const *a) { return __printf_fp(f, i, a); } static int fpa(const struct printf_info *i, size_t n, int *t, int *s) { if (n) { t[0] = PA_DOUBLE | (i->is_long_double ? PA_FLAG_LONG_DOUBLE : 0); s[0] = 16; } return 1; }
static void q1(void) { puts("quick 1"); fflush(stdout); } static void q2(void *p) { printf("quick 2 %d\n", p == NULL); fflush(stdout); at_quick_exit(q1); }
int main(void) {
    char d[] = "/tmp/flint-olden-XXXXXX", t[400]; mkdtemp(d); chdir(d); setenv("HOME", d, 1); dup2(1, 2); setvbuf(stdout, NULL, _IOLBF, 0);
    for (int i = 0; i < 45; i++) printf("%d ", __libc_sa_len(i)); puts(""); I(h_nerr); for (int i = 0; i < h_nerr; i++) S(h_errlist[i]); I(__res_randomid() < 65536); I(__profile_frequency());
    if (geteuid()) { int p = 700; E(rresvport(&p)); I(p); p = 9; E(rresvport(&p)); I(p); E(rresvport_af(&p, 99)); int s = socket(AF_INET, SOCK_STREAM, 0); E(bindresvport(s, NULL)); struct sockaddr_in a = {.sin_family = AF_INET6}; E(bindresvport(s, &a)); char *h = "127.0.0.1"; E(rcmd(&h, htons(1), "me", "you", "ls", NULL)); } char *h = "no.such.host.invalid"; int fd2; E(rcmd_af(&h, htons(1), "me", "you", "ls", &fd2, 99)); I(rcmd(&h, htons(1), "me", "you", "ls", NULL));
    int l = socket(AF_INET, SOCK_STREAM, 0); struct sockaddr_in a = {.sin_family = AF_INET, .sin_addr.s_addr = htonl(INADDR_LOOPBACK)}; socklen_t n = sizeof a; bind(l, (void *)&a, n); listen(l, 5); getsockname(l, (void *)&a, &n); pthread_t th; pthread_create(&th, NULL, serve, &l); h = "127.0.0.1"; int s = rexec(&h, a.sin_port, "ann", "pw", "date", NULL); I(s >= 0); memset(t, 0, 9); I(read(s, t, 8)); S(t); close(s); S(h); I(rexec(&h, a.sin_port, "ann", "pw", "date", NULL)); s = rexec(&h, a.sin_port, "bob", "x", "", NULL); I(s >= 0); close(s); pthread_join(th, NULL); close(l); I(rexec(&h, 0, "a", "b", "c", NULL));
    /* .netrc */
    static const char *rc[] = {"machine a login ann password pw\nmachine b login bob password \"two words\"\ndefault login anyone password some\\ thing", "machine b\nlogin bob\nmacdef init\nls\n\nmachine c login cc password ccp account acc", "nonsense machine a login x password y wrong z"}; for (int i = 0; i < 3; i++) { put(".netrc", rc[i], 0600); static const char *hs[] = {"a", "b", "c", "A"}; for (int j = 0; j < 4; j++) { if (i == 1 && j != 2 || i == 2 && j != 0) continue; const char *u = NULL, *p = NULL; printf("%d %s: %d", i, hs[j], ruserpass(hs[j], &u, &p)); printf(" %s %s\n", u, p); u = "bob", p = NULL; if (i == 0 && j == 1) { printf("%d", ruserpass(hs[j], &u, &p)); printf(" %s\n", p); } } } put(".netrc", rc[0], 0644); const char *u = NULL, *p = NULL; I(ruserpass("a", &u, &p)); 
    /* .rhosts */
    if (geteuid() == 0) { static const char *rh[] = {"127.0.0.1 ann\n", "127.0.0.1 -ann\n+ +\n", "+ bob\n", "-127.0.0.1\n+ +", "# x\n\n+ +ann", "127.0.0.1", "10.0.0.1 ann", "+"}; char home[200]; snprintf(home, 200, "/root/.rhosts"); if (access(home, F_OK)) { for (int i = 0; i < 8; i++) { put(home, rh[i], 0600); printf("%s: %d %d\n", rh[i], iruserok(htonl(INADDR_LOOPBACK), 1, "ann", "root"), iruserok(htonl(INADDR_LOOPBACK), 1, "root", "root")); } chmod(home, 0666); I(iruserok(htonl(INADDR_LOOPBACK), 1, "root", "root")); unlink(home); } } I(iruserok(htonl(INADDR_LOOPBACK), 1, "ann", "nosuchuser")); I(ruserok("127.0.0.1", 1, "ann", "nosuchuser")); I(iruserok_af(&in6addr_any, 1, "a", "nosuchuser", AF_INET6)); I(iruserok_af(&in6addr_any, 1, "a", "nosuchuser", 77)); I(ruserok("no.such.host.invalid", 1, "a", "b"));
    static const char *nl[] = {"files", "files dns", "files [NOTFOUND=return] dns", "[NOTFOUND=return]", "files [WHAT=return]", "files [NOTFOUND=what]", "", "files [!SUCCESS=continue]"}; for (int i = 0; i < 8; i++) { printf("%s ", nl[i]); E(__nss_configure_lookup("group", nl[i])); } E(__nss_configure_lookup("nothing", "files"));
    /* Checks and counts of the heap */
    I(mcheck(NULL)); I(mcheck_pedantic(NULL)); mcheck_check_all(); I(mprobe(malloc(1))); mtrace(); muntrace(); I(mallopt(M_PERTURB, 0x55)); unsigned char *b = malloc(20); I(b[0]); I(b[19]); free(b); b = calloc(1, 20); I(b[7]); mallopt(M_PERTURB, 0); I(mallopt(M_MXFAST, 1000)); I(mallopt(M_TOP_PAD, 5)); struct mallinfo2 m1 = mallinfo2(); void *big = malloc(3000000); struct mallinfo2 m2 = mallinfo2(); I(m2.hblks - m1.hblks); I(m2.hblkhd - m1.hblkhd >= 3000000); I(m2.uordblks > 0); I(m2.arena == m2.uordblks + m2.fordblks); free(big); char *mt; size_t ml; FILE *f = open_memstream(&mt, &ml); I(malloc_info(1, f)); I(malloc_info(0, f)); fclose(f); I(!strncmp(mt, "<malloc version=\"1\">\n<heap nr=\"0\">\n<sizes>\n", 43)); I(!!strstr(mt, "</malloc>\n")); I(!!strstr(mt, "<total type=\"mmap\" count=\""));
    void *br = sbrk(0); I(br == __curbrk); sbrk(4096); I((char *)__curbrk - (char *)br); brk(br); I(__curbrk == br); fpu_control_t cw; _FPU_GETCW(cw); I(cw); I(__fpu_control);
    /* printf functions of one's own that use the C library's */
    register_printf_specifier('W', fp, fpa); printf("%W|%.2W|%12.3W|%-12.1W|%+W|%012W|% W|%#.0W|%LW|%.20LW|%W\n", 1.5, 2.345, 3.14159, 2.5, 7.0, -8.25, 9.0, 3.0, 1.25L, 0.1L, 1e300 * 1e300);
    /* Profiling */
    static unsigned short buf[5000]; static unsigned wide[5000]; extern int main(void); struct timeval tv; I(profil(buf, sizeof buf, (size_t)main, 0x8000)); volatile double x = 1; struct timespec t0, t1; clock_gettime(CLOCK_PROCESS_CPUTIME_ID, &t0); do { for (int i = 0; i < 100000; i++) x = x * 1.0000001 + 1e-9; clock_gettime(CLOCK_PROCESS_CPUTIME_ID, &t1); } while (t1.tv_sec * 1000 + t1.tv_nsec / 1000000 < t0.tv_sec * 1000 + t0.tv_nsec / 1000000 + 300); I(profil(NULL, 0, 0, 0)); int hits = 0; for (int i = 0; i < 5000; i++) hits += buf[i]; I(hits > 10 && hits < 60); struct prof pr[1] = {{wide, sizeof wide, (size_t)main, 0x8000}}; I(sprofil(pr, 1, &tv, PROF_UINT)); I(tv.tv_usec); I(sprofil(NULL, 0, NULL, 0)); E(sprofil(pr, 1, NULL, 64)); signal(SIGPROF, SIG_IGN);
    __monstartup((unsigned long)main & ~0xfffful, ((unsigned long)main | 0xfffful)); moncontrol(1); _mcleanup(); struct stat st; I(stat("gmon.out", &st)); int g = open("gmon.out", O_RDONLY); char hd[64]; I(read(g, hd, 64) == 64); fwrite(hd, 1, 4, stdout); for (int i = 4; i < 20; i++) printf(" %d", hd[i]); printf(" tag %d rate %d\n", hd[20], *(int *)(hd + 41)); close(g);
    /* What the processor can do, as the C library sees it. */
    for (int i = 0; i < 12; i++) { const struct cpuid_feature *c = __x86_get_cpuid_feature_leaf(i); printf("leaf %d active %08x %08x %08x %08x", i, c->active_array[0], c->active_array[1], c->active_array[2], c->active_array[3]); if (i != 0) printf(" cpuid %08x %08x %08x %08x", c->cpuid_array[0], c->cpuid_array[1], c->cpuid_array[2], c->cpuid_array[3]); puts(""); } 
    snprintf(t, 400, "rm -r %s", d); chdir("/"); system(t); at_quick_exit(q1); __cxa_at_quick_exit(q2, NULL); quick_exit(3);
}
