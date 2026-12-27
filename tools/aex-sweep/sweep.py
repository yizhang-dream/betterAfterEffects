#!/usr/bin/env python3
"""Every parameter of an AE effect plug-in, drawn by After Effects and by BAE, and what differs (macOS).

    python3 tools/aex-sweep/sweep.py --effect "VIDEOCOPILOT LightSaber" --plug-ins <folder> --bae <bae> --out <folder>

It makes one composition for each choice of each menu, both states of each checkbox and a few values of each number,
everything else at its default; After Effects draws one frame of each (once: what is there is kept, `--again` draws it
anew) and saves the project; BAE opens that project and draws the same frames. The table is sorted by difference.

--effect     the effect's match name; `--list` prints those of the plug-ins there are
--plug-ins   a folder of plug-ins After Effects and BAE have besides the installed ones
--setup      a script with `function setup(comp, layer, effect) {}` for what the effect needs: a mask, a text layer, lights
--start      parameters set in every composition: `{"Core Type": 2, "Glow Intensity": 20}` (names or match names)
--only       a part of a parameter's name
--time       the second that is drawn (1)
--depth      8 or 16 bits per channel (8). Not 32: `saveFrameToPng` of AE 26.2.1 writes a tenth of the light then; compare
             numbers of `sampleImage` instead
--adjust     the effect is on an adjustment layer over a picture instead of a layer of its own

Needs numpy and Pillow. Nothing of a plug-in is changed, copied elsewhere or sent anywhere.
"""
import argparse
import json
import os
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

HERE = os.path.dirname(os.path.abspath(__file__))
AE_SCRIPT = os.path.join(HERE, "..", "ae", "ae_script")
W, H = 480, 270

LIST = "for (var i = 0; i < app.effects.length; i++) { var f = app.effects[i]; if (!/^(ADBE|CC )/.test(f.matchName)) say(f.matchName + '\\t' + f.displayName + '\\t' + f.category); }"

# What both scripts begin with: a composition with the effect on it.
SCENE = r"""
var S = %(settings)s, W = %(w)d, H = %(h)d;
%(setup)s
app.project.bitsPerChannel = S.depth;
// For setups: what an effect may need besides its layer.
function put(l, name, v) { l.property("ADBE Transform Group").property("ADBE " + name).setValue(v); return l; }
function outline(l, x, y, r, open) {
    var m = l.property("ADBE Mask Parade").addProperty("ADBE Mask Atom"), s = new Shape(), k = r * 0.5523;
    s.vertices = [[x, y - r], [x + r, y], [x, y + r], [x - r, y]]; s.inTangents = [[-k, 0], [0, -k], [k, 0], [0, k]]; s.outTangents = [[k, 0], [0, k], [-k, 0], [0, -k]];
    s.closed = !open; m.property("ADBE Mask Shape").setValue(s); m.maskMode = MaskMode.NONE; return m;
}
function words(c, t, size) {
    var l = c.layers.addText(t), p = l.property("ADBE Text Properties").property("ADBE Text Document"), d = p.value;
    d.resetCharStyle(); d.font = "ArialMT"; d.fontSize = size; d.fillColor = [1, 0.8, 0.3]; d.justification = ParagraphJustification.CENTER_JUSTIFY; p.setValue(d);
    return put(l, "Position", [W / 2, H / 2 + size / 3]);
}
function camera(c) {
    var l = c.layers.addCamera("camera", [W / 2, H / 2]), p = l.property("ADBE Transform Group").property("ADBE Position");
    p.setValueAtTime(0, [W * 0.2, H * 0.2, -500]); p.setValueAtTime(3, [W * 0.9, H * 0.7, -350]); return l;
}
function light(c, name, type, x, y, z) {
    var l = c.layers.addLight(name, [W / 2, H / 2]); l.lightType = type;
    return type === LightType.AMBIENT ? l : put(l, "Position", [x, y, z]);
}
function find(e, name) {
    for (var i = 1; i <= e.numProperties; i++) { var p = e.property(i); if (p.matchName === name || p.name === name) return p; }
    throw new Error("no parameter " + name);
}
function scene(name) {
    var c = app.project.items.addComp(name, W, H, 1, 4, 25);
    var a = c.layers.addSolid([0.15, 0.25, 0.4], "back", W, H, 1);
    var b = c.layers.addSolid([0.9, 0.6, 0.2], "disc", 150, 150, 1), m = b.property("ADBE Mask Parade").addProperty("ADBE Mask Atom"), s = new Shape();
    s.vertices = [[75, 5], [145, 75], [75, 145], [5, 75]]; s.inTangents = [[-39, 0], [0, -39], [39, 0], [0, 39]]; s.outTangents = [[39, 0], [0, 39], [-39, 0], [0, -39]];
    m.property("ADBE Mask Shape").setValue(s);
    var p = b.property("ADBE Transform Group").property("ADBE Position"); p.setValueAtTime(0, [120, 160]); p.setValueAtTime(3, [360, 110]);
    var l = c.layers.addSolid([0.5, 0.5, 0.5], "effect", W, H, 1);
    if (S.adjust) l.adjustmentLayer = true;
    var e = l.property("ADBE Effect Parade").addProperty(S.effect);
    if (typeof setup === "function") setup(c, l, e);
    for (var k in S.start) find(e, k).setValue(S.start[k]);
    return [c, l, e];
}
"""

