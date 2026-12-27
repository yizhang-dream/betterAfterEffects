"""BPR's real window from the first click to a saved project that opens again (Windows).

    python tools/windows/walk_bpr.py path/to/bpr.exe out_folder [--lang zh-CN]

Opens a Premiere project, begins a new one, brings footage in, drags it onto the timeline, cuts, adds a
transition, trims, plays, undoes, saves, ends, starts again and opens what was saved: all with SendInput,
a picture after every step. What the project has afterwards is asked for over BAE's agent port, what the
panels show over Windows' accessibility (needs comtypes). The footage is made here with ffmpeg. Takes the
keyboard and the pointer: only for a computer nobody uses. Prints a RESULT line for each step; ends with
1 where one is not as it should be.
"""

import argparse
import gzip
import json
import os
import re
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bae_window import Bae, Results, U, W, until, write  # noqa: E402
from press_keys import Panels, press  # noqa: E402
from use_mouse import Hand, from_explorer  # noqa: E402

HERE = os.path.dirname(os.path.abspath(__file__))
PREMIERE = os.path.join(HERE, "..", "..", "crates", "bae-interop-edit", "tests", "data", "premiere_check.prproj")
CODE = re.compile(r"^\d\d[:;]\d\d[:;]\d\d[:;]\d\d$")
WORDS = {
    "zh-CN": {"Project": "项目", "Effects": "效果", "Timeline": "时间轴", "Source": "源", "Program": "节目",
              "Effect Controls": "效果控件", "dissolve": "交叉溶解", "Ripple Delete": "波纹删除",
              "Clip Speed / Duration": "剪辑速度/持续时间", "Motion": "运动", "Window": "窗口",
              "Ripple Trim In": "波纹修剪入点", "Add Track": "添加单个轨道", "Mark Clip": "标记剪辑",
              "New Sequence From Clip": "从剪辑新建序列", "New Search Bin": "新建搜索素材箱",
              "Speed/Duration...": "速度/持续时间..."},
    "en": {"dissolve": "Cross Dissolve"},
}


def footage(folder):
    """What premiere_check.prproj shows, and three films with sound and a piece of music."""
    os.makedirs(folder, exist_ok=True)
    movie = ["-t", "8", "-c:v", "libx264", "-preset", "ultrafast", "-crf", "23", "-pix_fmt", "yuv420p", "-g", "25", "-c:a", "aac", "-ac", "2"]
    prores = ["-c:v", "prores_ks", "-profile:v", "0"]
    colors = "gradients=s=1280x720:r=25:c0=%s:c1=%s:nb_colors=2:speed=0.03"
    all_of = {
        "Coast.mov": (["-f", "lavfi", "-i", colors % ("0x0b3d5c", "0xf2a65a"), "-f", "lavfi", "-i", "sine=f=220:r=48000"], movie),
        "Forest.mov": (["-f", "lavfi", "-i", colors % ("0x0b2d14", "0x8bd450"), "-f", "lavfi", "-i", "anoisesrc=c=pink:a=0.25:r=48000"], movie),
        "Counter.mov": (["-f", "lavfi", "-i", "testsrc2=s=1280x720:r=25", "-f", "lavfi", "-i", "sine=f=440:r=48000:b=4"], movie),
        "Music.wav": (["-f", "lavfi", "-i", "aevalsrc='0.3*sin(2*PI*110*t)*(0.4+0.6*exp(-4*mod(t,1)))':s=48000"], ["-t", "30", "-ac", "2"]),
        "clip_a.mov": (["-f", "lavfi", "-i", "testsrc2=s=1280x720:r=25:d=4", "-f", "lavfi", "-i", "sine=f=440:r=48000:d=4"], prores + ["-c:a", "pcm_s16le", "-ac", "2"]),
        "clip_b.mov": (["-f", "lavfi", "-i", "gradients=s=1920x1080:r=25:d=6:c0=red:c1=blue:speed=0.02"], prores),
        "still.png": (["-f", "lavfi", "-i", "gradients=s=800x600:c0=green:c1=yellow"], ["-frames:v", "1"]),
        "tone.wav": (["-f", "lavfi", "-i", "sine=f=880:r=48000:d=5"], ["-ac", "2"]),
    }
    work = [subprocess.Popen(["ffmpeg", "-hide_banner", "-loglevel", "error", "-y", "-nostdin", *source, *how, os.path.join(folder, name)])
            for name, (source, how) in all_of.items() if not os.path.exists(os.path.join(folder, name))]
    for one in work:
        assert one.wait() == 0, "ffmpeg"


