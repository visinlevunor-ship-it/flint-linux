#!/usr/bin/env python3
"""Join real access points (hostapd on the kernel's simulated radios) from Flint in QEMU.

  LINUX=build/linux tests/qemu/wifi.py [NAME...]

Runs on a Linux host after image/fetch-kernel.sh and the builds, with hostapd installed: it
goes into the test image together with its libraries. Without names, every network below is
tried. ACCEL and SLOW are as in session.py.
"""
import glob, os, re, select, shutil, subprocess, sys, tempfile, time

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
LINUX = os.environ.get("LINUX", os.path.join(ROOT, "build", "linux"))
MKIMAGE = os.path.join(ROOT, "target", "release", "flint-mkimage")
SLOW = float(os.environ.get("SLOW", "1"))

SAE = "wpa_key_mgmt=SAE\nieee80211w=2\nsae_password=secret-password\n"
PSK = "wpa_passphrase=secret-password\n"
# Enterprise: hostapd is the login server as well.
EAP = "ieee8021x=1\neap_server=1\neap_user_file=/opt/ap/{users}\nca_cert=/opt/ap/{cert}.pem\nserver_cert=/opt/ap/{cert}.pem\nprivate_key=/opt/ap/{cert}.key\n"
def eap(users, cert="rsa", mgmt="WPA-EAP\nieee80211w=1"):
    return f"wpa_key_mgmt={mgmt}\n" + EAP.format(users=users, cert=cert)
USERS = {
    "peap.users": '* PEAP\n"ann" MSCHAPV2 "secret-password" [2]\n"ann@school.org" MSCHAPV2 "secret-password" [2]\n',
    "ttls.users": '* TTLS\n"ann" TTLS-MSCHAPV2 "secret-password" [2]\n',
    "pap.users": '* TTLS\n"ann" TTLS-PAP "secret-password" [2]\n',
}
ANN = "--user ann secret-password"
# name: hostapd settings, password, what `net wifi connect` must say
OK = "Connected, getting an address"
NETWORKS = {
    "wpa2": ("wpa_key_mgmt=WPA-PSK\n" + PSK, "secret-password", OK),
    "wpa2-wrong": ("wpa_key_mgmt=WPA-PSK\n" + PSK, "other-password", "wrong password"),
    "wpa2-pmf": ("wpa_key_mgmt=WPA-PSK\nieee80211w=2\n" + PSK, "secret-password", OK),
    "wpa2-sha256": ("wpa_key_mgmt=WPA-PSK-SHA256\nieee80211w=2\n" + PSK, "secret-password", OK),
    "wpa2-wpa3": ("wpa_key_mgmt=WPA-PSK SAE\nieee80211w=1\nsae_password=secret-password\n" + PSK, "secret-password", OK),
    "wpa3-h2e": (SAE + "sae_pwe=1\nwpa_group_rekey=6\n", "secret-password", OK),
    "wpa3-old": (SAE + "sae_pwe=0\n", "secret-password", OK),
    "wpa3-busy": (SAE + "sae_pwe=2\nsae_anti_clogging_threshold=0\n", "secret-password", OK),
    "wpa3-busy-old": (SAE + "sae_pwe=0\nsae_anti_clogging_threshold=0\n", "secret-password", OK),
    "wpa3-wrong": (SAE + "sae_pwe=2\n", "other-password", "wrong password"),
    "peap": (eap("peap.users"), ANN, OK),
    "peap-hidden-name": (eap("peap.users"), "--user ann@school.org secret-password", OK),
    "peap-ecdsa": (eap("peap.users", "ec"), ANN, OK),
    "peap-wpa3": (eap("peap.users", mgmt="WPA-EAP-SHA256\nieee80211w=2"), ANN, OK),
    "peap-long": (eap("peap.users") + "fragment_size=300\n", ANN, OK),
    "peap-wrong": (eap("peap.users"), "--user ann other-password", "wrong user name or password"),
    "peap-nobody": (eap("peap.users"), "--user bob secret-password", "wrong user name or password"),
    "ttls": (eap("ttls.users"), ANN, OK),
    "ttls-wrong": (eap("ttls.users"), "--user ann other-password", "wrong user name or password"),
    "ttls-pap": (eap("pap.users"), ANN + " --pap", OK),
    "ttls-pap-wrong": (eap("pap.users"), "--user ann other-password --pap", "wrong user name or password"),
}


