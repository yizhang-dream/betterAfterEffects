"""BAE brings itself up to date on a Mac: the real app, in /Applications, opened as the Finder does.

    python3 tools/mac/update_itself.py old/BAE.app new.dmg broken.dmg out_folder project

For the packages and how the old BAE has to be compiled see tools/windows/releases_page.py; the BAE in
broken.dmg says its version and otherwise ends at once. With “without asking” on in Preferences the new
version is downloaded by itself, put in place when BAE is closed, and there when it is opened again,
with a signature that holds. Then comes the broken one: it is opened, ends, and the next time the
version before is back. At the end BAE is told to quit with something unsaved, and stays. Puts a BAE into /Applications and opens windows: only for a computer nobody
uses. Ends with 1 where something is not as it should be.
"""

import glob
import json
import os
import re
import shutil
import subprocess
import sys
import time
import urllib.request

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "windows"))
from releases_page import Page, publish, serve  # noqa: E402

APP = "/Applications/BAE.app"
PROGRAM = APP + "/Contents/MacOS/bae"
# (Not the helper for plug-ins, whose name begins like it.)
ITSELF = f"^{PROGRAM}( |$)"
STATE = "/Applications/.BAE-update/state.json"


def until(there, seconds):
    end = time.time() + seconds
    while time.time() < end:
        found = there()
        if found:
            return found
        time.sleep(0.5)
    return None


def running():
    return subprocess.run(["pgrep", "-f", ITSELF], capture_output=True, text=True).stdout.split()


def phase():
    try:
        with open(STATE) as file:
            return json.load(file)["phase"]
    except (OSError, ValueError):
        return None


def version():
    said = subprocess.run([PROGRAM, "--version"], capture_output=True, text=True, timeout=120).stdout
    return (re.search(r"\d+\.\d+\.\d+", said) or [said])[0]


class Test:
    def __init__(self, out):
        self.out, self.failed, self.shots = out, 0, 0
        self.home = os.path.join(out, "home")
        os.makedirs(os.path.join(self.home, "config"))
        settings = {"updates.install_automatically": True, "startup_repair.enable_home_screen": False}
        with open(os.path.join(self.home, "config", "preferences.json"), "w") as file:
            json.dump({"kind": "bae-preferences", "version": 1, "data": settings}, file)

    def add(self, good, text):
        self.failed += not good
        print("RESULT", "ok " if good else "BAD", text, flush=True)

    def shot(self, name):
        self.shots += 1
        subprocess.run(["screencapture", "-x", os.path.join(self.out, f"{self.shots:02}_{name}.png")])

    def open(self, *files):
        given = ["--env", f"BAE_HOME={self.home}", "-a", APP]
        done = subprocess.run(["open", *given, *files], capture_output=True, text=True)
        self.add(done.returncode == 0, f"macOS opens it {done.stderr.strip()}")

    def ask_to_quit(self):
        """As the Dock's Quit does, or logging out."""
        end = f"$.NSRunningApplication.runningApplicationWithProcessIdentifier({running()[0]}).terminate"
        subprocess.run(["osascript", "-l", "JavaScript", "-e", 'ObjC.import("AppKit"); ' + end], check=True)

    def close(self):
        self.ask_to_quit()
        self.add(until(lambda: not running(), 60), "it is closed")

    def change(self):
        """Changes the open project."""
        [file] = glob.glob(os.path.join(self.home, "**", "mcp-endpoint.json"), recursive=True)
        with open(file) as text:
            at = json.load(text)
        session = {}

        def ask(method, params, **number):
            body = json.dumps({"jsonrpc": "2.0", "method": method, "params": params, **number}).encode()
            head = {"Authorization": "Bearer " + at["token"], "Content-Type": "application/json", **session}
            head["Accept"] = "application/json, text/event-stream"
            with urllib.request.urlopen(urllib.request.Request(at["url"], body, head), timeout=60) as answer:
                if answer.headers.get("Mcp-Session-Id"):
                    session["Mcp-Session-Id"] = answer.headers["Mcp-Session-Id"]
                return answer.read().decode()

        about = {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}}
        ask("initialize", about, id=1)
        ask("notifications/initialized", {})
        script = {"source": 'app.project.items.addComp("NEW", 100, 100, 1, 1, 25).name'}
        said = ask("tools/call", {"name": "script_run", "arguments": script}, id=2)
        self.add("NEW" in said, f"the project is changed {said[:200]}")

    def good(self, name, wanted):
        held = subprocess.run(["codesign", "--verify", "--deep", "--strict", APP], capture_output=True, text=True)
        self.add(held.returncode == 0, f"{name}: the signature holds {held.stderr.strip()}")
        self.add(version() == wanted, f"{name}: it is {wanted}")


def main():
    old, new, broken, out, project = map(os.path.abspath, sys.argv[1:6])
    os.makedirs(out)
    test = Test(out)
    assert not os.path.exists(APP), "there is a BAE already: this is not a computer for tests"
    subprocess.run(["ditto", old, APP], check=True)
    first = version()
    serve()
    second = publish(new)
    print("from", first, "to", second, flush=True)
    test.open(project)
    test.add(until(running, 60), "it runs")
    test.add(until(lambda: phase() == "ready", 300), "the new version is downloaded and waits")
    test.shot("ready")
    test.good("while it runs", first)
    test.close()
    test.add(until(lambda: phase() == "trying", 60), "it is put in place when BAE is closed")
    test.good("closed", second)
    test.open(project)
    test.add(until(lambda: phase() not in ("trying", "swapping"), 180), "opened again it works")
    time.sleep(5)
    test.shot("updated")

    third = publish(broken)
    test.add(until(lambda: phase() == "ready", 300), "the next version waits")
    test.close()
    test.add(until(lambda: phase() == "trying" and version() == third, 60), "it is put in place")
    test.open(project)
    until(lambda: not running(), 30)
    time.sleep(1)
    test.open(project)
    test.add(until(lambda: phase() not in ("trying", "swapping", "returning") and running(), 180), "after one that ends at once BAE is back")
    time.sleep(8)
    test.good("gone back", second)
    test.shot("went_back")
    agents = {value for _, head in Page.asked for name, value in head.items() if name.lower() == "user-agent"}
    test.add(agents == {"BAE-update"}, f"nothing of the user is asked along: {agents}")
    test.change()
    time.sleep(2)
    test.ask_to_quit()
    time.sleep(8)
    test.shot("unsaved")
    test.add(running(), "with unsaved changes it asks first")
    subprocess.run(["pkill", "-9", "-f", ITSELF])
    log = os.path.join(test.home, "logs", "update.log")
    test.add(os.path.isfile(log), "there is a log")
    if os.path.isfile(log):
        shutil.copy(log, out)
        said = open(log).read()
        print(said)
        test.add(f"{second} becomes {third}" in said and f"back to {second}" in said, "BAE's log says what was done")
    print("RESULT failed:", test.failed, flush=True)
    sys.exit(1 if test.failed else 0)


if __name__ == "__main__":
    main()
