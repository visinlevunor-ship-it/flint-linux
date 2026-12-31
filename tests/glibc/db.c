#include "check.h"
#include <aliases.h>
#include <arpa/inet.h>
#include <fstab.h>
#include <grp.h>
#include <gshadow.h>
#include <netdb.h>
#include <netinet/ether.h>
#include <pwd.h>
#include <shadow.h>
#include <utmp.h>
#include <utmpx.h>
static void list(char **p) { for (; p && *p; p++) printf(" %s", *p); puts(""); }
static void pw(struct passwd *p) { if (p) printf("%s:%s:%u:%u:%s:%s:%s\n", p->pw_name, p->pw_passwd, p->pw_uid, p->pw_gid, p->pw_gecos, p->pw_dir, p->pw_shell); else puts("none"); }
static void gr(struct group *g) { if (g) { printf("%s:%s:%u", g->gr_name, g->gr_passwd, g->gr_gid); list(g->gr_mem); } else puts("none"); }
static void sp(struct spwd *s) { if (s) printf("%s:%s:%ld:%ld:%ld:%ld:%ld:%ld:%lu\n", s->sp_namp, s->sp_pwdp, s->sp_lstchg, s->sp_min, s->sp_max, s->sp_warn, s->sp_inact, s->sp_expire, s->sp_flag); else puts("none"); }
static FILE *text(const char *s) { FILE *f = tmpfile(); fputs(s, f); rewind(f); return f; }
static void back(FILE *f) { char l[300]; rewind(f); while (fgets(l, 300, f)) printf("| %s", l); fclose(f); }
static void ut(struct utmp *u) { if (u) printf("%d %d %.32s %.4s %.32s %.20s\n", u->ut_type, u->ut_pid, u->ut_line, u->ut_id, u->ut_user, u->ut_host); else printf("none errno %d\n", errno); }
int main(void) {
    struct passwd p, *pr; struct group g, *gp; struct spwd s, *sr; char b[2000]; int e, h, n;
    FILE *f = text("# comment\nroot:x:0:0:root:/root:/bin/sh\n\nbad line\nx:y:notanumber:1:a:b:c\nann::1000:100:Ann,,,:/home/ann:/bin/zsh\nend:x:5:5:::"); for (int i = 0; i < 4; i++) pw(fgetpwent(f)); rewind(f); I(fgetpwent_r(f, &p, b, 5, &pr)); I(pr == NULL); I(fgetpwent_r(f, &p, b, 2000, &pr)); pw(pr); while (!fgetpwent_r(f, &p, b, 2000, &pr)) pw(pr); I(pr == NULL); fclose(f);
    f = text("wheel:x:0:root,ann\nempty::7:\nodd:x:8: a , b,,c\n"); for (int i = 0; i < 4; i++) gr(fgetgrent(f)); rewind(f); I(fgetgrent_r(f, &g, b, 9, &gp)); I(fgetgrent_r(f, &g, b, 2000, &gp)); gr(gp); fclose(f);
    f = text("root:$6$x:19000:0:99999:7:::\nann:!:::::::\nbob:*:1:2:3:4:5:6:7\n"); for (int i = 0; i < 4; i++) sp(fgetspent(f)); fclose(f); sp(sgetspent("eve:p:1:2:3:4:5:6:9")); I(sgetspent_r("eve:p:1:2:3:4:5:6:9", &s, b, 4, &sr)); I(sgetspent_r("eve:p:1:2:3:4:5:6:", &s, b, 99, &sr)); sp(sr);
    struct sgrp *sg = sgetsgent("grp:!:adm1,adm2:m1,m2,m3"); printf("%s:%s", sg->sg_namp, sg->sg_passwd); list(sg->sg_adm); list(sg->sg_mem);
    f = tmpfile(); struct passwd np = {"new", "x", 1, 2, "a:b", "/h", NULL}; E(putpwent(&np, f)); np.pw_dir = "a:b"; E(putpwent(&np, f)); char *m[] = {"a", "b", NULL}, *bad[] = {"a,b", NULL}; struct group ng = {"g", "p", 3, m}; E(putgrent(&ng, f)); ng.gr_mem = bad; E(putgrent(&ng, f)); struct spwd ns = {"n", "p", 1, -1, 3, -1, -1, 6, -1UL}; E(putspent(&ns, f)); struct sgrp nsg = {"n", "p", m, m}; E(putsgent(&nsg, f)); back(f);
    setpwent(); for (int i = 0; i < 20; i++) pw(getpwent()); setpwent(); I(getpwent_r(&p, b, 2000, &pr)); pw(pr); endpwent(); setgrent(); for (int i = 0; i < 20; i++) gr(getgrent()); endgrent(); I(getpw(0, b)); S(b);
    struct servent *se, sv; const char *names[] = {"http", "www", "ssh", "domain", "nope"}; for (int i = 0; i < 5; i++) { se = getservbyname(names[i], "tcp"); if (se) { printf("%s %d %s", se->s_name, ntohs(se->s_port), se->s_proto); list(se->s_aliases); } else puts("none"); } se = getservbyport(htons(53), NULL); if (se) { printf("%s %s", se->s_name, se->s_proto); list(se->s_aliases); } setservent(1); n = 0; while ((se = getservent())) n += ntohs(se->s_port); I(n); setservent(0); I(getservent_r(&sv, b, 2000, &se)); if (se) S(se->s_name); endservent();
    struct protoent *pe; setprotoent(0); while ((pe = getprotoent())) { printf("%s %d", pe->p_name, pe->p_proto); list(pe->p_aliases); } endprotoent(); pe = getprotobyname("TCP"); if (pe) S(pe->p_name); pe = getprotobynumber(17); if (pe) S(pe->p_name); I(getprotobyname("nope") == NULL);
    struct rpcent *re; setrpcent(0); while ((re = getrpcent())) { printf("%s %d", re->r_name, re->r_number); list(re->r_aliases); } endrpcent(); re = getrpcbyname("portmap"); if (re) S(re->r_name); I(getrpcbynumber(999999) == NULL);
    struct netent *ne, nn; setnetent(0); while ((ne = getnetent())) { printf("%s %x %d", ne->n_name, ne->n_net, ne->n_addrtype); list(ne->n_aliases); } endnetent(); ne = getnetbyname("loopback"); if (ne) printf("%x\n", ne->n_net); I(getnetbyname_r("nope", &nn, b, 2000, &ne, &h)); I(ne == NULL); I(h);
    struct hostent *he; sethostent(0); while ((he = gethostent())) { printf("%s %s", he->h_name, inet_ntoa(*(struct in_addr *)he->h_addr)); list(he->h_aliases); } endhostent();
    struct ether_addr ea, *ep; const char *macs[] = {"0:1:2:a:B:ff", "00:11:22:33:44:55", "1:2:3", "g:1:2:3:4:5", ""}; for (int i = 0; i < 5; i++) { ep = ether_aton(macs[i]); if (ep) S(ether_ntoa(ep)); else puts("none"); } I(ether_line("0:1:2:3:4:5   box # c", &ea, b)); S(b); S(ether_ntoa(&ea)); I(ether_line("# x", &ea, b)); I(ether_hostton("nope", &ea));
    I(setfsent()); struct fstab *fs; while ((fs = getfsent())) printf("%s %s %s %s %s %d %d\n", fs->fs_spec, fs->fs_file, fs->fs_vfstype, fs->fs_mntops, fs->fs_type, fs->fs_freq, fs->fs_passno); fs = getfsfile("/"); if (fs) S(fs->fs_spec); endfsent(); char *sh; while ((sh = getusershell())) S(sh); setusershell(); S(getusershell()); endusershell(); I(getaliasbyname("nobody-here") == NULL); I(innetgr("nope", NULL, NULL, NULL)); I(setnetgrent("nope"));
    strcpy(b, "/tmp/flint-utmp-XXXXXX"); int fd = mkstemp(b); I(utmpname(b)); struct utmp u, *up, r = {0}; memset(&u, 0, sizeof u); for (int i = 0; i < 4; i++) { u.ut_type = i == 3 ? LOGIN_PROCESS : USER_PROCESS; u.ut_pid = 100 + i; sprintf(u.ut_line, "tty%d", i); u.ut_id[0] = 'a' + i; sprintf(u.ut_user, "user%d", i); I(pututline(&u) != NULL); }
    setutent(); while ((up = getutent())) ut(up); errno = 0; ut(getutent()); setutent(); strcpy(r.ut_line, "tty2"); ut(getutline(&r)); setutent(); r.ut_type = USER_PROCESS; r.ut_id[0] = 'b'; ut(getutid(&r)); strcpy(u.ut_user, "again"); setutent(); u.ut_id[0] = 'c'; strcpy(u.ut_line, "tty2"); I(pututline(&u) != NULL); setutent(); while (!getutent_r(&r, &up)) ut(up); I(logout("tty1")); I(logout("tty9")); setutent(); while ((up = getutent())) ut(up); I(lseek(fd, 0, SEEK_END)); updwtmp(b, &u); I(lseek(fd, 0, SEEK_END)); endutent(); unlink(b); e = 0; I(e);
}