def build(work):
    """The base image with hostapd in /opt/ap, and the modules for simulated radios."""
    ap = os.path.join(work, "overlay", "opt", "ap")
    os.makedirs(ap)
    hostapd = shutil.which("hostapd", path=os.environ["PATH"] + ":/usr/sbin")
    for line in subprocess.check_output(["ldd", hostapd], text=True).splitlines():
        lib = re.search(r"(/\S+) \(", line)
        if lib:
            shutil.copy(lib[1], ap)
    shutil.copy(hostapd, ap)
    # OpenSSL has the old ciphers of MS-CHAPv2 in a module of its own.
    modules = re.search(r'"(.*)"', subprocess.check_output(["openssl", "version", "-m"], text=True))[1]
    shutil.copy(os.path.join(modules, "legacy.so"), ap)
    open(os.path.join(ap, "openssl.cnf"), "w").close()
    for name, (conf, _, _) in NETWORKS.items():
        with open(os.path.join(ap, name + ".conf"), "w") as f:
            f.write(f"interface=wlan1\ndriver=nl80211\nssid={name}\nhw_mode=g\nchannel=1\nwpa=2\nrsn_pairwise=CCMP\n{conf}")
    for name, text in USERS.items():
        with open(os.path.join(ap, name), "w") as f:
            f.write(text)
    for name, kind in ("rsa", ["rsa:2048"]), ("ec", ["ec", "-pkeyopt", "ec_paramgen_curve:prime256v1"]):
        subprocess.check_call(["openssl", "req", "-x509", "-newkey", *kind, "-nodes", "-days", "3650", "-subj", f"/CN={name}.example.org",
                               "-keyout", os.path.join(ap, name + ".key"), "-out", os.path.join(ap, name + ".pem")], stderr=subprocess.DEVNULL)
    # The same network name as "peap", but somebody else's login server
    with open(os.path.join(ap, "impostor.conf"), "w") as f:
        f.write(open(os.path.join(ap, "peap.conf")).read().replace("/rsa.", "/ec."))
    base, early = os.path.join(work, "base.img"), os.path.join(work, "early.img")
    subprocess.check_call([os.path.join(ROOT, "image", "build-initramfs.sh"), base], env={**os.environ, "OVERLAY": os.path.join(work, "overlay")})
    paths = ["drivers/net/wireless/virtual/mac80211_hwsim", "crypto/", "lib/crypto/", "arch/x86/crypto/", "net/packet/"]
    conf = os.path.join(work, "drivers.conf")
    with open(conf, "w") as f:
        f.writelines(f"module {p}\nearly {p}\n" for p in paths)
    subprocess.check_call([MKIMAGE, "drivers", conf, f"{LINUX}/kernel", f"{LINUX}/firmware/lib/firmware", early, os.path.join(work, "tree")])
    out = os.path.join(work, "initrd")
    with open(out, "wb") as o:
        for p in (base, early):
            with open(p, "rb") as f:
                shutil.copyfileobj(f, o)
    return out


class Machine:
    def __init__(self, initrd):
        cmd = ["qemu-system-x86_64", "-m", "768M", "-kernel", glob.glob(f"{LINUX}/kernel/boot/vmlinuz-*")[0], "-initrd", initrd,
               "-append", "console=ttyS0 panic=-1 quiet", "-nic", "none", "-nographic", "-no-reboot"] + os.environ.get("ACCEL", "").split()
        self.p = subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        self.text = self.raw = ""
        self.at = 0

    def expect(self, pattern, timeout=30):
        end = time.time() + timeout * SLOW
        while time.time() < end:
            m = re.compile(pattern).search(self.text, self.at)
            if m:
                self.at = m.end()
                return m[0]
            if select.select([self.p.stdout], [], [], 0.2)[0]:
                data = os.read(self.p.stdout.fileno(), 65536)
                if not data:
                    raise AssertionError(f"QEMU ended while waiting for {pattern!r}")
                self.raw += data.decode("utf-8", "replace").replace("\r", "")
                # Colours aside; a sequence can come in two pieces.
                done = re.search(r"(\x1b(\[[0-9;]*)?)?\Z", self.raw).start()
                self.text += re.sub(r"\x1b\[[0-9;]*m", "", self.raw[:done])
                self.raw = self.raw[done:]
        raise AssertionError(f"no {pattern!r}")

    def run(self, command, pattern, timeout=30):
        time.sleep(0.15)
        self.p.stdin.write(command.encode() + b"\n")
        self.p.stdin.flush()
        return self.expect(pattern, timeout)


