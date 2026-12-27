"""BAE brings itself up to date, in the real window (Windows).

    python tools/windows/update_itself.py old_folder new.zip broken.zip out_folder project

`old_folder` is an unpacked BAE that was compiled with BAE_UPDATE_RELEASES=http://127.0.0.1:8123/releases
and BAE_UPDATE_KEY, the packages are signed with that key (`cargo xtask sign`), and broken.zip has a
bae.exe that says its version and otherwise ends at once. The releases page is this program.

The box comes up by itself, the new version is downloaded while the project is open, BAE restarts as
the new version with the same project, what the user put into its folder is still there. Then there is
the broken version: the one before is back, with its window, and says why. Takes the keyboard and the
pointer: only for a computer nobody uses. See bae_window.py.
"""

import ctypes as C
import http.server
import os
import re
import shutil
import subprocess
import sys
import threading
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bae_window import U, W, Bae, Results, click, open_project, start, until  # noqa: E402
from press_keys import Panels  # noqa: E402

PORT = 8123
RELEASES = f"http://127.0.0.1:{PORT}/releases"
# Bytes a second, so that there is something to see of the download.
SPEED = 12_000_000


class Page(http.server.BaseHTTPRequestHandler):
    """The releases page. `latest`: the version it names; `packages`: file by name."""

    latest = "0.0.1"
    packages = {}
    asked = []

    def log_message(self, *_):
        pass

    def do_HEAD(self):
        self.asked.append((self.path, dict(self.headers)))
        self.send_response(302)
        self.send_header("Location", f"{RELEASES}/tag/v{self.latest}")
        self.send_header("Content-Length", "0")
        self.end_headers()

    def do_GET(self):
        self.asked.append((self.path, dict(self.headers)))
        file = self.packages.get(self.path.rsplit("/", 1)[-1])
        if not file:
            self.send_error(404)
            return
        size = os.path.getsize(file)
        begin = int((re.match(r"bytes=(\d+)-", self.headers.get("Range", "")) or [0, 0])[1])
        self.send_response(206 if begin else 200)
        if begin:
            self.send_header("Content-Range", f"bytes {begin}-{size - 1}/{size}")
        self.send_header("Content-Length", str(size - begin))
        self.end_headers()
        with open(file, "rb") as package:
            package.seek(begin)
            while part := package.read(SPEED // 10):
                self.wfile.write(part)
                time.sleep(0.1 if size > 1_000_000 else 0)


def publish(package):
    version = re.search(r"-(\d+\.\d+\.\d+)-", os.path.basename(package))[1]
    for file in (package, package + ".sig"):
        Page.packages[os.path.basename(file)] = file
    Page.latest = version
    return version


def version_of(exe):
    said = subprocess.run([exe, "--version"], capture_output=True, text=True, timeout=120).stdout
    return (re.search(r"\d+\.\d+\.\d+", said) or [said])[0]


def program_of(window):
    """The file of the program `window` is of, and its process."""
    pid = W.DWORD()
    U.GetWindowThreadProcessId(window, C.byref(pid))
    kernel = C.WinDLL("kernel32")
    kernel.OpenProcess.restype = C.c_void_p
    handle = kernel.OpenProcess(0x1000, False, pid.value)
    name, length = C.create_unicode_buffer(1024), W.DWORD(1024)
    kernel.QueryFullProcessImageNameW(C.c_void_p(handle), 0, name, C.byref(length))
    kernel.CloseHandle(C.c_void_p(handle))
    return name.value, pid.value


class Running(Bae):
    """A BAE that somebody else started: the window of `exe` that is there now."""

    def __init__(self, exe, old, before):
        self.__dict__.update(old.__dict__)
        self.session, self.exe = None, os.path.normcase(exe)
        self.window = until(lambda: self.found(before), 240, "window of the BAE that starts by itself")

    def found(self, before):
        windows = []

        def each(window, _):
            r = W.RECT()
            U.GetWindowRect(window, C.byref(r))
            if U.IsWindowVisible(window) and r.right - r.left > 500:
                program, pid = program_of(window)
                if os.path.normcase(program) == self.exe and pid != before:
                    windows.append((window, pid))
            return True

        U.EnumWindows(C.WINFUNCTYPE(W.BOOL, W.HWND, W.LPARAM)(each), 0)
        if windows:
            self.pid = windows[0][1]
            return windows[0][0]
        return None


class Box:
    """The box at the lower right, as a screen reader hears it."""

    def __init__(self, bae):
        self.panels = Panels(bae.window)

    def has(self, *texts):
        """Where the first of `texts` is that the window shows."""
        for name, *place in self.panels.read():
            if any(text in name for text in texts):
                return name, place
        return None

    def press(self, text):
        found = until(lambda: self.has(text), 60, f"button “{text}”")
        if found:
            _, (left, top, right, bottom) = found
            click((left + right) // 2, (top + bottom) // 2)
        return found


def main():
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    old, new, broken, out, project = map(os.path.abspath, sys.argv[1:6])
    results = Results()
    folder = os.path.join(out, "BAE 程序")
    shutil.copytree(old, folder)
    mine = os.path.join(folder, "Plug-ins", "Mine", "note.txt")
    os.makedirs(os.path.dirname(mine))
    with open(mine, "w") as file:
        file.write("mine")
    exe = os.path.join(folder, "bae.exe")
    first = version_of(exe)
    threading.Thread(target=http.server.ThreadingHTTPServer(("127.0.0.1", PORT), Page).serve_forever, daemon=True).start()
    second = publish(new)
    print("from", first, "to", second, flush=True)

    bae = start(exe, out)
    results.add(open_project(bae, project) is not False, "a project is open")
    box = Box(bae)
    results.add(until(lambda: box.has(f"BAE {second}"), 150, None), "the box says by itself that there is a new version")
    bae.shot("found")
    box.press("Update")
    results.add(until(lambda: box.has(" MB"), 30, None), "it says how much is downloaded")
    bae.shot("downloading")
    results.add(until(lambda: box.has("Restart and Update"), 240, None), "it is ready")
    bae.shot("ready")
    results.add(version_of(exe) == first, "until then nothing is changed")
    before = bae.process.pid
    box.press("Restart and Update")
    until(lambda: bae.process.poll() is not None, 120, "end of the old BAE")
    bae = Running(exe, bae, before)
    results.add(bae.window is not None, "BAE is there again")
    bae.front()
    results.add(version_of(exe) == second, f"it is {second}")
    box = Box(bae)
    results.add(until(lambda: box.has(f"updated to {second}"), 120, None), "it says that it was updated")
    bae.shot("updated")
    name = os.path.splitext(os.path.basename(project))[0]
    results.add(until(lambda: box.has(name), 120, None), "the project is open again")
    results.add(open(mine).read() == "mine", "what the user put into the folder is there")
    box.press("OK")

    third = publish(broken)
    results.add(until(lambda: box.has(f"BAE {third}"), 200, None), "the next version is found")
    before = bae.pid
    box.press("Update")
    box.press("Restart and Update")
    bae = Running(exe, bae, before)
    results.add(bae.window is not None, "after a version that ends at once BAE is there again")
    bae.front()
    results.add(version_of(exe) == second, f"it is {second} still")
    box = Box(bae)
    results.add(until(lambda: box.has(f"{third} did not start"), 120, None), "it says so")
    bae.shot("went_back")
    asked = {agent for _, head in Page.asked for name, agent in head.items() if name.lower() == "user-agent"}
    results.add(asked == {"BAE-update"}, f"nothing of the user is asked along: {asked}")
    logs = os.path.join(bae.home, "logs", "update.log")
    if os.path.isfile(logs):
        shutil.copy(logs, os.path.join(out, "update.log"))
    subprocess.run(["taskkill", "/F", "/IM", "bae.exe"], capture_output=True)
    print("RESULT failed:", results.failed, flush=True)
    sys.exit(1 if results.failed else 0)


if __name__ == "__main__":
    main()
