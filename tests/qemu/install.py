#!/usr/bin/env python3
"""Install Flint from a finished image onto a disk in QEMU, then start it from that disk alone.

  tests/qemu/install.py target/flint-live.img whole [--ask]    erase an empty disk (--ask: answer
                                                               flint-install's questions by hand)
  tests/qemu/install.py target/flint-live.iso beside           into the free space of a disk that is
                                                               laid out like a Windows PC's

The image is a USB stick here. Afterwards the stick is gone, and Flint has to start through the boot
entry flint-install made, keep a file over a restart, and start on a computer that forgot its boot
entries. With "beside", every old partition must still have exactly the same bytes.

  --persistent    the image keeps files: a file made on the stick has to arrive on the disk
  --desktop       install dwm as well, and see that it starts after logging in
  --offline       no network while installing
  --bus nvme|sata how the disk is attached (default nvme)

Needs sgdisk, sfdisk, mtools, e2fsck and fsck.fat. Environment: as in liveboot.py.
"""
import argparse, hashlib, json, os, re, shutil, socket, subprocess, sys, tempfile, time

ap = argparse.ArgumentParser()
ap.add_argument("image")
ap.add_argument("mode", choices=["whole", "beside"])
ap.add_argument("--ask", action="store_true")
ap.add_argument("--persistent", action="store_true")
ap.add_argument("--desktop", action="store_true")
ap.add_argument("--offline", action="store_true")
ap.add_argument("--bus", choices=["nvme", "sata"], default="nvme")
opt = ap.parse_args()
CODE = os.environ.get("OVMF_CODE", "/usr/share/OVMF/OVMF_CODE_4M.fd")
VARS = os.environ.get("OVMF_VARS", "/usr/share/OVMF/OVMF_VARS_4M.fd")
SLOW = float(os.environ.get("SLOW", "1"))
KEYS = {" ": "spc", "[": "bracket_left", "]": "bracket_right", "*": "shift-8", "\n": "ret", "-": "minus", "/": "slash", ".": "dot", ";": "semicolon", ">": "shift-dot",
        "$": "shift-4", "(": "shift-9", ")": "shift-0", "&": "shift-7", "|": "shift-backslash", "?": "shift-slash"}
NAME = f"{os.path.basename(opt.image)} {opt.mode} {opt.bus}"
MIB = 1 << 20

work = tempfile.mkdtemp(prefix="flint-install-")
disk, nvram = os.path.join(work, "disk.img"), os.path.join(work, "vars.fd")
machine = None


