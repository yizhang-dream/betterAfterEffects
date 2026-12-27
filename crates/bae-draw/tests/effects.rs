//! Outlines after an effect, against what Illustrator made of the same (`data/effects.txt`).

use std::collections::BTreeMap;

use bae_draw::scene::{NoSources, Painter};
use bae_draw::{effects, query};
use bae_model::{AuthorId, CommandRegistry, PrimPath, Stage, Value};
use bae_vector::kurbo::{BezPath, ParamCurveNearest as _, PathEl, Point};
use bae_vector::scene::DrawItem;
use serde_json::{Value as Json, json};

const MEASURED: &str = include_str!("data/effects.txt");

/// An anchor with the points of its handles.
type Anchor = [Point; 3];

fn point(text: &str) -> Point {
    let (x, y) = text.split_once(',').unwrap();
    Point::new(x.parse().unwrap(), y.parse().unwrap())
}

fn contour(line: &str) -> (bool, Vec<Anchor>) {
    let (kind, anchors) = line.split_once(' ').unwrap();
    let one = |text: &str| match text.split_once('<') {
        None => [point(text); 3],
        Some((at, handles)) => {
            let (into, out) = handles.split_once('>').unwrap();
            [point(at), point(into), point(out)]
        }
    };
    (kind == "closed", anchors.split(' ').map(one).collect())
}

/// The anchors of `path`, the same way.
fn anchors(path: &BezPath) -> Vec<Vec<Anchor>> {
    let mut all: Vec<Vec<Anchor>> = Vec::new();
    for el in path.elements() {
        let last = all.last_mut().and_then(|c| c.last_mut());
        match *el {
            PathEl::MoveTo(p) => all.push(vec![[p; 3]]),
            PathEl::LineTo(p) => all.last_mut().unwrap().push([p; 3]),
            PathEl::QuadTo(..) => unreachable!("only cubics"),
            PathEl::CurveTo(a, b, p) => {
                last.unwrap()[2] = a;
                all.last_mut().unwrap().push([p, b, p]);
            }
            PathEl::ClosePath => {
                let contour = all.last_mut().unwrap();
                let (first, last) = (contour[0], *contour.last().unwrap());
                if contour.len() > 1 && first[0].distance(last[0]) < 1e-6 {
                    contour[0][1] = last[1];
                    contour.pop();
                }
            }
        }
    }
    all
}

struct Me {
    stage: Stage,
    commands: CommandRegistry,
}

impl Me {
    fn run(&mut self, id: &str, params: Json) -> Json {
        let me = AuthorId::new("user:me").unwrap();
        let run = self.commands.execute(&mut self.stage, &me, id, params);
        run.unwrap_or_else(|e| panic!("{id}: {e}")).output
    }

    fn undo(&mut self) {
        self.stage.undo(&AuthorId::new("user:me").unwrap()).unwrap();
    }

    fn drawn(&self, drawing: &PrimPath, art: &PrimPath) -> Vec<BezPath> {
        fn paths(items: &[DrawItem], out: &mut Vec<BezPath>) {
            for item in items {
                match item {
                    DrawItem::Fill(f) => out.push(f.transform * f.path.clone()),
                    DrawItem::Stroke(s) => out.push(s.transform * s.path.clone()),
                    DrawItem::Layer(l) => paths(&l.items, out),
                    DrawItem::Image(_) => {}
                }
            }
        }
        let painter = Painter::new(&self.stage, drawing, &NoSources);
        let mut out = Vec::new();
        paths(&painter.art(art, Default::default()), &mut out);
        out
    }
}

fn me() -> (Me, PrimPath, PrimPath) {
    let mut commands = CommandRegistry::with_builtins();
    bae_draw::register_commands(&mut commands).unwrap();
    let mut me = Me {
        stage: Stage::new(),
        commands,
    };
    let made = me.run("drawing.create", json!({}));
    let p = |path: &Json| PrimPath::new(path.as_str().unwrap()).unwrap();
    let (drawing, layer) = (p(&made["path"]), p(&made["layer"]));
    (me, drawing, layer)
}

/// `x, y` of the anchor, then of its handles from there.
fn outline(closed: bool, anchors: &[Anchor]) -> Json {
    let one = |[at, into, out]: &Anchor| {
        let (a, b) = (*into - *at, *out - *at);
        json!([at.x, at.y, a.x, a.y, b.x, b.y])
    };
    json!([{"closed": closed, "anchors": anchors.iter().map(one).collect::<Vec<_>>()}])
}

fn shape(name: &str) -> (bool, Vec<Anchor>) {
    contour(match name {
        "square" => "closed 0,100 0,0 100,0 100,100",
        "wide" => "closed 0,50 0,0 200,0 200,50",
        "line" => "open 0,0 100,0 100,60",
        "triangle" => "closed 50,0 100,100 0,100",
        "circle" => {
            "closed 0,50<0,77.614>0,22.386 50,0<22.386,0>77.614,0 \
             100,50<100,22.386>100,77.614 50,100<77.614,100>22.386,100"
        }
        "wave" => "open 0,0<0,0>30,-40 100,0<70,40>100,0",
        other => panic!("{other}"),
    })
}

