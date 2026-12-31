#!/bin/sh
# gdb, itself running on flint-glibc, debugs a program with threads that runs on flint-glibc too:
# it needs libthread_db to know the threads and their variables.
#
#   tests/glibc/gdb.sh LD_FLINT.SO
set -eu
LD=$(readlink -f "$1")
W=$(mktemp -d)
trap 'rm -rf "$W"' EXIT
# On Flint both names are in /lib64; gdb looks for threads when it sees a libc.
cp "$LD" "$W/ld-linux-x86-64.so.2"
ln -s ld-linux-x86-64.so.2 "$W/libc.so.6"
LD=$W/ld-linux-x86-64.so.2
cat > "$W/t.c" <<'C'
#include <pthread.h>
#include <unistd.h>
static __thread int own = 7;
static pthread_barrier_t all;
static pthread_key_t key;
void here(int n) { (void)n; }
static void *work(void *a) { own = (int)(long)a * 100; pthread_setspecific(key, a); pthread_barrier_wait(&all); if (a == (void *)2) here(2); pthread_barrier_wait(&all); return a; }
int main(void) { pthread_t t[3]; pthread_key_create(&key, 0); pthread_barrier_init(&all, 0, 4); for (long i = 0; i < 3; i++) pthread_create(&t[i], 0, work, (void *)(i + 1)); pthread_barrier_wait(&all); pthread_barrier_wait(&all); for (int i = 0; i < 3; i++) pthread_join(t[i], 0); return 0; }
C
cc -g -O0 -pthread -o "$W/t" "$W/t.c" -Wl,--dynamic-linker="$LD"
# A copy of gdb with our loader: a shorter path fits in the old one's place.
ln -s "$LD" /tmp/ldf
python3 - "$(command -v gdb)" "$W/gdb" <<'P'
import os, sys
b = open(sys.argv[1], "rb").read()
old, new = b"/lib64/ld-linux-x86-64.so.2\0", b"/tmp/ldf\0"
assert b.count(old) == 1
open(sys.argv[2], "wb").write(b.replace(old, new.ljust(len(old), b"\0")))
os.chmod(sys.argv[2], 0o755)
P
"$W/gdb" -nx -batch -iex 'set auto-load safe-path /' -iex 'set debuginfod enabled off' -ex 'break here' -ex run -ex 'info threads' -ex 'thread apply all print own' -ex 'info sharedlibrary' -ex continue "$W/t" > "$W/out" 2>&1 || true
rm /tmp/ldf
cat "$W/out"
bad=0
want() {
    grep -Eq "$1" "$W/out" || { bad=1; echo "::error title=gdb on flint-glibc::no '$1' in: $(tail -n 40 "$W/out" | cut -c1-200 | tr '\n' '~' | sed 's/%/%25/g; s/~/%0A/g')"; }
}
want 'Using host libthread_db'
want 'Thread 0x[0-9a-f]+ \(LWP [0-9]+\)'
want 'hit Breakpoint 1, here \(n=2\)'
want '^\$[0-9]+ = 100$'
want '^\$[0-9]+ = 200$'
want '^\$[0-9]+ = 300$'
want '^\$[0-9]+ = 7$'
want 'exited normally'
exit $bad