class Machine:
    def __init__(self, stick):
        self.log, self.mon = os.path.join(work, "serial.log"), os.path.join(work, "monitor")
        for f in (self.log, self.mon):
            if os.path.exists(f):
                os.remove(f)
        bus = ["-device", "nvme,drive=disk,serial=flint"] if opt.bus == "nvme" else ["-device", "ide-hd,drive=disk"]
        usb = ["-drive", f"file={stick},format=raw,if=none,id=stick,snapshot={'off' if opt.persistent else 'on'}",
               "-device", "qemu-xhci", "-device", "usb-storage,drive=stick,removable=on,bootindex=0"] if stick else []
        self.p = subprocess.Popen(
            [os.environ.get("QEMU", "qemu-system-x86_64"), "-machine", "q35", "-m", "1G", "-display", "none", "-no-reboot",
             "-serial", f"file:{self.log}", "-monitor", f"unix:{self.mon},server,nowait",
             "-drive", f"if=pflash,format=raw,readonly=on,file={CODE}", "-drive", f"if=pflash,format=raw,file={nvram}",
             "-drive", f"file={disk},format=raw,if=none,id=disk,discard=unmap", *bus, *usb,
             "-nic", "none" if stick and opt.offline else "user,model=e1000e"] + os.environ.get("ACCEL", "").split())

    def serial(self):
        try:
            text = open(self.log, "rb").read().decode("utf-8", "replace").replace("\r", "")
        except FileNotFoundError:
            return ""
        return re.sub(r"\x1b\[[0-9;?]*[A-Za-z]", "", text)

    def expect(self, pattern, timeout):
        end = time.time() + timeout * SLOW
        while time.time() < end:
            found = re.search(pattern, self.serial())
            if found:
                return found
            if self.p.poll() is not None:
                raise AssertionError(f"qemu exited while waiting for {pattern!r}")
            time.sleep(0.2)
        raise AssertionError(f"timeout waiting for {pattern!r}")

    def monitor(self, *commands):
        s = socket.socket(socket.AF_UNIX)
        s.connect(self.mon)
        for c in commands:
            s.sendall(c.encode() + b"\n")
            time.sleep(0.12)
        s.close()

    def type(self, text):
        self.monitor(*("sendkey " + KEYS.get(c, f"shift-{c.lower()}" if c.isupper() else c) for c in text))

    def report(self, command, pattern, timeout=24):
        """Type COMMAND on tty1 until its output shows up on the serial port."""
        for _ in range(4):
            self.type(f"{command} >/dev/ttyS0\n")
            try:
                return self.expect(pattern, timeout / 4)
            except AssertionError:
                if self.p.poll() is not None:
                    raise
        raise AssertionError(f"no {pattern!r} from {command!r}")

    def login(self, desktop=False):
        time.sleep(15 * SLOW)
        if desktop:
            # Logging in on the first screen starts dwm; the rest of the test goes on on the second one.
            self.type("root\n"); time.sleep(2 * SLOW)
            self.type("flint\n"); time.sleep(20 * SLOW)
            self.picture("desktop")
            self.monitor("sendkey ctrl-alt-f2"); time.sleep(2 * SLOW)
        self.type("root\n"); time.sleep(2 * SLOW)
        self.type("flint\n"); time.sleep(3 * SLOW)
        self.report("echo uid-$(id -u)-end", r"uid-0-end")

    def picture(self, what):
        os.makedirs("target", exist_ok=True)
        self.monitor(f"screendump {os.path.abspath('target/install-' + NAME.replace(' ', '-') + '-' + what + '.ppm')}")
        time.sleep(1)

    def leave(self, how):
        self.type(how + "\n")
        self.p.wait(60 * SLOW)


def ok(text):
    print(f"ok   {NAME}: {text}", flush=True)


def table():
    return json.loads(subprocess.check_output(["sfdisk", "--json", disk]))["partitiontable"]


def digest(p):
    h, left = hashlib.sha256(), p["size"] * 512
    with open(disk, "rb") as f:
        f.seek(p["start"] * 512)
        while left:
            b = f.read(min(MIB, left))
            h.update(b)
            left -= len(b)
    return h.hexdigest()


