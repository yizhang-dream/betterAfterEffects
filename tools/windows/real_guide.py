"""real.py bae.exe out eyes.aep: Guide Layer in the menu of the right button, with the mouse, in the window (BAE_LANG)."""
import os, re, sys, time
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__))))
from bae_window import Bae, until
from use_mouse import Mouse, FIND, picked
from press_keys import press
sys.stdout.reconfigure(encoding="utf-8", errors="replace")
exe, out, project = map(os.path.abspath, sys.argv[1:4])
os.makedirs(out, exist_ok=True)
from PIL import Image
Image.new("RGB", (120, 90), (255, 140, 0)).save(os.path.join(out, "picture.png"))
bae = Bae(exe, out, {"previews.cache_frames_when_idle": False}, "info")
until(bae.endpoint, 60, "endpoint"); bae.prepared(); bae.front()
d = Mouse(bae, os.path.join(out, "picture.png"))
print("comps", d.open(project))
for _ in range(6):
    if not any(x[0] in ("确定", "OK") for x in d.panels.read()): break
    press("Esc"); time.sleep(2)
bae.front(); d.scene()
row = lambda name: d.middle(rf"^(Layer|图层) \d+ ?“{name}”$")
until(lambda: d.rects(r"“Blue”$"), 30, "layer")
GUIDES = FIND.replace("c.layer(i).selected = false;", "s.push(c.layer(i).name + ' ' + c.layer(i).guideLayer);").replace("for (var i = 1; i <= c", "var s = []; for (var i = 1; i <= c") + "s.join(', ');"
d.ready(); d.hand.frame = 0.4
d.hand.click(row("Blue")); d.settle()
d.hand.click(row("Red"), keys=("Ctrl",)); d.settle()
bae.shot("selected"); print("selection", d.selection()[:300])
for n in (1, 2):
    d.hand.click(row("Blue"), "right"); d.settle()
    at = d.middle("^(Guide Layer|参考线图层)$"); bae.shot(f"menu_{n}"); print("line at", at)
    d.hand.go(at); time.sleep(0.5); bae.shot(f"over_{n}")
    d.hand.click(at); time.sleep(3); bae.shot(f"after_{n}")
    print("said", [x[0] for x in d.panels.read() if re.search("Click the Timeline|请先点一下时间轴", x[0])]); d.settle(3)
    print("RESULT", n, d.script(GUIDES)[:300])
bae.process.kill()