PARAMETERS = r"""
// (AE reads `a ? b : c ? d : e` from the left.)
function named(kind) {
    var T = PropertyValueType;
    if (kind === T.NO_VALUE) return "none";
    if (kind === T.OneD) return "number";
    if (kind === T.COLOR) return "color";
    if (kind === T.TwoD_SPATIAL || kind === T.ThreeD_SPATIAL) return "point";
    if (kind === T.LAYER_INDEX) return "layer";
    return kind === T.MASK_INDEX ? "mask" : "other";
}
var e = scene("p")[2], q = '"';
function text(v) { return q + String(v).replace(/\\/g, "\\\\").replace(/"/g, '\\"').replace(/[\r\n]/g, " ") + q; }
for (var i = 1; i <= e.numProperties; i++) {
    var p = e.property(i), kind = p.propertyValueType, menu = null, v = null;
    if (p.matchName === "ADBE Effect Built In Params") continue;
    try { menu = p.propertyParameters; } catch (x) {}
    try { v = p.value; } catch (x) {}
    var name = named(kind);
    var out = ['"i":' + i, '"match":' + text(p.matchName), '"name":' + text(p.name), '"kind":' + text(name)];
    if (v !== null && (typeof v === "number" || v instanceof Array)) out.push('"value":' + (v instanceof Array ? "[" + v.join(",") + "]" : v));
    if (p.hasMin) out.push('"min":' + p.minValue); if (p.hasMax) out.push('"max":' + p.maxValue);
    if (menu) { var m = []; for (var k = 0; k < menu.length; k++) m.push(text(menu[k])); out.push('"menu":[' + m.join(",") + "]"); }
    say("{" + out.join(",") + "}");
}
"""

DRAW = r"""
var all = %(all)s, made = [];
for (var i = 0; i < all.length; i++) {
    var s = scene(all[i].id);
    try {
        if (all[i].mask) outline(s[1], W / 2, H / 2, H / 3);
        if (all[i].match) find(s[2], all[i].match).setValue(all[i].value); made.push([s[0], all[i].id]); }
    catch (x) { say("refused " + all[i].id + ": " + x.message); s[0].remove(); }
}
app.project.save(new File(%(project)s));
for (var i = 0; i < made.length; i++) made[i][0].saveFrameToPng(%(time)s, new File(%(folder)s + made[i][1] + ".png"));
for (var n = 0; n < 200; n++) {
    var left = 0;
    for (var i = 0; i < made.length; i++) { var f = new File(%(folder)s + made[i][1] + ".png"); if (!f.exists || !f.length) left++; }
    if (!left) break;
    $.sleep(100);
}
$.sleep(300); say("drawn " + made.length);
"""


