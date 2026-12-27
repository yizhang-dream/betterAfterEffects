"""H.265 on a Windows without Microsoft's "HEVC Video Extensions", as somebody has it who just installed BAE.

    python tools/windows/h265.py path/to/bae.exe out_folder [project.aep]

Imports 8- and 10-bit .mp4 and .mov, downloads the decoder where BAE offers it, looks at the pictures, plays, saves,
starts again, exports. Then somebody else opens that project, without the decoder: BAE has to offer it by itself, and
the pictures have to come without the project being opened again. Downloads 82 MB twice. Prints a RESULT line for each.
"""

import base64
import glob
import io
import json
import os
import re
import shutil
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bae_window import HOME_NEW_PROJECT, Bae, Results, click, until, write  # noqa: E402
from press_keys import Panels, press  # noqa: E402

HERE = os.path.dirname(os.path.abspath(__file__))
FIXTURES = os.path.join(HERE, "..", "..", "crates", "bae-media", "tests", "fixtures")
CLIPS = ["hevc-192x128.mp4", "hevc-192x128.mov", "hevc10-192x128.mp4", "hevc10-192x128.mov"]
OFFER = "This computer has no decoder for these files:"
COMPS = """var said = []; for (var i = app.project.numItems; i > 0; i--) { var it = app.project.item(i); if (!(it instanceof FootageItem)) continue;
var c = app.project.items.addComp("of " + it.name, it.width, it.height, 1, it.duration, it.frameRate); c.layers.add(it); said.push(it.name + " " + it.width + "x" + it.height); }
said.sort().join(", ");"""
ITEMS = """var n = []; for (var i = 1; i <= app.project.numItems; i++) { var it = app.project.item(i); if (it instanceof FootageItem) n.push(it.name); } n.sort().join("|");"""


class Person:
    def __init__(self, exe, out, results):
        os.makedirs(out, exist_ok=True)
        self.bae, self.results = Bae(exe, out), results
        until(self.bae.endpoint, 60, "endpoint")
        self.bae.prepared()
        self.bae.front()
        self.panels = Panels(self.bae.window)

    def names(self):
        try:
            return self.panels.once()
        except Exception:  # noqa: BLE001 (busy drawing)
            return []

    def named(self, pattern):
        for name, left, top, right, bottom in self.names():
            if re.search(pattern, name) and right > left:
                return name, (left + right) / 2, (top + bottom) / 2
        return None

    def click(self, pattern, seconds=30):
        found = until(lambda: self.named(pattern), seconds, f"“{pattern}”")
        assert found, pattern
        click(found[1], found[2])

    def script(self, source):
        text = self.bae.tool("script_run", source=source)
        try:
            return json.loads(text)["output"]["result"]
        except (ValueError, KeyError):
            return text

    def pick(self, folder, names):
        """Types into the system's window for files: first the folder, then the names."""
        assert until(self.bae.dialog, 40, "window to choose files"), "no window"
        time.sleep(2)
        write(folder)
        press("Enter")
        time.sleep(2)
        write(" ".join(f'"{n}"' for n in names) if len(names) > 1 else names[0])
        time.sleep(1)
        press("Enter")

    def download(self, background):
        """Clicks the download BAE offers, and waits until it is over."""
        self.bae.shot("offered")
        began = time.time()
        self.click("^Download the Decoder")
        going = until(lambda: self.named("^(Downloading: |Installing)"), 20, None)
        self.results.add(bool(going), f"it says how far it is: {going and going[0]}")
        self.bae.shot("downloading")
        if background and self.named("^Continue in Background"):
            self.click("^Continue in Background")
            time.sleep(1)
            self.results.add(not self.named(re.escape(OFFER)), "in the background it is out of the way")
        done = until(lambda: glob.glob(os.path.join(self.bae.home, "**", "avcodec-62.dll"), recursive=True), 600, "decoder")
        print(f"downloaded and installed after {time.time() - began:.0f} s:", done, flush=True)
        self.results.add(bool(done) and not glob.glob(os.path.join(self.bae.home, "**", "*.part"), recursive=True), "the decoder is installed, nothing is left of the download")

    def picture(self, comp, frame=20):
        from PIL import Image

        answer = self.bae.ask("tools/call", {"name": "render_frame", "arguments": {"comp": comp, "frame": frame, "scale": 1}})
        for part in answer.get("result", {}).get("content", []):
            if part.get("type") == "image":
                return Image.open(io.BytesIO(base64.b64decode(part["data"]))).convert("RGB")
        print("no picture:", json.dumps(answer)[:500])
        return None

    def look(self, when):
        """Every comp's picture against the one ffmpeg makes of that frame."""
        comps = sorted(self.bae.comps())
        self.results.add(len(comps) == len(CLIPS), f"{when}: {len(comps)} comps")
        for comp in comps:
            picture = self.picture(comp)
            off = apart(picture)
            if picture is not None and (off is None or off >= 6):
                picture.save(os.path.join(self.bae.out, f"{when.replace(' ', '_')}{comp.replace('/', '_')}.png"))
            self.results.add(off is not None and off < 6, f"{when}: {comp} is {off} of 255 from the picture ffmpeg makes")

    def close(self):
        import ctypes

        ctypes.windll.user32.PostMessageW(self.bae.window, 0x10, 0, 0)
        for _ in range(60):
            if self.bae.process.poll() is not None:
                return
            time.sleep(0.5)
        self.bae.process.kill()


