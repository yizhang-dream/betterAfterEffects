"""Pictures of the Project panel and the Timeline with every kind of footage: item_shots.py <bae.exe> <out folder> [new]"""
import json, math, os, struct, subprocess, sys, time, wave
sys.path.insert(0, os.path.join(os.getcwd(), "tools", "windows"))
from bae_window import HOME_NEW_PROJECT, U, Bae, Results, click, until
from use_mouse import Mouse


def media(folder):
    from PIL import Image, ImageDraw, ImageFilter
    os.makedirs(folder, exist_ok=True)
    at = lambda n: os.path.join(folder, n)
    if os.path.exists(at("done")):
        return
    # A photograph of sorts: sky, sun, hills.
    W, H = 1920, 1280
    im = Image.new("RGB", (W, H)); d = ImageDraw.Draw(im)
    for y in range(H):
        k = y / H; d.line([(0, y), (W, y)], fill=(int(40 + 215 * k), int(90 + 110 * k), int(170 - 40 * k)))
    d.ellipse((1250, 380, 1490, 620), fill=(255, 240, 200))
    for i, (base, c) in enumerate(((760, (110, 90, 120)), (900, (70, 65, 95)), (1050, (30, 34, 54)))):
        pts = [(x, base + 90 * math.sin(x / (210 - 40 * i) + i * 2) + 40 * math.sin(x / 73 + i)) for x in range(0, W + 1, 8)]
        d.polygon([(0, H)] + pts + [(W, H)], fill=c)
    im.save(at("Sunset.jpg"), quality=92)
    logo = Image.new("RGBA", (800, 800)); d = ImageDraw.Draw(logo)
    d.ellipse((60, 60, 740, 740), fill=(255, 92, 60, 255)); d.polygon([(320, 240), (320, 560), (600, 400)], fill=(255, 255, 255, 255))
    logo.save(at("Logo.png"))
    for i in range(24):
        s = Image.new("RGB", (1280, 720), (18, 26, 46)); d = ImageDraw.Draw(s)
        for j in range(9):
            a = j / 9 * math.tau + i / 24 * math.tau / 9; x, y = 640 + 230 * math.cos(a), 360 + 230 * math.sin(a)
            d.ellipse((x - 46, y - 46, x + 46, y + 46), fill=(60 + 20 * j, 200 - 14 * j, 255 - 10 * j))
        s.save(at(f"Dots_{i:04}.png"))
    with wave.open(at("Music.wav"), "wb") as w:
        w.setnchannels(2); w.setsampwidth(2); w.setframerate(48000)
        out = bytearray()
        for n in range(48000 * 8):
            t = n / 48000; beat = math.exp(-((t * 2) % 1) * 5); swell = 0.35 + 0.65 * abs(math.sin(t * 0.7))
            v = (0.6 * math.sin(t * 2 * math.pi * 110) * beat + 0.3 * math.sin(t * 2 * math.pi * 440 * (1 + (int(t) % 4) / 4))) * swell
            out += struct.pack("<hh", int(28000 * v), int(26000 * v))
        w.writeframes(bytes(out))
    # A cube as glTF.
    p = [(x, y, z) for x in (-1, 1) for y in (-1, 1) for z in (-1, 1)]
    faces = [(0, 1, 3, 2), (4, 6, 7, 5), (0, 4, 5, 1), (2, 3, 7, 6), (0, 2, 6, 4), (1, 5, 7, 3)]
    v, idx = b"", b""
    for f, n in zip(faces, ((-1, 0, 0), (1, 0, 0), (0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1))):
        b = len(v) // 24
        for i in f: v += struct.pack("<6f", *p[i], *n)
        idx += struct.pack("<6H", b, b + 1, b + 2, b, b + 2, b + 3)
    blob = v + idx
    g = {"asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0, "name": "Cube"}],
         "materials": [{"pbrMetallicRoughness": {"baseColorFactor": [0.8, 0.45, 0.9, 1], "metallicFactor": 0}}],
         "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "NORMAL": 1}, "indices": 2, "material": 0}]}], "buffers": [{"byteLength": len(blob)}],
         "bufferViews": [{"buffer": 0, "byteLength": len(v), "byteStride": 24}, {"buffer": 0, "byteOffset": len(v), "byteLength": len(idx)}],
         "accessors": [{"bufferView": 0, "componentType": 5126, "count": 24, "type": "VEC3", "min": [-1, -1, -1], "max": [1, 1, 1]},
                       {"bufferView": 0, "byteOffset": 12, "componentType": 5126, "count": 24, "type": "VEC3"}, {"bufferView": 1, "componentType": 5123, "count": 36, "type": "SCALAR"}]}
    j = json.dumps(g).encode(); j += b" " * (-len(j) % 4); blob += b"\0" * (-len(blob) % 4)
    open(at("Cube.glb"), "wb").write(struct.pack("<4sII", b"glTF", 2, 28 + len(j) + len(blob)) + struct.pack("<I4s", len(j), b"JSON") + j + struct.pack("<I4s", len(blob), b"BIN\0") + blob)
    import imageio_ffmpeg
    subprocess.run([imageio_ffmpeg.get_ffmpeg_exe(), "-y", "-loglevel", "error", "-f", "lavfi", "-i", "mandelbrot=s=1280x720:r=25:start_scale=1.2", "-f", "lavfi", "-i", "sine=f=330:r=48000",
                    "-t", "6", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", at("Fractal.mp4")], check=True)
    open(at("done"), "w").close()


BUILD = """
var dir = %(dir)s; function add(n, seq) { var o = new ImportOptions(new File(dir + "/" + n)); if (seq) o.sequence = true; return app.project.importFile(o); }
var said = []; function tried(n, seq) { try { var i = add(n, seq); return i; } catch (e) { said.push(n + ": " + e); return null; } }
var film = tried("Fractal.mp4"), sunset = tried("Sunset.jpg"), logo = tried("Logo.png"), dots = tried("Dots_0000.png", true), music = tried("Music.wav"), cube = tried("Cube.glb");
var c = app.project.items.addComp("Opening", 1280, 720, 1, 6, 25); c.bgColor = [0.08, 0.1, 0.16];
function put(i, scale, pos) { if (!i) return null; var l = c.layers.add(i); if (scale) l.property("Transform").property("Scale").setValue([scale, scale]); if (pos) l.property("Transform").property("Position").setValue(pos); return l; }
put(music); put(film, 45, [360, 400]); put(sunset, 30, [940, 420]); put(dots, 28, [360, 170]); put(logo, 22, [940, 150]); put(cube);
var band = c.layers.addSolid([0.9, 0.35, 0.2], "Band", 1280, 60, 1); band.property("Transform").property("Position").setValue([640, 680]);
var t = c.layers.addText("Opening"); t.name = "Opening Title"; t.property("Transform").property("Position").setValue([520, 640]);
c.openInViewer(); c.time = 1; said.join("; ") + " made";
"""


def main():
    exe, out, new = os.path.abspath(sys.argv[1]), os.path.abspath(sys.argv[2]), "new" in sys.argv[3:]
    sys.stdout.reconfigure(encoding="utf-8", errors="replace"); os.makedirs(out, exist_ok=True)
    folder = os.path.join(os.path.dirname(out), "media"); media(folder)
    results = Results()
    bae = Bae(exe, out, {"appearance.language": "zh-CN"}); until(bae.endpoint, 90, "endpoint"); time.sleep(4); bae.front(); bae.prepared()
    click(*bae.at_points(HOME_NEW_PROJECT)); time.sleep(8); bae.shot("new project")
    print(bae.tool("script_run", source=BUILD % {"dir": json.dumps(folder.replace(chr(92), "/"))})[:600], flush=True)
    time.sleep(12); bae.front(); mouse = Mouse(bae, ""); bae.shot("project")
    from PIL import ImageGrab
    names = ["Fractal.mp4", "Sunset.jpg", "Logo.png", "Dots_", "Music.wav", "Cube.glb", "Opening", "Band"]
    for name in names:
        found = [n for n in mouse.panels.once() if n[0].startswith(name)]
        if not found:
            results.add(False, f"no row {name}"); continue
        left, top, right, bottom = min(found, key=lambda n: n[1])[1:]
        mouse.hand.click((left + 60, (top + bottom) / 2)); time.sleep(6 if new else 1.5)
        shot = ImageGrab.grab(); shot.crop((0, 80, 420, 480)).save(os.path.join(out, f"panel_{name.split('.')[0].strip('_')}.png"))
        results.add(True, f"{name}: a picture of the panel")
    if new:
        # Shift takes all between, Ctrl one more or less.
        row = lambda n: [r for r in mouse.panels.once() if r[0].startswith(n)][0]
        mid = lambda r: (r[1] + 60, (r[2] + r[4]) / 2)
        chosen = lambda: json.loads(bae.tool("script_run", source="var s = app.project.selection, n = []; for (var i = 0; i < s.length; i++) n.push(s[i].name); n.join('|');"))["output"]
        mouse.hand.click(mid(row("Cube.glb"))); mouse.hand.click(mid(row("Music.wav")), keys=("Shift",)); time.sleep(3); print("shift:", chosen(), flush=True); bae.shot("shift")
        mouse.hand.click(mid(row("Logo.png")), keys=("Ctrl",)); time.sleep(3); print("ctrl:", chosen(), flush=True); bae.shot("ctrl")
    bae.shot("all")
    results.end(bae)


main()