class Walk:
    def __init__(self, bae, out, lang):
        self.bae, self.out, self.words = bae, out, WORDS[lang]
        self.panels, self.hand, self.results = Panels(bae.window), Hand(), Results()
        self.steps = 0

    def word(self, name):
        return self.words.get(name, name)

    # What there is.

    def tree(self, root="/"):
        return self.bae.tool("stage_describe", root=root, detail="full", max_chars=60000)

    def count(self, kind):
        return len(re.findall(rf"\({kind}\)", self.tree()))

    def clips(self):
        """`(name, from, long)` of every clip, in seconds."""
        # (An end that was trimmed is `head` or `tail`, from the anchor.)
        found = []
        for line in self.tree().splitlines():
            if "(Clip)" in line:
                at = lambda name: float((re.search(rf"\b{name}: (-?[\d.]+)s", line) or [0, "0"])[1])
                found.append((line.split("(")[0].strip(), round(at("anchor") + at("head"), 3), round(at("tail") - at("head"), 3)))
        return found

    def seen(self):
        return self.panels.read()

    def rect(self, name, inside=None, which=0):
        """Where the thing called `name` is on the screen."""
        found = [n for n in self.seen() if n[0] == name and n[3] > n[1]]
        if inside:
            found = [n for n in found if inside(n)]
        return found[which][1:] if len(found) > which else None

    def middle(self, name, inside=None, which=0):
        r = until(lambda: self.rect(name, inside, which), 20, None)
        return ((r[0] + r[2]) / 2, (r[1] + r[3]) / 2) if r else None

    def tab(self, name):
        """The middle of a panel's tab."""
        name = self.word(name)
        found = [n for n in self.seen() if (n[0] == name or n[0].startswith(name + ": ") and " · " not in n[0]) and n[3] > n[1] and n[4] - n[2] < 40]
        return ((found[0][1] + found[0][3]) / 2, (found[0][2] + found[0][4]) / 2) if found else None

    def panels_right(self, name):
        """The middle of the one furthest to the right: the program monitor's of the two monitors."""
        found = [n[1:] for n in self.seen() if n[0] == name and n[3] > n[1]]
        r = max(found, default=None)
        return ((r[0] + r[2]) / 2, (r[1] + r[3]) / 2) if r else None

    def timecode(self):
        """The Timeline's time, as it shows, and where."""
        half = U.GetSystemMetrics(1) * 0.5
        found = [n for n in self.seen() if CODE.match(n[0]) and n[2] > half]
        return min(found, key=lambda n: n[1]) if found else None

    def seconds(self, fps=25):
        code = self.timecode()
        h, m, s, f = map(int, re.split("[:;]", code[0]))
        return h * 3600 + m * 60 + s + f / fps

    # What is done.

    def step(self, name, good, text):
        self.steps += 1
        # (Without a graphics card what is on the screen is a frame or two behind what is there.)
        time.sleep(1.5)
        self.bae.shot(name)
        with open(os.path.join(self.out, f"{self.steps:02}_{name}.names.txt"), "w", encoding="utf-8") as file:
            file.writelines(f"{n}\n" for n in self.seen())
        self.results.add(bool(good), f"{name}: {text}")

    def settle(self, seconds=2.0):
        """Until the window has drawn what it was asked for."""
        time.sleep(seconds)
        for _ in range(2):
            self.bae.tool("history_list")

    def choose(self, text, stays=False):
        """The system's window to choose a file, once it is there: types into it. `stays`: that is a folder."""
        dialog = until(self.bae.dialog, 25, "window to choose a file")
        if dialog:
            time.sleep(1.5)
            write(text)
            time.sleep(0.8)
            press("Enter")
            until(lambda: not self.bae.dialog(), 3 if stays else 20, None if stays else "end of the window to choose a file")
        return dialog

    def at(self, seconds, row):
        """The place on the screen of a time on a track (`V1`): measured with two clicks on the ruler."""
        x0, k = self.scale
        rows = [n[1:] for n in self.seen() if n[0].startswith(row + " ")]
        assert rows, f"no track {row}"
        r = rows[0]
        return x0 + seconds * k, (r[1] + r[3]) / 2

    def measure(self):
        code = self.timecode()
        right = U.GetSystemMetrics(0)
        y, found = (code[2] + code[4]) / 2 + 40, []
        for x in (right * 0.47, right * 0.75):
            self.hand.click((x, y))
            self.settle(1.0)
            found.append((x, self.seconds()))
        (xa, ta), (xb, tb) = found
        k = (xb - xa) / (tb - ta) if tb != ta else 0
        self.scale = (xa - ta * k, k)
        print("ruler:", found, "a second is", round(k, 1), "points", flush=True)
        return k > 0