#[test]
fn outlines_are_as_in_illustrator() {
    let mut count = 0;
    for block in MEASURED.split("== ").skip(1) {
        let mut lines = block.lines();
        let head = lines.next().unwrap();
        let [name, params, of] = head.split(" | ").collect::<Vec<_>>()[..] else {
            panic!("{head}")
        };
        let mut numbers: BTreeMap<&str, f64> = params
            .split(' ')
            .map(|p| p.split_once('=').unwrap())
            .map(|(key, value)| (key, value.parse().unwrap()))
            .collect();
        // (What is said twice in the file, and what only says so.)
        for key in [
            "scaleH_Factor",
            "scaleV_Factor",
            "rotate_Radians",
            "randomize",
        ] {
            numbers.remove(key);
        }
        for key in ["relAmount"] {
            numbers.remove(key);
        }
        let wanted: Vec<_> = lines.filter(|l| !l.is_empty()).map(contour).collect();
        let (mut me, drawing, layer) = me();
        let (closed, points) = shape(of);
        let fill = json!({"fill:kind": {"type": "enum", "value": "color"}});
        let path = json!({"kind": "path", "outline": outline(closed, &points), "set": fill});
        let made = me.run("art.create", json!({"within": layer, "objects": [path]}));
        let art = PrimPath::new(made["paths"][0].as_str().unwrap()).unwrap();
        let effect = json!({"objects": [art], "effect": name, "params": numbers});
        me.run("art.add_effect", effect);
        let drawn = me.drawn(&drawing, &art);
        let now: Vec<Vec<Anchor>> = drawn.iter().flat_map(anchors).collect();
        // (There the topmost is the first.)
        let now: Vec<_> = now.into_iter().rev().collect();
        assert_eq!(now.len(), wanted.len(), "{head}");
        for ((_, wanted), now) in wanted.iter().zip(&now) {
            if name == "Adobe Twirl" {
                // It puts its anchors elsewhere, on whole numbers: they are on the curve.
                let path = drawn.iter().flat_map(|p| p.segments()).collect::<Vec<_>>();
                for [at, ..] in wanted {
                    let far = path.iter().map(|s| s.nearest(*at, 1e-3).distance_sq);
                    let far = far.fold(f64::INFINITY, f64::min).sqrt();
                    assert!(far < 1.6, "{head}: {at:?} is {far} away");
                }
                continue;
            }
            same(head, wanted, now, name == "Adobe Zigzag");
        }
        count += 1;
    }
    assert!(count > 35, "{count}");
}

/// The same anchors in the same order, wherever they begin. `last`: the last one of a closed Zig
/// Zag is a little off in Illustrator.
fn same(head: &str, wanted: &[Anchor], now: &[Anchor], last: bool) {
    assert_eq!(now.len(), wanted.len(), "{head}\n{now:?}");
    let n = now.len();
    let far = |from: usize, back: bool| {
        let each = (0..n).map(|i| {
            let k = if back {
                (from + n - i) % n
            } else {
                (from + i) % n
            };
            let [at, a, b] = now[k];
            let (into, out) = if back { (b, a) } else { (a, b) };
            let w = wanted[i];
            if last && i + 1 == n {
                return (w[0].distance(at) - 1.0).max(0.0);
            }
            let all = [w[0].distance(at), w[1].distance(into), w[2].distance(out)];
            all.into_iter().fold(0.0, f64::max)
        });
        each.fold(0.0, f64::max)
    };
    let all = (0..n).flat_map(|from| [far(from, false), far(from, true)]);
    let least = all.fold(f64::INFINITY, f64::min);
    assert!(least < 0.06, "{head}: {least} away\n{now:?}\n{wanted:?}");
}

/// One step each; off is as without it; a group's effect goes by all that is in it.
#[test]
fn effects_are_added_changed_and_taken_off() {
    let (mut me, drawing, layer) = me();
    let fill = json!({"fill:kind": {"type": "enum", "value": "color"}});
    let square = |x: f64| {
        json!({"kind": "shape", "shape": "rectangle", "at": [x, 50.0], "size": [100.0, 100.0],
            "set": fill})
    };
    let group = json!({"kind": "group", "objects": [square(50.0), square(150.0)]});
    let made = me.run("art.create", json!({"within": layer, "objects": [group]}));
    let group = PrimPath::new(made["paths"][0].as_str().unwrap()).unwrap();
    let area = |me: &Me| {
        let all = me.drawn(&drawing, &group);
        use bae_vector::kurbo::Shape as _;
        let all = all.iter().map(|p| p.bounding_box());
        let r = all.reduce(|a, b| a.union(b)).unwrap();
        [r.x0, r.y0, r.x1, r.y1].map(|v| (v * 1e3).round() / 1e3)
    };
    let before = area(&me);
    assert_eq!(before, [0.0, 0.0, 200.0, 100.0]);
    let pucker = json!({"objects": [group], "effect": effects::PUCKER_BLOAT,
        "params": {"d_factor": -10.0}});
    let effect = me.run("art.add_effect", pucker)["paths"][0].clone();
    // About the middle of both: 100, 50.
    assert_eq!(area(&me), [-10.0, -5.0, 210.0, 105.0]);
    let set = json!({"effects": [effect], "params": {"d_factor": -20.0}});
    me.run("art.set_effect", set);
    assert_eq!(area(&me), [-20.0, -10.0, 220.0, 110.0]);
    me.run(
        "art.set_effect",
        json!({"effects": [effect], "enabled": false}),
    );
    assert_eq!(area(&me), before);
    me.undo();
    me.run("art.remove_effects", json!({"effects": [effect]}));
    assert_eq!(area(&me), before);
    assert!(effects::of(&me.stage, &group).is_empty());
    me.undo();
    assert_eq!(effects::of(&me.stage, &group).len(), 1);
    // The objects are what they were, and an effect is none of them.
    assert_eq!(query::artwork(&me.stage, &group).len(), 2);
    let view = me.stage.prim(&effects::of(&me.stage, &group)[0]).unwrap();
    assert_eq!(view.value("param:0001"), Some(&Value::Float(-20.0)));
}
