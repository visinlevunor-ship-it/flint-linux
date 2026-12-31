#!/usr/bin/env python3
"""Boot a finished image through UEFI in QEMU, exactly as it is released.

Picks the first entry in Flint's boot menu, logs in on the screen's console
with a (virtual) keyboard, and has the shell report back over the serial port. That covers
flint-boot, the kernel, init, login, the boot partition, and a network driver loaded from it.

  tests/qemu/liveboot.py target/flint-live.img [SCREENSHOT.ppm]    (the picture is for failures)

  --entry N       the boot menu entry (default 1, the one people get)
  --usb           attach the image as a USB stick
  --keep          let Flint write to the image file (otherwise changes are thrown away)
  --mark write    leave a file in /root; "found" or "gone": check for it on a later boot
  --ventoy        the image is a Ventoy stick: check that Flint opened its own image on it

Environment: OVMF_CODE, OVMF_VARS (UEFI firmware), QEMU, ACCEL (e.g. -enable-kvm),
SLOW (timeout multiplier, default 1).
"""
import argparse, os, re, shutil, socket, subprocess, sys, tempfile, time

ap = argparse.ArgumentParser()
ap.add_argument("image")
ap.add_argument("picture", nargs="?")
ap.add_argument("--entry", default="1")
ap.add_argument("--usb", action="store_true")
ap.add_argument("--keep", action="store_true")
ap.add_argument("--ventoy", action="store_true")
ap.add_argument("--mark", choices=["write", "found", "gone"])
opt = ap.parse_args()
IMAGE = opt.image
ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
VERSION = open(os.path.join(ROOT, "VERSION")).read().strip()
CODE = os.environ.get("OVMF_CODE", "/usr/share/OVMF/OVMF_CODE_4M.fd")
VARS = os.environ.get("OVMF_VARS", "/usr/share/OVMF/OVMF_VARS_4M.fd")
SLOW = float(os.environ.get("SLOW", "1"))
KEYS = {" ": "spc", "\n": "ret", "-": "minus", "/": "slash", ".": "dot", ";": "semicolon",
        ">": "shift-dot", "$": "shift-4", "(": "shift-9", ")": "shift-0"}

work = tempfile.mkdtemp(prefix="flint-liveboot-")
log, mon = os.path.join(work, "serial.log"), os.path.join(work, "monitor")
shutil.copy(VARS, os.path.join(work, "vars.fd"))
p = subprocess.Popen(
    [os.environ.get("QEMU", "qemu-system-x86_64"), "-machine", "q35", "-m", "1G", "-display", "none",
     "-no-reboot", "-audiodev", "none,id=snd", "-device", "intel-hda", "-device", "hda-duplex,audiodev=snd", "-serial", f"file:{log}", "-monitor", f"unix:{mon},server,nowait",
     "-drive", f"if=pflash,format=raw,readonly=on,file={CODE}",
     "-drive", f"if=pflash,format=raw,file={work}/vars.fd",
     "-drive", f"file={IMAGE},format=raw,if=none,id=image,snapshot={'off' if opt.keep else 'on'}",
     *(["-device", "qemu-xhci", "-device", "usb-storage,drive=image,removable=on"] if opt.usb else ["-device", "ide-hd,drive=image"]),
     "-nic", "user,model=e1000e"] + os.environ.get("ACCEL", "").split())


def serial():
    try:
        text = open(log, "rb").read().decode("utf-8", "replace").replace("\r", "")
        return re.sub(r"\x1b\[[0-9;?]*[A-Za-z]", "", text)  # without colors
    except FileNotFoundError:
        return ""


def expect(pattern, timeout):
    end = time.time() + timeout * SLOW
    while time.time() < end:
        if re.search(pattern, serial()):
            return
        if p.poll() is not None:
            raise AssertionError(f"qemu exited while waiting for {pattern!r}")
        time.sleep(0.2)
    raise AssertionError(f"timeout waiting for {pattern!r}")


def monitor(*commands):
    s = socket.socket(socket.AF_UNIX)
    s.connect(mon)
    for c in commands:
        s.sendall(c.encode() + b"\n")
        time.sleep(0.12)
    s.close()


def type_keys(text):
    monitor(*("sendkey " + KEYS.get(c, f"shift-{c.lower()}" if c.isupper() else c) for c in text))