def ae(source, folder, name, plug_ins, seconds):
    """Runs a script in After Effects without a window; its lines."""
    path = os.path.join(folder, name)
    with open(path, "w") as f:
        f.write(source)
    command = [AE_SCRIPT, "--seconds", str(seconds)] + (["--plug-ins", plug_ins] if plug_ins else []) + [path]
    run = subprocess.run(command, capture_output=True, text=True)
    if run.returncode:
        sys.exit(f"After Effects: {run.stdout[-800:]}{run.stderr[-800:]}")
    return run.stdout.splitlines()


def variants(parameters, only):
    """What is drawn: everything at its default, then one parameter after the other."""
    yield {"id": "default"}
    for p in parameters:
        if only and only.lower() not in (p["name"] + p["match"]).lower():
            continue
        value = p.get("value")
        if p.get("menu"):
            tried = [(i + 1, text) for i, text in enumerate(p["menu"]) if i + 1 != value and text.strip(" -()")]
        elif p["kind"] == "number":
            low, high = p.get("min"), p.get("max")
            if (low, high) == (0, 1) and value in (0, 1):
                tried = [(1 - value, None)]
                if value == 0:
                    tried.append((0.5, None))
            else:
                # Not the ends of the range, which often are thousands: what somebody would try.
                around = [value * 0.4, value * 1.8] if value else [15, -15, 60]
                if low is not None and high is not None and high - low <= 200:
                    around = [low + (high - low) * f for f in (0.2, 0.75)]
                tried = [(v, None) for v in around if (low is None or v >= low) and (high is None or v <= high) and v != value]
        elif p["kind"] == "color":
            tried = [([1, 0.25, 0.1, 1], None)]
        elif p["kind"] == "point":
            tried = [([W * 0.3, H * 0.7] + [0] * (len(value or [0, 0]) - 2), None)]
        elif p["kind"] == "layer":
            # (From the top: the effect's own, the disc, the picture behind; a setup's layers come before.)
            tried = [(n, f"layer {n}") for n in (1, 2, 3)]
        elif p["kind"] == "mask":
            tried = [(1, "a mask")]
        else:
            continue
        for value, text in tried:
            shown = text if text else ",".join(f"{v:g}" for v in value) if isinstance(value, list) else f"{value:g}"
            yield {"mask": p["kind"] == "mask", "id": f"{p['i']:03d}-{len(shown)}{re.sub(r'[^A-Za-z0-9.]+', '', shown)[:18]}", "match": p["match"], "value": value,
                   "name": p["name"], "shown": shown}