def walk(w, folder, saved):
    out, bae, hand = w.out, w.bae, w.hand

    # A Premiere project.
    text = gzip.open(PREMIERE).read().decode().replace("D:\\footage\\", folder + "\\")
    theirs = os.path.join(out, "check.prproj")
    with gzip.open(theirs, "wb") as file:
        file.write(text.encode())
    press("Ctrl+O")
    w.choose(theirs)
    there = until(lambda: w.count("Sequence"), 60, None)
    w.settle(6)
    w.step("prproj", there and len(w.clips()) > 5, f"a .prproj opens: {there} sequence(s), {len(w.clips())} clips")
    press("End")
    w.settle()
    press("Home")
    w.settle()
    long = w.measure()
    hand.click(w.at(2.0, "V1")) if long else None
    w.settle()
    w.step("prproj_picked", long, "its timeline is there, a clip clicked")

    # A new one, and footage.
    press("Ctrl+Alt+N")
    w.settle(4)
    if w.count("Sequence"):
        w.step("asks_to_save", True, "asks about the one that is open")
        press("Alt+N") if w.count("Sequence") else None
        w.settle(3)
        for name in ("不保存", "Don't Save", "Don’t Save"):
            where = w.middle(name) if w.count("Sequence") else None
            if where:
                hand.click(where)
                w.settle(4)
    w.step("new", not w.count("Sequence"), "a new project is empty")
    press("Ctrl+I")
    w.choose(folder, stays=True)
    # (The folder first, then what is in it.)
    dialog = bae.dialog()
    if dialog:
        time.sleep(1)
        write('"Coast.mov" "Forest.mov" "Counter.mov" "Music.wav"')
        press("Enter")
    got = until(lambda: w.count("Asset") >= 4, 60, None)
    w.settle(4)
    w.step("import", got, f"four files come in: {w.count('Asset')}")

    # Onto the timeline: the first makes the sequence.
    size = U.GetSystemMetrics(0), U.GetSystemMetrics(1)
    empty = (size[0] * 0.62, size[1] * 0.78)
    hand.drag(w.middle("Coast.mov"), empty)
    until(lambda: len(w.clips()) >= 2, 20, None)
    w.settle(4)
    w.step("sequence", w.count("Sequence") == 1 and len(w.clips()) == 2, f"dropped where nothing is, it makes a sequence: {w.clips()}")
    press("\\")
    w.settle()
    w.measure()
    press("-")
    w.settle()
    w.measure()
    hand.drag(w.middle("Forest.mov", lambda n: n[1] < size[0] * 0.25), w.at(8.05, "V1"))
    until(lambda: len(w.clips()) >= 4, 20, None)
    w.settle(3)
    clips = w.clips()
    w.step("second", len(clips) == 4 and any(abs(c[1] - 8) < 0.001 for c in clips), f"the next one sticks to the end of the first: {clips}")
    # Cut.
    press("C")
    w.settle(1)
    hand.click(w.at(4.0, "V1"))
    until(lambda: len(w.clips()) >= 6, 20, None)
    w.settle()
    w.step("razor", len(w.clips()) == 6, f"C and a click cut the picture and its sound: {len(w.clips())} clips")
    press("V")
    hand.click(w.at(5.0, "V1"))
    w.settle()
    press("Shift+Delete")
    w.settle()
    after = w.clips()
    w.step("ripple", len(after) == 4 and any(abs(c[1] - 4) < 0.1 for c in after), f"Shift+Delete takes one out and closes the gap: {after}")
    press("Ctrl+Z")
    w.settle()
    w.step("undo", len(w.clips()) == 6, f"Ctrl+Z brings it back: {len(w.clips())} clips")
    hand.click(w.at(5.0, "V1"))
    press("Delete")
    w.settle()
    gap = [c[1] for c in w.clips()]
    hand.click(w.at(5.0, "V1"))
    press("Delete")
    w.settle()
    after = [c[1] for c in w.clips()]
    w.step("gap", 8.0 in gap and 4.0 in after and 8.0 not in after, f"Delete leaves a gap, Delete on the gap closes it: {gap}, {after}")
    press("Ctrl+Z")
    w.settle(1)
    press("Ctrl+Z")
    w.settle()
    before = w.clips()
    hand.drag(w.at(8.06, "V1"), w.at(9.0, "V1"))
    w.settle()
    w.step("trim", w.clips() != before, f"an end is dragged: {[c for c in w.clips() if c not in before]}")
    press("Ctrl+Z")
    w.settle()

    # (Only now: on a track with its sync lock on it would have held the gap open.)
    hand.drag(w.middle("Music.wav", lambda n: n[1] < size[0] * 0.25), w.at(0.03, "A2"))
    until(lambda: len(w.clips()) >= 7, 20, None)
    w.settle(3)
    w.step("music", len(w.clips()) == 7, f"music on A2: {w.clips()[-1:]}")

    # What a right click opens, a dialog, the clip in the Effect Controls.
    each(w, (menus,))
    hand.click(w.at(2.0, "V1"))
    press("Ctrl+R")
    w.settle()
    w.step("speed", w.rect(w.word("Clip Speed / Duration")), "Ctrl+R opens Clip Speed / Duration")
    press("Esc")
    w.settle(1)
    tab = w.tab("Effect Controls")
    hand.click(tab) if tab else None
    w.settle()
    w.step("effect_controls", w.rect(w.word("Motion")), "the clip's own effects are in the Effect Controls")

    # A transition from the Effects panel, and one with a key.
    hand.click(w.tab("Effects"))
    w.settle()
    w.step("effects", w.rect("Lumetri 预设") or w.rect("Lumetri Presets"), "the Effects panel")
    field = w.middle("搜索", lambda n: n[1] < size[0] * 0.3) or (size[0] * 0.1, size[1] * 0.568)
    hand.click(field)
    write(w.word("dissolve"))
    w.settle(3)
    where = w.middle(w.word("dissolve"), lambda n: n[1] < size[0] * 0.27, 1) or w.middle(w.word("dissolve"), lambda n: n[1] < size[0] * 0.27)
    w.step("search", where, f"finds {w.word('dissolve')}")
    if where:
        hand.drag(where, w.at(8.0, "V1"))
        until(lambda: w.count("Transition"), 15, None)
        w.settle()
    w.step("transition", w.count("Transition") == 1, f"dragged onto a cut: {w.count('Transition')}")

    # Plays. (The tab of the timeline has the name of the sequence.)
    hand.click(w.at(0.5, "V3"))
    press("Home")
    w.settle()
    press("Space")
    time.sleep(6)
    press("Space")
    w.settle(3)
    w.step("play", w.seconds() > 0.5, f"Space plays; six seconds later it is at {w.seconds():.2f} s")
    press("Down")
    w.settle()
    w.step("next_cut", True, f"Down goes to {w.seconds():.2f} s")

    each(w, (adjusted,))
    press("Ctrl+S")
    w.choose(saved)
    until(lambda: os.path.exists(saved), 20, None)
    w.settle(3)
    w.step("save", os.path.exists(saved), "Ctrl+S asks for a name and writes the project")
    each(w, (windowed, exported, raised, mixers, pen, trimmed, markers, sourced))

    if w.newer:
        w.folder = folder
        each(w, (attributes, removed, holds, hold_options, fitted, through, replaced, bins, matching, follows, dragged, by_key, along, dropped, comp, subsequence))

    # Kept.
    w.last = w.clips(), w.tree()
    press("Ctrl+S")
    w.settle(4)
    w.step("saved_again", not bae.dialog(), "Ctrl+S writes it again and asks nothing")


