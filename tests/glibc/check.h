/* Programs here print what glibc's functions do. run.sh runs each one on the real glibc and on
   flint-glibc and compares the output, so nothing that changes from run to run may be printed. */
#define _GNU_SOURCE
#include <errno.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#define I(e) printf("%s = %lld\n", #e, (long long)(e))
#define S(e) do { const char *s_ = (e); printf("%s = %s\n", #e, s_ ? s_ : "(null)"); } while (0)
#define D(e) printf("%s = %a\n", #e, (double)(e))
/* The result, and errno when it is -1. */
#define E(e) do { errno = 0; long long r_ = (long long)(e); printf("%s = %lld errno %d\n", #e, r_, r_ == -1 ? errno : 0); } while (0)
