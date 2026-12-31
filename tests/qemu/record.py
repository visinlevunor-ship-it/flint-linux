#!/usr/bin/env python3
"""Film Flint in QEMU: it boots, installs a package from the internet and runs it. In real time.

  tests/qemu/record.py target/flint-live.img OUT.gif

Needs what liveboot.py needs, and ffmpeg and gifsicle.
"""
import glob, os, re, shutil, socket, subprocess, sys, tempfile, threading, time

IMAGE, OUT = sys.argv[1:3]
CODE = os.environ.get("OVMF_CODE", "/usr/share/OVMF/OVMF_CODE_4M.fd")
VARS = os.environ.get("OVMF_VARS", "/usr/share/OVMF/OVMF_VARS_4M.fd")
KEYS = {" ": "spc", "\n": "ret", "-": "minus", "/": "slash", ".": "dot"}
work = tempfile.mkdtemp(prefix="flint-record-")
log = os.path.join(work, "serial.log")
shutil.copy(VARS, os.path.join(work, "vars.fd"))
p = subprocess.Popen(
    ["qemu-system-x86_64", "-machine", "q35", "-smp", "2", "-m", "2G", "-vga", "none", "-device", "VGA,edid=on,xres=960,yres=640", "-display", "none", "-no-reboot",
     "-serial", f"file:{log}", "-monitor", f"unix:{work}/keys,server,nowait", "-monitor", f"unix:{work}/film,server,nowait",
     "-drive", f"if=pflash,format=raw,readonly=on,file={CODE}", "-drive", f"if=pflash,format=raw,file={work}/vars.fd",
     "-drive", f"file={IMAGE},format=raw,if=virtio,snapshot=on", "-nic", "user,model=virtio-net-pci"] + os.environ.get("ACCEL", "").split())


def monitor(name):
    for _ in range(100):
        try:
            s = socket.socket(socket.AF_UNIX)
            s.connect(f"{work}/{name}")
            s.settimeout(10)
            ask(s, None)
            return s
        except OSError:
            time.sleep(0.05)
    sys.exit("no QEMU monitor")


def ask(s, command):
    if command:
        s.sendall(command.encode() + b"\n")
    got = b""
    while not got.endswith(b"(qemu) "):
        got += s.recv(65536)


keys, film = monitor("keys"), monitor("film")
frames, stop = [], threading.Event()


def same(a, b):
    """Is only the cursor different? It is two lines high, a letter is more."""
    if a is None or len(a) != len(b):
        return False
    row = 3 * int(a.split(maxsplit=2)[1])
    return sum(a[i:i + row] != b[i:i + row] for i in range(20, len(a), row)) < 4


def shoot():
    """A picture whenever the screen has changed, with the time."""
    last = None
    while not stop.is_set():
        t = time.time()
        f = f"{work}/{len(frames):05}.ppm"
        ask(film, f"screendump {f}")
        data = open(f, "rb").read()
        if same(last, data):
            os.remove(f)
        else:
            frames.append((t, f))
            last = data
        time.sleep(max(0, 0.06 - (time.time() - t)))


def type_keys(text, pause=0.085):
    for c in text:
        ask(keys, "sendkey " + KEYS.get(c, c) + " 20")
        time.sleep(pause)


def quiet(seconds, most):
    """Until the screen has not changed for a while."""
    end = time.time() + most
    while time.time() < end:
        if frames and time.time() - frames[-1][0] > seconds:
            return
        time.sleep(0.05)


def serial(pattern, most):
    end = time.time() + most
    while time.time() < end:
        if os.path.exists(log) and re.search(pattern, open(log, "rb").read().decode("utf-8", "replace")):
            return
        time.sleep(0.02)
    sys.exit(f"no {pattern!r} from Flint")


try:
    serial(r"Up/Down to choose", 90)
    camera = threading.Thread(target=shoot)
    camera.start()
    time.sleep(0.8)
    begin = time.time()
    type_keys("1")
    time.sleep(2.5)
    quiet(1.2, 20)
    type_keys("root\n"); quiet(0.4, 5)
    type_keys("flint\n"); time.sleep(2); quiet(0.9, 8)  # checking a password takes a moment
    type_keys("pkg install fastfetch\n"); time.sleep(1.5); quiet(2, 60)
    type_keys("fastfetch\n"); time.sleep(1); quiet(1.5, 15)
    end = time.time()
    stop.set()
    camera.join()
    with open(f"{work}/list", "w") as l:
        for (t, f), (n, _) in zip(frames, frames[1:] + [(end + 5, None)]):
            l.write(f"file '{f}'\nduration {n - t:.3f}\n")
        l.write(f"file '{frames[-1][1]}'\n")
    print(f"{len(frames)} pictures in {end - begin:.1f} s")
    subprocess.check_call(["ffmpeg", "-loglevel", "error", "-y", "-f", "concat", "-safe", "0", "-i", f"{work}/list", "-vf",
                           "fps=12.5,split[a][b];[a]palettegen=max_colors=48:stats_mode=diff[p];[b][p]paletteuse=dither=none:diff_mode=rectangle", f"{work}/raw.gif"])
    subprocess.check_call(["gifsicle", "-O3", "--loopcount=forever", f"{work}/raw.gif", "-o", OUT])
    subprocess.check_call(["ffmpeg", "-loglevel", "error", "-y", "-i", frames[-1][1], os.path.splitext(OUT)[0] + "-end.png"])
    print(f"{OUT}: {os.path.getsize(OUT) / 1e6:.2f} MB")
finally:
    stop.set()
    p.kill()
    shutil.rmtree(work, ignore_errors=True)