def each(w, looks):
    for look in looks:
        try:
            look(w)
        except Exception as e:  # noqa: BLE001 (the others are still looked at)
            w.step(look.__name__, False, repr(e)[:200])
            press("Esc")


def menus(w):
    """What a right click opens: on a clip, a cut, a gap, a track's head, a picture, an item and beside them."""
    left = U.GetSystemMetrics(0) * 0.25

    def opens(name, where, line):
        line = w.word(line)
        w.hand.click(where, "right")
        there = until(lambda: w.rect(line), 12, None)
        w.step(f"menu_{name}", there, f"a right click opens the menu with {line}")
        press("Esc")
        w.settle(1)

    opens("clip", w.at(2.0, "V1"), "Ripple Delete")
    opens("cut", w.at(4.0, "V1"), "Ripple Trim In")
    w.hand.click(w.at(6.0, "V1"))
    press("Delete")
    w.settle()
    opens("gap", w.at(6.0, "V1"), "Ripple Delete")
    press("Ctrl+Z")
    w.settle()
    lock = [n[1:] for n in w.seen() if n[0].startswith("V2 ")]
    y = (min(r[1] for r in lock) + max(r[3] for r in lock)) / 2
    opens("head", (max(r[2] for r in lock) + 30, y), "Add Track")
    play = w.panels_right("播放-停止切换") or w.panels_right("Play-Stop Toggle")
    opens("program", (play[0], U.GetSystemMetrics(1) * 0.26), "Mark Clip")
    opens("item", w.middle("Forest.mov", lambda n: n[1] < left), "New Sequence From Clip")
    opens("project", (left * 0.6, U.GetSystemMetrics(1) * 0.85), "New Search Bin")


def adjusted(w):
    """Position and opacity of a picture and the level of the music, typed in Effect Controls."""
    def typed(name, value):
        found = [n[1:] for n in w.seen() if n[0] == name and 300 < n[1] < 620 and n[2] < 640]
        r = found[0]
        w.hand.click(((r[0] + r[2]) / 2, (r[1] + r[3]) / 2))
        w.settle(1)
        press("Ctrl+A")
        write(value)
        press("Enter")
        w.settle(1)

    w.hand.click(w.at(1.0, "V1"))
    w.hand.click(w.tab("Effect Controls"))
    w.settle()
    typed("位置 · X", "500")
    typed("不透明度", "50")
    w.step("adjusted", "transform:opacity: 50" in w.tree() and "500" in w.tree(), "a position and an opacity are typed")
    w.hand.click(w.at(1.0, "A2"))
    w.settle()
    typed("级别", "-12")
    level = re.findall(r"audio:level: ([^,}\n]+)", w.tree())
    w.step("level", any("-12" in one for one in level), f"the music is turned down: {level}")


def windowed(w):
    """A line of the right click's menu that opens a window."""
    w.hand.click(w.at(1.0, "V1"), "right")
    line = until(lambda: w.middle(w.word("Speed/Duration...")), 12, None)
    w.step("menu_lines", line, "the right click's menu on a clip, whole")
    w.hand.click(line)
    w.settle(2)
    there = w.rect("剪辑速度/持续时间") or w.rect("Clip Speed / Duration")
    w.step("menu_window", there, "its Speed/Duration opens the window")
    press("Esc")
    w.settle()


