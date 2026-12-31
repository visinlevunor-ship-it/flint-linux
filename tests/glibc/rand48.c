#include "check.h"
int main(void) {
    unsigned short x[3] = {1, 2, 3}, p[7] = {9, 8, 7, 6, 5, 4, 3};
    D(drand48()); I(lrand48()); I(mrand48());
    srand48(12345);
    for (int i = 0; i < 5; i++) { D(drand48()); I(lrand48()); I(mrand48()); }
    for (int i = 0; i < 3; i++) { D(erand48(x)); I(nrand48(x)); I(jrand48(x)); }
    unsigned short *old = seed48(x);
    printf("%d %d %d\n", old[0], old[1], old[2]);
    I(lrand48()); lcong48(p); I(lrand48()); I(mrand48()); D(erand48(x));
    srand48(-1); I(lrand48());
    struct drand48_data d; double r; long l;
    srand48_r(77, &d);
    for (int i = 0; i < 3; i++) { drand48_r(&d, &r); D(r); lrand48_r(&d, &l); I(l); mrand48_r(&d, &l); I(l); }
    memset(&d, 0, sizeof d); drand48_r(&d, &r); D(r);
}