def windows():
    """Partitions as Windows makes them, with the room somebody gained by making C: smaller."""
    subprocess.check_call(["sgdisk", "-a", "2048", "-n", "1:0:+100M", "-t", "1:ef00", "-c", "1:EFI system partition",
                           "-n", "2:0:+16M", "-t", "2:0c01", "-c", "2:Microsoft reserved partition",
                           "-n", "3:0:+900M", "-t", "3:0700", "-c", "3:Basic data partition",
                           "-n", "4:-500M:0", "-t", "4:2700", "-c", "4:Recovery", "-A", "4:set:0", disk], stdout=subprocess.DEVNULL)
    with open(disk, "r+b") as f:
        for p in table()["partitions"]:
            f.seek(p["start"] * 512)
            for _ in range(p["size"] * 512 // MIB):
                f.write(os.urandom(MIB))
    # The EFI partition is a real one, with a stand-in for Windows' own loader.
    esp = os.path.join(work, "esp.img")
    with open(esp, "wb") as f:
        f.truncate(100 * MIB)
    subprocess.check_call(["mkfs.fat", "-F", "32", esp], stdout=subprocess.DEVNULL)
    subprocess.check_call(["mmd", "-i", esp, "::EFI", "::EFI/Microsoft", "::EFI/Microsoft/Boot"])
    subprocess.check_call(["mcopy", "-i", esp, __file__, "::EFI/Microsoft/Boot/bootmgfw.efi"])
    with open(disk, "r+b") as f:
        f.seek(table()["partitions"][0]["start"] * 512)
        f.write(open(esp, "rb").read())


def check_filesystems(boot, data):
    """What flint-install made, looked at by other people's tools."""
    said = subprocess.check_output(["sgdisk", "--verify", disk], text=True)
    if "No problems found" not in said:
        raise AssertionError(f"sgdisk finds problems in the partition table: {said}")
    part = os.path.join(work, "boot.img")
    subprocess.check_call(["dd", f"if={disk}", f"of={part}", "bs=1M", f"skip={boot['start'] * 512}", f"count={boot['size'] * 512}",
                           "iflag=skip_bytes,count_bytes", "conv=sparse", "status=none"])
    r = subprocess.run(["fsck.fat", "-n", part], capture_output=True, text=True)
    if r.returncode:
        raise AssertionError(f"fsck.fat: {r.stdout[-600:]}")
    r = subprocess.run(["e2fsck", "-fn", f"{disk}?offset={data['start'] * 512}"], capture_output=True, text=True)
    if r.returncode:
        raise AssertionError(f"e2fsck: {(r.stdout + r.stderr)[-600:]}")


def start(stick, what):
    global machine
    machine = Machine(stick)
    if stick:
        machine.expect(r"Up/Down to choose", 90)
        machine.monitor("sendkey 1")
    machine.login(desktop=opt.desktop and not stick)
    ok(what)
    return machine


try:
    with open(disk, "wb") as f:
        f.truncate((20 if opt.mode == "whole" else 10) << 30)
    before = {}
    if opt.mode == "beside":
        windows()
        before = {p["uuid"]: (p, digest(p)) for p in table()["partitions"]}
    shutil.copy(VARS, nvram)
    target = "nvme0n1" if opt.bus == "nvme" else "sda"

    m = start(opt.image, "the image starts")
    m.report("cat /proc/partitions", rf"\s{target}\n")
    if opt.bus == "sata" and not re.search(r"\ssda\n", m.serial()):
        raise AssertionError("the disk has another name than expected")
    # Which of sda and sdb is the stick depends on who was faster.
    if opt.bus == "sata":
        size = m.report("echo size-$(cat /sys/block/sda/size)-end", r"size-(\d+)-end")[1]
        if int(size) != os.path.getsize(disk) // 512:
            target = "sdb"
    if opt.persistent:
        m.report("echo carried > /root/mark; sync; echo mark-$(cat /root/mark)-end", r"mark-carried-end")
    log = "/dev/ttyS0 2>&1"
    if opt.ask:
        m.type(f"flint-install >{log}; echo install-$?-end >/dev/ttyS0\n")
        questions = [(r"Install on which disk \(number\)\? ", "1"), (r"Choose 1 or 2: ", "2" if opt.mode == "whole" else "1")]
        if opt.mode == "whole":
            questions.append((r"Type the disk name \(\w+\) to go ahead: ", target))
        if opt.persistent:
            questions.append((r"Copy what you changed on this system[^\n]*\] ", "y"))
        questions.append((r"Start Flint by default[^\n]*\] ", "y"))
        # Enter is dwm with Flint's look; 2 is no desktop.
        questions.append((r"Desktop \(number[^\n]*: ", "" if opt.desktop else "2"))
        if opt.desktop:
            questions += [(r"Look \(number[^\n]*: ", ""), (r"Theme \(number[^\n]*: ", "ocean")]
        if opt.mode == "beside":
            questions.append((r"Create Flint's partitions[^\n]*\] ", "y"))
        for question, answer in questions:
            m.expect(question + "$", 20)
            m.type(answer + "\n")
    else:
        desktop = "dwm --theme ocean" if opt.desktop else "none"
        how = "--whole-disk" if opt.mode == "whole" else "--free-space"
        m.type(f"flint-install --disk {target} {how} --copy --default --desktop {desktop} --yes >{log}; echo install-$?-end >/dev/ttyS0\n")
    if m.expect(r"\ninstall-(\d+)-end", 300)[1] != "0":
        raise AssertionError("flint-install failed")
    if "added boot entry" not in m.serial():
        raise AssertionError("no boot entry was made")
    if opt.desktop and "no desktop:" in m.serial():
        raise AssertionError("the desktop was not installed")
    m.leave("poweroff")
    ok("flint-install is done")

    parts = table()["partitions"]
    new = [p for p in parts if p["uuid"] not in before]
    if sorted(p.get("name", "") for p in new) != ["Flint boot", "Flint data"]:
        raise AssertionError(f"unexpected partitions: {new}")
    boot, data = sorted(new, key=lambda p: p["start"])
    for uuid, (p, was) in before.items():
        now = [q for q in parts if q["uuid"] == uuid]
        if now != [p]:
            raise AssertionError(f"the partition {p['name']!r} was changed: {p} is now {now}")
        if digest(p) != was:
            raise AssertionError(f"the contents of {p['name']!r} were changed")
    if before:
        ok(f"all {len(before)} old partitions are byte for byte the same")
    check_filesystems(boot, data)
    ok("sgdisk, fsck.fat and e2fsck find nothing wrong")

    m = start(None, "Flint starts from the disk, through its boot entry")
    m.report("echo live-$(grep -c flint.live /proc/cmdline)-end", r"live-0-end")
    m.report("cat /proc/mounts", rf"/dev/{'nvme0n1p' if opt.bus == 'nvme' else 'sda'}\d+ \S+ ext4")
    if opt.persistent:
        m.report("echo mark-$(cat /root/mark)-end", r"mark-carried-end")
        ok("the file from the stick came along")
    if opt.desktop:
        m.report("echo wm-$(cat /proc/[0-9]*/comm | grep -cx -e dwm -e Xorg)-end", r"wm-[2-9]-end")
        ok("dwm started after logging in")
    m.report("echo kept > /root/kept; sync; echo kept-$(cat /root/kept)-end", r"kept-kept-end")
    m.report("pkg install tree; echo pkg-$?-end", r"pkg-0-end", 120)
    m.leave("reboot")
    # As if the computer had lost its settings: the loader's standard place has to do.
    if opt.mode == "whole":
        shutil.copy(VARS, nvram)
    m = start(None, "it starts again" + (", on a computer that forgot its boot entries" if opt.mode == "whole" else ""))
    m.report("echo kept-$(cat /root/kept)-end", r"kept-kept-end")
    m.report("tree --version", r"\ntree v\d")
    ok("files and packages are still there")
    m.leave("poweroff")
    check_filesystems(boot, data)
    for uuid, (p, was) in before.items():
        if digest(p) != was:
            raise AssertionError(f"the contents of {p['name']!r} were changed after the installation")
    print(f"\n{NAME}: INSTALLS\n")
except (AssertionError, subprocess.SubprocessError, OSError) as e:
    log = machine.serial() if machine else ""
    print(f"\nFAILED {NAME}: {e}\n---- end of serial log ----\n" + "\n".join(log.splitlines()[-60:]))
    if os.environ.get("GITHUB_ACTIONS"):  # shown on the run's page
        tail = "\n".join([str(e)] + log.splitlines()[-25:])
        print(f"::error title=install {NAME}::" + tail.replace("%", "%25").replace("\n", "%0A"))
    if machine and machine.p.poll() is None:
        machine.picture("failed")
        machine.p.kill()
    sys.exit(1)
finally:
    shutil.rmtree(work, ignore_errors=True)