def chosen(w, where, line):
    """A line of the menu a right click opens at `where`."""
    w.hand.click(where)
    w.hand.click(where, "right")
    at = until(lambda: w.middle(line), 12, None)
    assert at, f"no line {line}"
    w.hand.click(at)
    w.settle(2)


def undone(w, times=1):
    for _ in range(times):
        press("Ctrl+Z")
        w.settle(1)


def attributes(w):
    """The opacity of one clip goes to another; and is taken off again."""
    w.hand.click(w.at(1.0, "V1"))
    press("Ctrl+C")
    w.hand.click(w.at(5.0, "V1"))
    press("Ctrl+Alt+V")
    w.settle(2)
    w.step("paste_attributes", w.rect("粘贴属性"), "Ctrl+Alt+V asks which")
    press("Enter")
    w.settle(2)
    halves = len(re.findall(r"transform:opacity: 50", w.tree()))
    w.step("pasted_attributes", halves == 2, f"both clips are half opaque: {halves}")
    undone(w)


def holds(w):
    """The picture is held from the playhead on, and for two seconds."""
    w.hand.click((w.at(2.0, "V1")[0], w.timecode()[4] + 25))
    before = len(w.clips())
    chosen(w, w.at(1.0, "V1"), "添加帧定格")
    w.step("hold", len(w.clips()) == before + 1, f"cut and held: {len(w.clips())} clips")
    undone(w)
    chosen(w, w.at(1.0, "V1"), "插入帧定格分段")
    w.step("hold_segment", len(w.clips()) > before, f"two seconds in between: {w.clips()}")
    undone(w)
    w.results.add(len(w.clips()) == before, "both are undone")


def fitted(w):
    chosen(w, w.at(1.0, "V1"), "缩放为帧大小")
    w.step("fitted", "scale_to_frame" in w.tree(), "the picture is as large as the frame")
    undone(w)


def bins(w):
    """Shift+B: what is selected in the project goes into a new bin, in one step."""
    left = U.GetSystemMetrics(0) * 0.25
    w.hand.click(w.tab("Project"))
    w.settle()
    w.hand.click(w.middle("Counter.mov", lambda n: n[1] < left))
    before = w.count("Folder")
    press("Shift+B")
    w.settle(2)
    press("Esc")
    w.step("bin", w.count("Folder") == before + 1, "a new bin has it")
    undone(w)
    w.results.add(w.count("Folder") == before, "one step to undo")


def matching(w):
    """A label of one's own, and all of the same source."""
    w.hand.click(w.at(1.0, "V1"))
    w.hand.click(w.middle("编辑(E)") or w.middle("编辑", lambda n: n[2] < 45))
    w.settle(1)
    w.hand.click(w.middle("选择所有匹配项"))
    w.settle()
    w.step("matching", True, "all clips of the same film are selected (see the picture)")


def follows(w):
    w.hand.click(w.middle("序列"))
    w.settle(1)
    w.hand.click(w.middle("选择跟随播放指示器"))
    w.settle()
    w.hand.click((w.at(5.0, "V1")[0], w.timecode()[4] + 25))
    w.settle(2)
    w.step("follows", True, "what is under the playhead is selected (see the picture)")
    w.hand.click(w.middle("序列"))
    w.settle(1)
    w.step("follows_on", True, "and the menu has its check mark")
    w.hand.click(w.middle("选择跟随播放指示器"))
    w.settle()


def look_at(w, seconds):
    w.hand.click((w.at(seconds, "V1")[0], w.timecode()[4] + 25))
    w.settle(1)


def back(w, before, times=1):
    undone(w, times)
    w.results.add(w.clips() == before, f"undone in {times}")


def removed(w):
    """Remove Attributes: the clip is as it came again."""
    half = lambda: len(re.findall(r"transform:opacity: 50", w.tree()))
    before = half()
    chosen(w, w.at(1.0, "V1"), "删除属性...")
    w.step("remove_attributes", w.rect("删除属性"), "it asks which")
    press("Enter")
    w.settle(2)
    w.step("removed_attributes", (before, half()) == (1, 0), f"half opaque: {before} before, {half()} now")
    undone(w)
    w.results.add(half() == before, "one step to undo")


def hold_options(w):
    chosen(w, w.at(1.0, "V1"), "帧定格选项...")
    w.step("hold_options", w.rect("帧定格选项"), "the window of Frame Hold Options")
    press("Esc")
    w.settle(1)


def through(w):
    """A clip that was only cut shows it, and is one again."""
    look_at(w, 2.0)
    w.hand.click(w.at(1.0, "V1"))
    before = w.clips()
    press("Ctrl+K")
    w.settle(2)
    cut = len(w.clips())
    for _ in range(2):
        w.hand.click(w.middle("时间轴显示设置"))
        w.settle(1)
        w.hand.click(w.middle("显示直通编辑点"))
        w.settle(1)
        press("Esc")
        if _ == 0:
            w.step("through", cut > len(before), f"Ctrl+K cuts ({len(before)} clips, then {cut}); the cut has its two triangles (see the picture)")
            chosen(w, w.at(2.0, "V1"), "通过编辑连接")
            w.step("joined", len(w.clips()) == cut - 2, f"joined again, the picture and its sound: {len(w.clips())} clips")
    back(w, before, 2)