def apart(picture):
    from PIL import Image, ImageChops, ImageStat

    if picture is None:
        return None
    wanted = Image.open(os.path.join(HERE, "h265_frame20.png")).convert("RGB")
    if picture.size != wanted.size:
        return 999
    return round(sum(ImageStat.Stat(ImageChops.difference(picture, wanted)).mean) / 3, 2)


def render(exe, home, project, comp, to):
    done = subprocess.run([exe, "render", project, "--comp", comp, "--frame", "20", "-o", to, "--json"], capture_output=True, text=True,
                          encoding="utf-8", env={**os.environ, "BAE_HOME": home}, timeout=300)
    try:
        said = json.loads(done.stdout)
    except ValueError:
        said = {"error": (done.stdout + done.stderr)[-600:]}
    return done.returncode, said


def main():
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    from PIL import Image

    exe, out = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2])
    clips = os.path.join(out, "clips")
    os.makedirs(clips, exist_ok=True)
    for name in CLIPS:
        shutil.copy(os.path.join(FIXTURES, name), clips)
    project = os.path.join(clips, "Film.bae")
    results = Results()

    # Somebody imports H.265.
    me = Person(exe, os.path.join(out, "import"), results)
    click(*me.bae.at_points(HOME_NEW_PROJECT))
    time.sleep(6)
    press("Ctrl+I")
    me.pick(clips, CLIPS)
    offered = until(lambda: me.named(re.escape(OFFER)), 60, "offer of the decoder")
    listed = {n for n, *_ in me.names() for c in CLIPS if n == f"• {c}"}
    results.add(bool(offered) and len(listed) == len(CLIPS), f"it names the files: {sorted(listed)}")
    me.download(background=False)
    got = until(lambda: me.script(ITEMS) == "|".join(sorted(CLIPS)), 60, None)
    results.add(bool(got), f"all four are imported then: {me.script(ITEMS)}")
    print("comps:", me.script(COMPS))
    me.look("after the import")
    me.script('for (var i = 1; i <= app.project.numItems; i++) if (app.project.item(i) instanceof CompItem) { app.project.item(i).openInViewer(); app.project.item(i).time = 0; break; } "open";')
    time.sleep(5)
    me.bae.shot("in the viewer")
    now = lambda: json.loads(me.bae.tool("selection_get"))["time_seconds"]
    was = now()
    press("Space")
    time.sleep(6)
    press("Space")
    time.sleep(3)
    results.add(now() != was, f"it plays: from {was} to {now()} s")
    press("Ctrl+Shift+S")
    # (All at once: this window keeps the folder in the name.)
    assert until(me.bae.dialog, 40, "window to save in"), "no window"
    time.sleep(2)
    write(project)
    time.sleep(1)
    press("Enter")
    until(lambda: os.path.exists(project), 40, "saved project")
    time.sleep(3)
    home = me.bae.home
    me.close()

    # Exported, and what an export says where the decoder is missing.
    code, said = render(exe, home, project, "of hevc10-192x128.mov", os.path.join(out, "exported.png"))
    off = apart(Image.open(os.path.join(out, "exported.png")).convert("RGB")) if code == 0 else None
    results.add(code == 0 and off is not None and off < 6, f"exported: exit code {code}, {off} of 255 from ffmpeg's picture")
    code, said = render(exe, os.path.join(out, "bare"), project, "of hevc10-192x128.mov", os.path.join(out, "without.png"))
    results.add(code == 2 and "decoder" in json.dumps(said), f"without the decoder the export says so: exit code {code}, {json.dumps(said.get('failed_footage', said))[:300]}")

    # The project opened again.
    os.rename(home, os.path.join(out, "kept"))
    me = Person.__new__(Person)
    me.results, me.bae = results, Bae(exe, os.path.join(out, "import"), keep=os.path.join(out, "kept"))
    until(me.bae.endpoint, 60, "endpoint")
    me.bae.prepared()
    me.bae.front()
    me.panels = Panels(me.bae.window)
    press("Ctrl+O")
    me.pick(clips, ["Film.bae"])
    until(me.bae.comps, 60, "comp")
    time.sleep(8)
    results.add(not me.named(re.escape(OFFER)), "opened again: nothing is asked")
    me.look("opened again")
    me.close()

    # Somebody else gets the project and has no decoder.
    you = Person(exe, os.path.join(out, "open"), results)
    press("Ctrl+O")
    you.pick(clips, ["Film.bae"])
    until(you.bae.comps, 60, "comp")
    offered = until(lambda: you.named(re.escape(OFFER)), 60, "offer of the decoder for a project")
    results.add(bool(offered), "a project with H.265 opened without the decoder: it is offered by itself")
    before = [apart(you.picture(c)) for c in sorted(you.bae.comps())]
    print("the pictures without it are so far from ffmpeg's:", before)
    you.download(background=True)
    until(lambda: apart(you.picture(sorted(you.bae.comps())[0])) < 6, 60, None)
    you.look("without opening the project again")
    time.sleep(10)
    you.bae.shot("pictures there")
    results.end(you.bae)


if __name__ == "__main__":
    main()