def start_ap(m, conf):
    m.run("export OPENSSL_MODULES=/opt/ap OPENSSL_CONF=/opt/ap/openssl.cnf; echo env-$?-end", r"env-0-end")
    m.run(f"AP=/opt/ap; $AP/ld-linux-x86-64.so.2 --library-path $AP $AP/hostapd -B -P /run/ap.pid $AP/{conf}.conf; echo ap-$?-end", r"ap-\d+-end")
    if not m.text[:m.at].endswith("ap-0-end"):
        m.run(f"$AP/ld-linux-x86-64.so.2 --library-path $AP $AP/hostapd -dd $AP/{conf}.conf | grep -iE 'ssl|tls|eap|cert' | tail -n 15; echo why-$?-end", r"why-\d+-end")
        raise AssertionError("hostapd did not start")


def try_network(m, name):
    _, password, want = NETWORKS[name]
    start_ap(m, name)
    got = m.run(f"net wifi connect {name} {password}", rf"{OK}|\nnet: [^\n]*\n", 60)
    if want not in got:
        raise AssertionError(f"expected {want!r}, got {got!r}")
    if want == OK:
        m.p.stdin.write(b"\x03")
        # The access point can read what we send: the keys are right.
        m.run("i=0; while [ $i -lt 20 ] && [ $(cat /sys/class/net/wlan1/statistics/rx_packets) = 0 ]; do sleep 1; i=$((i+1)); done; "
              "echo rx-$(cat /sys/class/net/wlan1/statistics/rx_packets)-end", r"rx-[1-9]\d*-end", 40)
        if "group_rekey" in NETWORKS[name][0]:
            time.sleep(15 * SLOW)  # two rekeys
            m.run("echo now-$(net | grep -c 'network  " + name + "')-end", r"now-1-end")
        if name == "peap":
            m.run("kill $(cat /run/ap.pid); sleep 3; echo gone-$?-end", r"gone-0-end")
            start_ap(m, "impostor")
            ROUND.append(1); time.sleep(len(ROUND) % 7 * 0.5)
            got = m.run(f"net wifi connect {name}", rf"{OK}|\nnet: [^\n]*\n", 60)
            if "not the one from last time" not in got:
                raise AssertionError(f"an impostor was not noticed: {got!r}")
    m.run("kill $(cat /run/ap.pid); net wifi forget " + name + "; echo off-$?-end", r"off-\d-end")
    time.sleep(3)


ROUND = []
names = ["peap"] * 20
work = tempfile.mkdtemp(prefix="flint-wifi-")
failed = []
try:
    m = Machine(build(work))
    m.expect("login: ", 120)
    m.run("root", "Password: ")
    m.run("flint", r"root@flint:~# ")
    m.run("modload mac80211_hwsim radios=2; echo sim-$(ls /sys/class/net | grep -c wlan)-end", r"sim-2-end")
    m.run("netd & sleep 3; echo up-end", r"\nup-end")
    for name in names:
        start = m.at
        try:
            try_network(m, name)
            print(f"ok   {name}", flush=True)
        except AssertionError as e:
            failed.append(name)
            # What was typed comes back once per key.
            m.p.stdin.write(b"\x03"); time.sleep(0.5)
            try: m.run("cat /run/net/status/wlan0 /run/net/wifi-want; ps | grep net; echo seen-$?-end", r"seen-\d-end")
            except AssertionError: pass
            log = re.sub(r"[^\n]*\x1b\[J", "", m.text[start:])[-6000:]
            log = log[log.rfind("net wifi connect"):]
            print(f"FAIL {name}: {e}\n{log}\n", flush=True)
            if os.environ.get("GITHUB_ACTIONS"):
                print(f"::error title=wifi {name}::" + f"{e}\n{log[-5000:]}".replace("%", "%25").replace("\n", "%0A"))
            m.p.stdin.write(b"\x03")
            m.run("kill $(cat /run/ap.pid); net wifi forget " + name + "; echo off-$?-end", r"off-\d-end")
            time.sleep(3)
    m.p.stdin.write(b"poweroff\n")
    m.p.stdin.flush()
    m.p.wait(60 * SLOW)
finally:
    m_p = globals().get("m")
    if m_p and m_p.p.poll() is None:
        m_p.p.kill()
    shutil.rmtree(work, ignore_errors=True)
sys.exit(f"{len(failed)} of {len(names)} networks failed: {' '.join(failed)}" if failed else 0)
