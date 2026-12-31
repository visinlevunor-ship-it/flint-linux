#include "check.h"
#include <fcntl.h>
#include <pty.h>
#include <sys/wait.h>
#include <termios.h>
#include <utmp.h>
int main(void) {
    int m, s, st; char name[64], buf[64]; struct winsize w = {24, 80, 0, 0}, g; struct termios t;
    I(openpty(&m, &s, name, NULL, &w)); I(strcmp(name, ptsname(m))); I(!strncmp(name, "/dev/pts/", 9)); I(isatty(s));
    I(ioctl(s, TIOCGWINSZ, &g)); I(g.ws_col); I(ptsname_r(m, buf, 3)); I(ptsname_r(m, buf, 64)); I(strcmp(buf, name)); I(ptsname_r(0, buf, 64) != 0);
    I(tcgetattr(s, &t)); cfmakeraw(&t); printf("%x %x %x %x %d %d\n", t.c_iflag, t.c_oflag, t.c_cflag, t.c_lflag, t.c_cc[VMIN], t.c_cc[VTIME]);
    I(tcsetattr(s, TCSANOW, &t)); I(write(m, "abc", 3)); I(tcflush(s, TCIFLUSH)); I(tcdrain(s)); I(tcsendbreak(s, 0)); I(tcflow(s, TCOON)); E(tcgetsid(s)); E(tcdrain(-1));
    close(m); close(s);
    pid_t p = forkpty(&m, NULL, NULL, &w); if (!p) { printf("tty %d leader %d\n", isatty(0) && isatty(1), getsid(0) == getpid()); fflush(stdout); _exit(tcgetsid(0) == getpid() ? 7 : 8); }
    int n = 0, r; while (n < 63 && (r = read(m, buf + n, 63 - n)) > 0) n += r; buf[n] = 0; S(buf); waitpid(p, &st, 0); I(WEXITSTATUS(st));
    S(ctermid(NULL)); S(ctermid(buf)); int fd = posix_openpt(O_RDWR | O_NOCTTY); I(fd >= 0); I(grantpt(fd)); I(unlockpt(fd)); close(fd);
    fd = open("/dev/null", O_RDWR); E(grantpt(fd)); E(unlockpt(fd)); E(tcgetsid(fd)); E(grantpt(-1));
}