def main():
    o = argparse.ArgumentParser(usage=__doc__)
    o.add_argument("--effect")
    o.add_argument("--list", action="store_true")
    o.add_argument("--plug-ins")
    o.add_argument("--bae")
    o.add_argument("--home", help="the home folder BAE is given: settings and caches of its own")
    o.add_argument("--out", default="/private/tmp/bae-sweep")
    o.add_argument("--setup")
    o.add_argument("--start", default="{}")
    o.add_argument("--only")
    o.add_argument("--time", default="1")
    o.add_argument("--depth", type=int, choices=(8, 16), default=8)
    o.add_argument("--adjust", action="store_true")
    o.add_argument("--again", action="store_true")
    o.add_argument("--part", type=int, default=40, help="compositions of one project")
    asked = o.parse_args()
    out = os.path.realpath(asked.out)
    os.makedirs(out, exist_ok=True)
    if asked.list:
        print("\n".join(ae(LIST, out, "list.jsx", asked.plug_ins, 120)))
        return
    import numpy as np
    from PIL import Image

    setup = open(asked.setup).read() if asked.setup else ""
    settings = json.dumps({"effect": asked.effect, "start": json.loads(asked.start), "adjust": asked.adjust, "depth": asked.depth})
    head = SCENE % {"settings": settings, "w": W, "h": H, "setup": setup}
    known = os.path.join(out, "parameters.json")
    if asked.again or not os.path.exists(known):
        parameters = [json.loads(line) for line in ae(head + PARAMETERS, out, "parameters.jsx", asked.plug_ins, 90)]
        with open(known, "w") as f:
            json.dump(parameters, f, ensure_ascii=False, indent=1)
    parameters = json.load(open(known))
    todo = list(variants(parameters, asked.only))
    folder = os.path.join(out, "ae") + "/"
    os.makedirs(folder, exist_ok=True)
    # Which project each composition is in, of all runs with this folder.
    index = os.path.join(out, "projects.json")
    where = {} if asked.again or not os.path.exists(index) else json.load(open(index))
    new = [v for v in todo if v["id"] not in where]
    first = len(set(where.values()))
    parts = {first + i // asked.part: new[i:i + asked.part] for i in range(0, len(new), asked.part)}

    def draw(k):
        project = os.path.join(out, f"part{k}.aep")
        source = head + DRAW % {"all": json.dumps(parts[k]), "project": json.dumps(project), "folder": json.dumps(folder), "time": asked.time}
        return ae(source, out, f"part{k}.jsx", asked.plug_ins, 170)

    # (One After Effects at a time, and two of BAE: each has a plug-in's process besides.)
    for k in parts:
        lines = draw(k)
        where.update({v["id"]: k for v in parts[k]})
        print("\n".join(line for line in lines if line.startswith("refused")), end="")
    with open(index, "w") as f:
        json.dump(where, f)
    if not asked.bae:
        return

    env = dict(os.environ)
    env.setdefault("BAE_CLIPBOARD", "org.bae.sweep")
    if asked.home:
        env["HOME"] = os.path.abspath(asked.home)
    if asked.plug_ins:
        env.update(BAE_AEX_PLUGIN_PATH=asked.plug_ins, BAE_AEX_ONLY_PLUGIN_PATH="1")
    os.makedirs(os.path.join(out, "bae"), exist_ok=True)

    def compare(v):
        k = where[v["id"]]
        mine, theirs = os.path.join(out, "bae", v["id"] + ".png"), folder + v["id"] + ".png"
        if not os.path.exists(theirs):
            return None
        if os.path.exists(mine):
            os.remove(mine)
        command = [asked.bae, "--log", "error", "render", os.path.join(out, f"part{k}.aep"), "-c", v["id"], "--time", asked.time, "-o", mine, "--alpha", "background"]
        run = subprocess.run(command, env=env, capture_output=True, text=True)
        said = " ".join(line for line in (run.stdout + run.stderr).splitlines() if line.startswith(("warning", "error")))
        if not os.path.exists(mine):
            return 999, 255, 100, v, said or "no picture"
        a, b = (np.asarray(Image.open(f).convert("RGB")).astype(float) for f in (theirs, mine))
        d = np.abs(a - b)
        return d.mean(), d.max(), (d.max(2) > 2).mean() * 100, v, said

    with ThreadPoolExecutor(2) as pool:
        rows = [r for r in pool.map(compare, todo) if r]
    rows.sort(key=lambda r: -r[2])
    lines = [f"{mean:7.3f} {most:4.0f} {share:6.2f}%  {v.get('name', 'default')} = {v.get('shown', '')} {said}" for mean, most, share, v, said in rows]
    with open(os.path.join(out, "table.txt"), "w") as f:
        f.write("   mean most  over 2  (of 255; over 2: share of the picture)\n" + "\n".join(lines) + "\n")
    print("\n".join(lines[:40]))
    alike = sum(r[2] < 0.1 for r in rows)
    print(f"{alike} of {len(rows)} alike (less than 0.1 % of the picture differs by more than 2 levels); all of them: {out}/table.txt")


if __name__ == "__main__":
    main()