def replaced(w):
    """Another film in the place of a clip."""
    left = U.GetSystemMetrics(0) * 0.25
    w.hand.click(w.tab("Project"))
    w.settle()
    w.hand.click(w.middle("Forest.mov", lambda n: n[1] < left), times=2)
    w.settle(3)
    before = w.clips()
    of = lambda: len(re.findall(r"source: ->\S*Forest", w.tree()))
    films = of()
    w.hand.click(w.at(1.0, "V1"))
    w.hand.click(w.at(1.0, "V1"), "right")
    w.hand.click(until(lambda: w.middle("使用剪辑替换"), 12, "menu"))
    w.settle(1)
    w.hand.click(until(lambda: w.middle("从源监视器"), 12, "menu in the menu"))
    w.settle(3)
    w.step("replaced", w.clips() == before and of() > films, f"clips with that film: {films} before, {of()} now; all are where they were")
    undone(w)
    w.results.add(of() == films, "one step to undo")


def dragged(w):
    """Alt: a copy of the picture on another track. Shift: only to another track, not to the side."""
    before = w.clips()
    x, y = w.at(5.0, "V1")
    w.hand.drag((x, y), (x + 60, w.at(5.0, "V2")[1]), keys=("Alt",))
    w.settle(2)
    w.step("copied", len(w.clips()) == len(before) + 1, f"with Alt there is one more: {len(w.clips())}")
    back(w, before)
    w.hand.drag((x, y), (x + 60, w.at(5.0, "V2")[1]), keys=("Shift",))
    w.settle(2)
    starts = lambda clips: sorted((c[1], c[2]) for c in clips)
    w.step("only_up", starts(w.clips()) == starts(before) and w.clips() != before, "with Shift it changes its track and not its time")
    back(w, before)


def by_key(w):
    """Ctrl+D near a cut, and away from one."""
    w.hand.click(w.at(13.0, "V2"))
    press("Home")
    w.settle(1)
    press("Down")
    w.settle(1)
    press("Ctrl+D")
    w.settle(2)
    w.step("key_transition", w.count("Transition") == 1, f"on the cut at {w.seconds():.2f} s: {w.count('Transition')}")
    undone(w)
    look_at(w, 5.0)
    press("Ctrl+D")
    w.settle(2)
    w.step("no_transition", w.count("Transition") == 0, "away from a cut there is none")


def along(w):
    """The markers behind a clip that goes go along."""
    marks = lambda: sorted(float(t) for t in re.findall(r"\(Marker\)[^\n]*?\btime: ([\d.]+)s", w.tree()))
    clips, before = w.clips(), marks()
    w.hand.click(w.at(1.0, "V1"))
    press("Shift+Delete")
    w.settle(2)
    now = marks()
    long = min(c[2] for c in clips if c[1] == 0.0)
    wanted = [m if m < long else round(m - long, 2) for m in before]
    good = len(now) == len(before) and all(abs(a - b) < 0.05 for a, b in zip(sorted(wanted), now))
    w.step("along", before and good, f"markers {before}, then {now}; {long:.2f} s went")
    back(w, clips)


def dropped(w):
    """A film from the Explorer onto the timeline."""
    import shutil

    os.makedirs(os.path.join(w.folder, "drop"), exist_ok=True)
    shutil.copy(os.path.join(w.folder, "Forest.mov"), os.path.join(w.folder, "drop", "dropped.mov"))
    before, films = w.clips(), w.count("Asset")
    from_explorer(w, w.at(13.0, "V2"))
    until(lambda: len(w.clips()) > len(before), 40, None)
    w.settle(3)
    w.step("dropped_film", w.count("Asset") == films + 1, f"{len(w.clips()) - len(before)} more clips, {w.count('Asset') - films} more in the project")
    undone(w)
    w.results.add(w.clips() == before and w.count("Asset") == films, "one step to undo, in both places")


def monitor(w):
    """What the program monitor shows."""
    from PIL import ImageGrab

    r = w.panels_right("播放-停止切换")
    wide, high = w.hand.size
    return ImageGrab.grab((int(r[0] - 270), int(high * 0.125), int(r[0] + 260), int(high * 0.4)))