def report(command, pattern, timeout):
    """Type COMMAND on tty1 until its output shows up on the serial port."""
    for _ in range(4):
        type_keys(f"{command} >/dev/ttyS0\n")
        try:
            return expect(pattern, timeout / 4)
        except AssertionError:
            if p.poll() is not None:
                raise
    raise AssertionError(f"no {pattern!r} from {command!r}")


try:
    expect(r"Up/Down to choose", 90)
    monitor(f"sendkey {opt.entry}")
    print("ok   flint-boot, kernel and init start", flush=True)
    time.sleep(15 * SLOW)  # drivers load, then login starts on tty1
    type_keys("root\n"); time.sleep(2 * SLOW)
    type_keys("flint\n"); time.sleep(3 * SLOW)
    report("echo uid-$(id -u)-end", r"uid-0-end", 24)
    print("ok   root logs in on the console", flush=True)
    report("cat /run/flint/boot-time", r"\n\d+\.\d\d\n", 24)
    seconds = float(re.findall(r"\n(\d+\.\d\d)\n", serial())[-1])
    report("cat /run/flint/boot-stages", r"services start", 24)
    stages = list(dict.fromkeys(re.findall(r"\n(\d+\.\d\d [^\n]+)", serial())))
    note = f"ready for login {seconds} s after the kernel started; " + ", ".join(stages)
    # The first boot of a persistent image also makes and formats the data partition, once.
    if seconds >= (10 if opt.mark == "write" else 2) * SLOW:
        raise AssertionError(note)
    print(f"ok   {note}", flush=True)
    if os.environ.get("GITHUB_ACTIONS"):
        print(f"::notice title={os.path.basename(IMAGE)}::{note}")
    if os.environ.get("GITHUB_ACTIONS") and opt.mark is None:
        time.sleep(5)  # the remaining drivers
        report("free -m", r"\nMem:[ \d]+", 24)
        print(f"::notice title={os.path.basename(IMAGE)} memory::" + " ".join(re.findall(r"\n *(total[^\n]*)\n(Mem:[^\n]*)", serial())[-1]))
    report("ls /boot/FLINT", r"DRIVERS", 24)
    print("ok   the boot partition is mounted", flush=True)
    report("cat /proc/net/route", r"\n(eth|en)\w*\s+00000000\s", 40)
    print("ok   network driver loaded, DHCP gave a default route", flush=True)
    if opt.ventoy:
        report("cat /run/flint/ventoy", r"\nloop\d+ sd\w+", 24)
        print("ok   Flint opened its image on the Ventoy stick", flush=True)
    if opt.mark == "write":
        report("echo kept > /root/mark; echo mark-$(cat /root/mark)-end", r"mark-kept-end", 24)
        print("ok   left a file", flush=True)
    elif opt.mark:
        report("echo mark-$(cat /root/mark)-end", r"mark-kept-end" if opt.mark == "found" else r"mark--end", 24)
        print(f"ok   the file from the last boot is {opt.mark}", flush=True)
    report("net", r"address\s+fec0::[0-9a-f:]+/64", 40)
    report("cat /run/resolv.conf", r"nameserver fec0::3", 24)
    print("ok   IPv6 address and DNS server from the router", flush=True)
    report("ls /dev/snd", r"pcmC0D0p", 24)
    print("ok   sound card found", flush=True)
    report("ls /dev/fuse /dev/net/tun /dev/loop-control", r"\n/dev/fuse\n/dev/loop-control\n/dev/net/tun\n", 40)
    print("ok   devices that programs open by name", flush=True)
    type_keys("poweroff\n")
    p.wait(60 * SLOW)
    print("ok   poweroff\n\nIMAGE BOOTS")
except (AssertionError, subprocess.TimeoutExpired) as e:
    print(f"\nFAILED: {e}\n---- end of serial log ----\n" + "\n".join(serial().splitlines()[-60:]))
    if os.environ.get("GITHUB_ACTIONS"):  # shown on the run's page
        tail = "\n".join([str(e)] + serial().splitlines()[-14:])
        tail = re.sub(r"\x1b\[[0-9;?]*[A-Za-z]", "", tail)
        print(f"::error title={os.path.basename(IMAGE)}::" + tail.replace("%", "%25").replace("\n", "%0A"))
    if p.poll() is None and opt.picture:
        monitor(f"screendump {os.path.abspath(opt.picture)}")
        time.sleep(1)
    p.kill()
    sys.exit(1)
finally:
    shutil.rmtree(work, ignore_errors=True)