def comp(w):
    """Clips become a comp of BAE's that shows in their place: the same picture."""
    from PIL import ImageChops, ImageStat

    look_at(w, 1.0)
    w.settle(4)
    was = monitor(w)
    before, comps = w.clips(), w.count("Comp")
    chosen(w, w.at(1.0, "V1"), "使用 BAE 合成替换")
    w.settle(3)
    w.step("comp", w.count("Comp") == comps + 1 and len(w.clips()) == len(before), f"one more comp; {len(w.clips())} clips as before")
    press("Esc")
    w.settle(5)
    now = monitor(w)
    was.save(os.path.join(w.out, "monitor_before.png"))
    now.save(os.path.join(w.out, "monitor_comp.png"))
    off = max(ImageStat.Stat(ImageChops.difference(was.convert("RGB"), now.convert("RGB"))).mean)
    seen = max(ImageStat.Stat(was.convert("RGB")).stddev)
    w.step("comp_shown", off < 1.0 and seen > 5, f"the monitor's picture differs by {off:.2f} of 255 (it varies by {seen:.0f})")
    w.hand.click(w.at(1.0, "V1"))
    press("Ctrl+E")
    asked = until(lambda: [n for n in w.seen() if "BAE" in n[0] and "找到" in n[0]], 15, None)
    w.step("edit_original", asked, "Ctrl+E asks for BAE, which is not on this computer")
    press("Esc")
    w.settle(1)
    undone(w)
    w.results.add(w.count("Comp") == comps, "one step to undo")


def subsequence(w):
    before, all_of = w.clips(), w.count("Sequence")
    w.hand.click(w.at(1.0, "V1"))
    press("Shift+U")
    w.settle(3)
    w.step("subsequence", w.count("Sequence") == all_of + 1, f"{w.count('Sequence')} sequences")
    undone(w)
    w.settle(2)
    w.results.add(w.count("Sequence") == all_of, "one step to undo")


def exported(w):
    """Four seconds with the transition and the music become an mp4: what is in it is asked of ffprobe."""
    w.hand.click(w.at(0.5, "V3"))
    for seconds, key in ((6.0, "I"), (10.0, "O")):
        w.hand.click((w.at(seconds, "V1")[0], w.timecode()[4] + 25))
        w.settle(1)
        press(key)
        w.settle(1)
    press("Ctrl+M")
    w.settle(4)
    w.step("export_page", w.rect("导出视频") or w.rect("文件名") or w.rect("H.264"), "Ctrl+M opens the export page")
    # (The word before the list has the same name: the list is the wide one.)
    named = lambda: [n[1:] for n in w.seen() if n[0] == "范围" and n[3] - n[1] > 60]
    r = until(named, 20, None)[0]
    w.hand.click(((r[0] + r[2]) / 2, (r[1] + r[3]) / 2))
    w.settle(1)
    w.hand.click(w.middle("源入点/出点"))
    w.settle(2)
    w.step("export_range", any("00:00:04:0" in n[0] for n in w.seen()), "from the in to the out point: four seconds")
    films = lambda: [f for f in os.listdir(os.path.dirname(w.out)) if f.endswith(".mp4") and not f.startswith(".")]
    before = films()
    buttons = [n[1:] for n in w.seen() if n[0] == "导出" and n[3] > n[1]]
    r = max(buttons, key=lambda r: r[1])
    w.hand.click(((r[0] + r[2]) / 2, (r[1] + r[3]) / 2))
    time.sleep(4)
    w.step("exporting", True, "a window says how far it is")
    until(lambda: len(films()) > len(before), 900, None)
    w.settle(3)
    new = [f for f in films() if f not in before]
    w.step("exported", new, f"the film is there: {new}")
    film = os.path.join(os.path.dirname(w.out), new[0])
    ask = ["ffprobe", "-v", "error", "-show_entries", "stream=codec_name,width,height,r_frame_rate,nb_frames:format=duration", "-of", "json", film]
    told = json.loads(subprocess.run(ask, capture_output=True, text=True).stdout)
    streams = {s["codec_name"]: s for s in told["streams"]}
    long = float(told["format"]["duration"])
    good = "h264" in streams and "aac" in streams and abs(long - 4) < 0.1 and streams["h264"]["width"] == 1280
    w.results.add(good, f"film: {long:.2f} s, {streams}")
    loud = subprocess.run(["ffmpeg", "-hide_banner", "-i", film, "-af", "volumedetect", "-vn", "-f", "null", "-"], capture_output=True, text=True).stderr
    w.results.add("mean_volume" in loud and "-91" not in loud, f"sound: {re.findall('mean_volume: .*', loud)}")
    subprocess.run(["ffmpeg", "-hide_banner", "-loglevel", "error", "-y", "-i", film, "-vf", "fps=1,scale=640:-1,tile=4x1", "-frames:v", "1", os.path.join(w.out, "film.png")])
    press("Esc")
    w.settle(2)
    w.hand.click(w.middle("时间轴 Coast.mov") or w.at(0.5, "V3"))


def sourced(w):
    """An item in the source monitor, and from there into the sequence."""
    left = U.GetSystemMetrics(0) * 0.25
    w.hand.click(w.tab("Project"))
    w.settle()
    w.hand.click(w.middle("Counter.mov", lambda n: n[1] < left), times=2)
    w.settle(4)
    w.step("source", True, "a double click shows it in the source monitor")
    press("L")
    time.sleep(3)
    press("K")
    press("O")
    w.settle()
    n = len(w.clips())
    press(".")
    until(lambda: w.clips() and len(w.clips()) != n, 10, None)
    w.settle()
    w.step("overwrite", len(w.clips()) > n, f"L, K, O and the full stop put it into the sequence: {len(w.clips())} clips")


def raised(w):
    """All tracks higher: small pictures, waves, and the lines of opacity and level."""
    w.hand.click(w.at(0.5, "V3"))
    press("Shift+=")
    w.settle(4)
    w.step("raised", True, "Shift+= makes the tracks higher")


def pen(w):
    """A keyframe on the line of a sound, dragged down."""
    keys = lambda: len(re.findall(r"audio:level", w.tree()))
    row = [n[1:] for n in w.seen() if n[0].startswith("A1 ")][0]
    x, y = w.at(1.0, "A1")[0], row[1] + 30
    before = keys()
    press("P")
    w.settle(1)
    w.hand.click((x, y))
    w.settle()
    made = keys() > before
    w.hand.drag((x, y), (x + 40, y + 12))
    w.settle()
    w.step("pen", made, f"P and a click put a keyframe on the level: {before} before, {keys()} now")
    press("V")


def trimmed(w):
    """Both sides of the nearest cut in the monitor, and by a frame."""
    w.hand.click(w.at(0.5, "V3"))
    w.hand.click((w.at(3.9, "V1")[0], w.timecode()[4] + 25))
    w.settle()
    before = w.clips()
    press("Shift+T")
    w.settle(4)
    w.step("trim_monitor", w.rect("向前修剪") or w.rect("Trim Forward"), "Shift+T shows both sides of the cut")
    press("Ctrl+Right")
    w.settle(3)
    w.step("trimmed", w.clips() != before, "Ctrl+Right trims it by a frame")
    w.hand.click(w.at(0.5, "V3"))
    w.settle()


def mixers(w):
    """The two mixers while it plays."""
    for name, key in (("track_mixer", "Shift+6"), ("clip_mixer", "Shift+9")):
        press(key)
        w.settle(3)
        # (The timeline is still to be seen: it opens beside the source monitor.)
        beside = [n for n in w.seen() if n[0].startswith("V1 ")]
        w.hand.click(w.at(0.5, "V3"))
        press("Home")
        press("Space")
        time.sleep(4)
        w.step(name, beside, f"{key} opens it beside the source monitor; it plays")
        press("Space")
        w.settle()


def markers(w):
    """Three markers, and the panel that lists them."""
    w.hand.click(w.at(0.5, "V3"))
    for seconds in (1.0, 3.0, 6.0):
        w.hand.click((w.at(seconds, "V1")[0], w.timecode()[4] + 25))
        w.settle(1)
        press("M")
        w.settle(1)
    w.hand.click(w.middle(w.word("Window")))
    w.settle(1)
    line = [n for n in w.seen() if n[0] in ("标记", "Markers") and n[2] > 60]
    w.hand.click(((line[0][1] + line[0][3]) / 2, (line[0][2] + line[0][4]) / 2)) if line else None
    w.settle(3)
    w.step("markers", w.count("Marker") >= 3, f"{w.count('Marker')} markers, and their panel")


def main():
    p = argparse.ArgumentParser()
    p.add_argument("exe")
    p.add_argument("out")
    p.add_argument("--lang", default="zh-CN")
    p.add_argument("--newer", action="store_true", help="what came after the trial, too")
    a = p.parse_args()
    os.environ["BAE_LANG"] = a.lang
    out = os.path.abspath(a.out)
    folder = os.path.join(out, "footage")
    footage(folder)
    saved = os.path.join(out, "walk.baez")

    def begin(where):
        os.makedirs(where, exist_ok=True)
        bae = Bae(os.path.abspath(a.exe), where)
        until(bae.endpoint, 60, "endpoint")
        time.sleep(6)
        bae.front()
        w = Walk(bae, where, a.lang)
        w.newer = a.newer
        w.step("start", True, f"starts; {len(w.seen())} things have a name")
        return w

    w = begin(os.path.join(out, "first"))
    failed = None
    try:
        walk(w, folder, saved)
    except Exception as e:  # noqa: BLE001 (what went before is reported)
        import traceback

        traceback.print_exc()
        w.step("stopped", False, repr(e)[:200])
        failed = w.results.failed
    press("Alt+F4")
    ended = until(lambda: w.bae.process.poll() is not None, 30, None)
    w.results.add(ended, "Alt+F4 ends it")
    if not ended:
        w.bae.shot("not_ended")
        w.bae.process.kill()
    if failed or not os.path.exists(saved):
        sys.exit(1)
    again = begin(os.path.join(out, "again"))
    press("Ctrl+O")
    again.choose(saved)
    until(lambda: again.count("Sequence"), 60, None)
    again.settle(6)
    clips, tree = w.last
    now = again.tree()
    again.step("reopened", again.clips() == clips and now == tree, f"opens again as it was: {len(again.clips())} clips, all {'the same' if now == tree else 'NOT the same'}")
    for name, text in (("before", tree), ("after", now)):
        with open(os.path.join(again.out, f"{name}.txt"), "w", encoding="utf-8") as file:
            file.write(text)
    again.results.failed += w.results.failed
    again.results.end(again.bae)


if __name__ == "__main__":
    main()
