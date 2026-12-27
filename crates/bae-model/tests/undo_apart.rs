//! Everybody does their own: undo takes back what is still one's own work and
//! leaves what somebody else (a person or an agent) made of it since, here in
//! one app and between two computers (`docs/spec/data-model.md`, section 5).

use std::collections::{BTreeMap, HashMap, HashSet};

use bae_model::{
    AuthorId, CommandRegistry, Keyframe, PrimPath, Stage, StageEvent, SublayerId, Time, Value,
};
use serde_json::{Value as Json, json};

fn p(path: &str) -> PrimPath {
    PrimPath::new(path).unwrap()
}

fn root() -> SublayerId {
    SublayerId::root()
}

/// Two authors of one project: in one app, or each on their own computer,
/// where each hears of every step of the other at once.
struct Two {
    stages: Vec<Stage>,
    reg: CommandRegistry,
}

const WHO: [&str; 2] = ["user:a", "user:b"];

impl Two {
    fn both() -> [(&'static str, Two); 2] {
        [
            ("in one app", Two::new(1)),
            ("on two computers", Two::new(2)),
        ]
    }

    /// /c (Comp) with the layers /c/one, /c/two and /c/three, all of a third.
    fn new(computers: usize) -> Self {
        let mut two = Two {
            stages: (0..computers).map(|_| Stage::new()).collect(),
            reg: CommandRegistry::with_builtins(),
        };
        let other = AuthorId::new("user:before").unwrap();
        for (path, ty) in [
            ("/c", "Comp"),
            ("/c/one", "Layer"),
            ("/c/two", "Layer"),
            ("/c/three", "Layer"),
        ] {
            let params = json!({"path": path, "prim_type": ty});
            two.reg
                .execute(&mut two.stages[0], &other, "prim.create", params)
                .unwrap();
        }
        two.exchange();
        two
    }

    fn at(&self, who: usize) -> usize {
        who % self.stages.len()
    }

    fn exchange(&mut self) {
        if let [a, b] = &mut self.stages[..] {
            for _ in 0..2 {
                pass_on(a, b);
                pass_on(b, a);
            }
        }
    }

    /// Takes part in the edit of `who`, and tells the other.
    fn run(&mut self, who: usize, id: &str, params: Json) -> StageEvent {
        let at = self.at(who);
        let author = AuthorId::new(WHO[who]).unwrap();
        let done = self.reg.execute(&mut self.stages[at], &author, id, params);
        let event = done.unwrap_or_else(|e| panic!("{id}: {e}")).event;
        self.exchange();
        event
    }

    fn undo(&mut self, who: usize) -> Option<StageEvent> {
        let at = self.at(who);
        let event = self.stages[at].undo(&AuthorId::new(WHO[who]).unwrap());
        self.exchange();
        event
    }

    fn redo(&mut self, who: usize) -> Option<StageEvent> {
        let at = self.at(who);
        let event = self.stages[at].redo(&AuthorId::new(WHO[who]).unwrap());
        self.exchange();
        event
    }

    /// The project (which both see alike).
    fn stage(&self) -> &Stage {
        if let [a, b] = &self.stages[..] {
            let text = |s: &Stage| serde_json::to_string(&s.flatten()).unwrap();
            assert_eq!(text(a), text(b), "the two see different projects");
        }
        &self.stages[0]
    }

    fn value(&self, path: &str, attr: &str) -> Option<Value> {
        self.stage().prim(&p(path))?.value(attr).cloned()
    }

    fn number(&self, path: &str, attr: &str) -> Option<f64> {
        self.value(path, attr)?.as_f64()
    }

    fn keys(&self, path: &str, attr: &str) -> Vec<(i64, f64)> {
        let stage = self.stage();
        let prim = stage.prim(&p(path)).unwrap();
        let keys = prim.attr(attr).map(|a| a.keyframes.clone());
        keys.unwrap_or_default()
            .iter()
            .map(|(t, k)| (t.flicks(), k.value.as_f64().unwrap()))
            .collect()
    }

    fn layers(&self) -> Vec<String> {
        let layers = self.stage().children(&p("/c"));
        layers.iter().map(|l| l.name().to_owned()).collect()
    }
}

fn pass_on(from: &Stage, to: &mut Stage) {
    let has = to.sublayer(&root()).unwrap().version();
    let layer = from.sublayer(&root()).unwrap();
    let update = layer.export_updates(&has).unwrap();
    to.import_updates(&root(), &update).unwrap();
}

fn set(attr: &str, v: f64) -> Json {
    json!({"path": "/c/one", "attr": attr, "value": {"type": "float", "value": v}})
}

fn key(time: i64, v: f64) -> Json {
    let key = serde_json::to_value(Keyframe::linear(Value::Float(v))).unwrap();
    json!({"path": "/c/one", "attr": "opacity", "time": Time(time), "keyframe": key})
}

/// a 1 -> 2, b 2 -> 3, a undoes: it stays 3.
#[test]
fn a_value_somebody_else_changed_stays() {
    for (how, mut two) in Two::both() {
        two.run(0, "attr.set", set("opacity", 1.0));
        two.run(0, "attr.set", set("opacity", 2.0));
        two.run(1, "attr.set", set("opacity", 3.0));
        two.undo(0);
        assert_eq!(two.number("/c/one", "opacity"), Some(3.0), "{how}");
        two.redo(0);
        assert_eq!(two.number("/c/one", "opacity"), Some(3.0), "{how}, redone");
        two.undo(0);
        two.undo(0);
        assert_eq!(two.number("/c/one", "opacity"), Some(3.0), "{how}, all");
        two.undo(1);
        two.redo(1);
        assert_eq!(two.number("/c/one", "opacity"), Some(3.0), "{how}, b's");
    }
}

/// Of the same number it is still b's.
#[test]
fn the_same_value_by_somebody_else_is_theirs() {
    for (how, mut two) in Two::both() {
        two.run(0, "attr.set", set("opacity", 1.0));
        two.run(0, "attr.set", set("opacity", 2.0));
        two.run(1, "attr.set", set("opacity", 2.0));
        two.undo(0);
        assert_eq!(two.number("/c/one", "opacity"), Some(2.0), "{how}");
    }
}

/// b changes a's value and takes that back: it is a's again.
#[test]
fn what_somebody_else_took_back_is_ones_own_again() {
    for (how, mut two) in Two::both() {
        two.run(0, "attr.set", set("opacity", 1.0));
        two.run(0, "attr.set", set("opacity", 2.0));
        two.run(1, "attr.set", set("opacity", 3.0));
        two.undo(1);
        assert_eq!(two.number("/c/one", "opacity"), Some(2.0), "{how}");
        two.undo(0);
        assert_eq!(two.number("/c/one", "opacity"), Some(1.0), "{how}");
        two.redo(0);
        assert_eq!(two.number("/c/one", "opacity"), Some(2.0), "{how}");
    }
}

/// One's own later step on it, undone, brought b's back: that is b's.
#[test]
fn what_ones_own_undo_brought_back_of_somebody_else_stays() {
    for (how, mut two) in Two::both() {
        two.run(0, "attr.set", set("opacity", 1.0));
        two.run(0, "attr.set", set("opacity", 2.0));
        two.run(1, "attr.set", set("opacity", 3.0));
        two.run(0, "attr.set", set("opacity", 4.0));
        two.undo(0);
        assert_eq!(two.number("/c/one", "opacity"), Some(3.0), "{how}");
        two.undo(0);
        assert_eq!(two.number("/c/one", "opacity"), Some(3.0), "{how}");
    }
}

#[test]
fn keyframes_are_judged_one_by_one() {
    for (how, mut two) in Two::both() {
        for time in [10, 20, 30] {
            two.run(0, "key.set", key(time, 1.0));
        }
        two.run(1, "key.set", key(20, 5.0));
        two.run(1, "key.set", key(40, 5.0));
        for _ in 0..3 {
            two.undo(0);
        }
        let left = [(20, 5.0), (40, 5.0)];
        assert_eq!(two.keys("/c/one", "opacity"), left, "{how}");
        for _ in 0..3 {
            two.redo(0);
        }
        let all = [(10, 1.0), (20, 5.0), (30, 1.0), (40, 5.0)];
        assert_eq!(two.keys("/c/one", "opacity"), all, "{how}");
        // One b removed does not come back.
        let at = json!({"path": "/c/one", "attr": "opacity", "time": 10});
        two.run(0, "key.set", key(10, 2.0));
        two.run(1, "key.remove", at);
        two.undo(0);
        assert_eq!(two.keys("/c/one", "opacity"), all[1..], "{how}");
    }
}

/// Clearing a property and putting it back as a whole: b's part of it stays.
#[test]
fn an_attribute_put_back_as_a_whole_keeps_what_others_added() {
    for (how, mut two) in Two::both() {
        two.run(0, "key.set", key(10, 1.0));
        two.run(0, "key.set", key(20, 2.0));
        let clear = json!({"path": "/c/one", "attr": "opacity"});
        two.run(0, "attr.clear", clear);
        two.run(1, "key.set", key(20, 9.0));
        two.run(1, "key.set", key(30, 9.0));
        two.undo(0);
        let keys = [(10, 1.0), (20, 9.0), (30, 9.0)];
        assert_eq!(two.keys("/c/one", "opacity"), keys, "{how}");
    }
}

#[test]
fn an_expression_somebody_else_changed_stays() {
    for (how, mut two) in Two::both() {
        let expression =
            |source: &str| json!({"path": "/c/one", "attr": "rotation", "source": source});
        two.run(0, "attr.set", set("rotation", 7.0));
        two.run(0, "attr.set_expression", expression("time"));
        two.run(1, "attr.set_expression", expression("time * 2"));
        let source = |two: &Two| {
            let stage = two.stage();
            let prim = stage.prim(&p("/c/one")).unwrap();
            let attr = prim.attr("rotation")?;
            attr.expression.as_ref().map(|e| e.source.clone())
        };
        two.undo(0);
        assert_eq!(source(&two).as_deref(), Some("time * 2"), "{how}");
        // The number under it is a's own still.
        two.undo(0);
        assert_eq!(source(&two).as_deref(), Some("time * 2"), "{how}");
        assert_eq!(two.number("/c/one", "rotation"), None, "{how}");
    }
}

#[test]
fn a_parent_somebody_else_chose_stays() {
    for (how, mut two) in Two::both() {
        let parent = |of: &str| {
            json!({"path": "/c/one", "attr": "parent",
                   "value": {"type": "prim_ref", "value": of}})
        };
        two.run(0, "attr.set", parent("/c/two"));
        two.run(1, "attr.set", parent("/c/three"));
        two.undo(0);
        let is = two.value("/c/one", "parent");
        assert_eq!(is, Some(Value::PrimRef(p("/c/three"))), "{how}");
    }
}

fn move_to(path: &str, to: &str, index: usize) -> Json {
    json!({"from": path, "to": to, "index": index})
}

#[test]
fn a_place_somebody_else_gave_stays() {
    for (how, mut two) in Two::both() {
        two.run(0, "prim.move", move_to("/c/one", "/c/one", 2));
        assert_eq!(two.layers(), ["two", "three", "one"], "{how}");
        two.run(1, "prim.move", move_to("/c/one", "/c/one", 1));
        two.undo(0);
        assert_eq!(two.layers(), ["two", "one", "three"], "{how}");
        two.undo(1);
        assert_eq!(two.layers(), ["two", "three", "one"], "{how}");
    }
}

/// Back to where it was among the others, also when there are more by now.
#[test]
fn a_place_is_next_to_the_one_before_it() {
    for (how, mut two) in Two::both() {
        two.run(0, "prim.move", move_to("/c/two", "/c/two", 0));
        assert_eq!(two.layers(), ["two", "one", "three"], "{how}");
        for name in ["x", "y"] {
            let new = json!({"path": format!("/c/{name}"), "prim_type": "Layer", "index": 0});
            two.run(1, "prim.create", new);
        }
        two.undo(0);
        assert_eq!(two.layers(), ["y", "x", "one", "two", "three"], "{how}");
    }
}

#[test]
fn a_name_somebody_else_gave_stays() {
    for (how, mut two) in Two::both() {
        two.run(0, "prim.rename", json!({"path": "/c/one", "name": "mine"}));
        two.run(
            1,
            "prim.rename",
            json!({"path": "/c/mine", "name": "theirs"}),
        );
        two.undo(0);
        assert_eq!(two.layers(), ["theirs", "two", "three"], "{how}");
    }
}

/// The name goes back, the place b gave it stays.
#[test]
fn a_rename_taken_back_leaves_the_place() {
    for (how, mut two) in Two::both() {
        two.run(0, "prim.rename", json!({"path": "/c/one", "name": "mine"}));
        two.run(1, "prim.move", move_to("/c/mine", "/c/mine", 2));
        two.undo(0);
        assert_eq!(two.layers(), ["two", "three", "one"], "{how}");
    }
}

#[test]
fn a_layer_somebody_else_moved_away_stays_there() {
    for (how, mut two) in Two::both() {
        for comp in ["/d", "/e"] {
            let new = json!({"path": comp, "prim_type": "Comp"});
            two.run(1, "prim.create", new);
        }
        two.run(0, "prim.move", move_to("/c/one", "/d/one", 0));
        two.run(1, "prim.move", move_to("/d/one", "/e/one", 0));
        two.undo(0);
        assert!(two.stage().has_prim(&p("/e/one")), "{how}");
        assert_eq!(two.layers(), ["two", "three"], "{how}");
    }
}

/// A layer a made, that b worked on since, is not taken away with b's work;
/// it stays as a made it, not half of it.
#[test]
fn what_somebody_else_worked_on_is_not_taken_away() {
    let theirs: [(&str, Json); 3] = [
        (
            "attr.set",
            json!({"path": "/c/new", "attr": "opacity",
                   "value": {"type": "float", "value": 50.0}}),
        ),
        (
            "prim.create",
            json!({"path": "/c/new/m", "prim_type": "Mask"}),
        ),
        // It is only the parent of one of b's.
        (
            "attr.set",
            json!({"path": "/c/one", "attr": "parent",
                   "value": {"type": "prim_ref", "value": "/c/new"}}),
        ),
    ];
    for (id, params) in theirs {
        for (how, mut two) in Two::both() {
            let new = json!({"path": "/c/new", "prim_type": "Layer"});
            two.run(0, "prim.create", new);
            two.run(1, id, params.clone());
            let before = serde_json::to_value(two.stage().flatten()).unwrap();
            two.undo(0);
            let after = serde_json::to_value(two.stage().flatten()).unwrap();
            assert_eq!(after, before, "{how}: {id} {params}");
            // Without b's it goes.
            two.redo(0);
            two.undo(1);
            two.run(0, "prim.delete", json!({"path": "/c/new"}));
            two.undo(0);
            assert!(two.stage().has_prim(&p("/c/new")), "{how}: {id}");
        }
    }
}

/// A layer b deleted does not come back by a's undo of an edit, and one a
/// deleted comes back with what b did to it before.
#[test]
fn a_deleted_layer_is_whose_who_deleted_it() {
    for (how, mut two) in Two::both() {
        two.run(1, "attr.set", set("opacity", 3.0));
        two.run(0, "attr.set", set("rotation", 1.0));
        two.run(1, "prim.delete", json!({"path": "/c/one"}));
        two.undo(0);
        assert_eq!(two.layers(), ["two", "three"], "{how}");
        two.undo(1);
        assert_eq!(two.layers(), ["one", "two", "three"], "{how}");
        two.run(0, "attr.set", set("opacity", 4.0));
        two.run(1, "attr.set", set("opacity", 5.0));
        two.run(0, "prim.delete", json!({"path": "/c/one"}));
        two.undo(0);
        assert_eq!(two.number("/c/one", "opacity"), Some(5.0), "{how}");
        two.undo(0);
        assert_eq!(
            two.number("/c/one", "opacity"),
            Some(5.0),
            "{how}, and back"
        );
    }
}

/// b works on a layer while a deletes it: a's undo brings it back with that.
#[test]
fn a_layer_comes_back_with_what_somebody_else_did_meanwhile() {
    let mut two = Two::new(2);
    let [a, b] = [0, 1].map(|who| AuthorId::new(WHO[who]).unwrap());
    let [on_a, on_b] = &mut two.stages[..] else {
        unreachable!()
    };
    let delete = json!({"path": "/c/one"});
    two.reg.execute(on_a, &a, "prim.delete", delete).unwrap();
    two.reg
        .execute(on_b, &b, "attr.set", set("opacity", 5.0))
        .unwrap();
    let mask = json!({"path": "/c/one/m", "prim_type": "Mask"});
    two.reg.execute(on_b, &b, "prim.create", mask).unwrap();
    two.exchange();
    assert_eq!(two.layers(), ["two", "three"]);
    two.undo(0);
    assert_eq!(two.layers(), ["one", "two", "three"]);
    assert_eq!(two.number("/c/one", "opacity"), Some(5.0));
    assert!(two.stage().has_prim(&p("/c/one/m")));
}

/// Of a step with several places, those that are still a's go back.
#[test]
fn a_step_is_taken_back_in_part() {
    for (how, mut two) in Two::both() {
        let at = two.at(0);
        let a = AuthorId::new(WHO[0]).unwrap();
        for (attr, v) in [("opacity", 1.0), ("rotation", 1.0)] {
            two.run(0, "attr.set", set(attr, v));
        }
        let commands = ["opacity", "rotation"].map(|attr| set(attr, 2.0));
        let command = two.reg.get("attr.set").unwrap().clone();
        two.stages[at]
            .transact(&a, "both", |tx| {
                for params in commands {
                    command.run_json(tx, params)?;
                }
                Ok::<_, bae_model::CommandError>(())
            })
            .unwrap();
        two.exchange();
        two.run(1, "attr.set", set("rotation", 3.0));
        two.undo(0);
        assert_eq!(two.number("/c/one", "opacity"), Some(1.0), "{how}");
        assert_eq!(two.number("/c/one", "rotation"), Some(3.0), "{how}");
        two.redo(0);
        assert_eq!(two.number("/c/one", "opacity"), Some(2.0), "{how}");
        assert_eq!(two.number("/c/one", "rotation"), Some(3.0), "{how}");
    }
}

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Rng(0x9e37_79b9_7f4a_7c15u64.wrapping_mul(seed))
    }

    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// Two people, each on their own computer, and an agent in the app of the
/// first, which writes a sublayer of its own.
struct Crowd {
    stages: [Stage; 2],
    reg: CommandRegistry,
    /// Every value and name written is another: who wrote it, and when.
    writers: HashMap<String, (usize, usize)>,
    now: usize,
    /// When each undid what they can redo: what the others did before that is
    /// covered again by redo, as it was.
    undone: [Vec<usize>; 4],
    /// What each wrote, step by step, and what they undid of that, the next to
    /// be redone last.
    wrote: [Vec<String>; 4],
    gone: [Vec<String>; 4],
    /// All that is undone. It may be there still, in what somebody else made of
    /// it, but is nobody's to lose.
    dead: HashSet<String>,
    next: usize,
    /// Who put each prim where, the last one last.
    places: HashMap<i64, Vec<(usize, Option<i64>, usize)>>,
}

/// The last is another agent of the same name, in the app of the second: they
/// share a sublayer.
const CROWD: [&str; 4] = ["user:a", "user:b", "agent:claude", "agent:claude"];

fn proposal() -> SublayerId {
    SublayerId::new("agent/claude").unwrap()
}

/// What there is to see of a prim: its name, what it is in, and each value.
#[derive(Clone, Debug, PartialEq)]
struct Seen {
    path: PrimPath,
    within: Option<i64>,
    parts: BTreeMap<String, String>,
}

impl Crowd {
    fn new() -> Self {
        let mut stages = [Stage::new(), Stage::new()];
        for stage in &mut stages {
            stage.create_sublayer(proposal(), 0).unwrap();
        }
        Crowd {
            stages,
            reg: CommandRegistry::with_builtins(),
            writers: HashMap::new(),
            now: 0,
            undone: Default::default(),
            wrote: Default::default(),
            gone: Default::default(),
            dead: HashSet::new(),
            next: 0,
            places: HashMap::new(),
        }
    }

    fn at(who: usize) -> usize {
        who % 2
    }

    fn new_word(&mut self, who: usize) -> usize {
        self.next += 1;
        self.next + 1000 * who
    }

    /// All prims by the number they were given when made.
    fn seen(&self) -> BTreeMap<i64, Seen> {
        self.seen_at(0)
    }

    fn seen_at(&self, at: usize) -> BTreeMap<i64, Seen> {
        let stage = &self.stages[at];
        let number = |path: &PrimPath| match stage.prim(path)?.value("n") {
            Some(Value::Int(n)) => Some(*n),
            _ => None,
        };
        let mut all = BTreeMap::new();
        for path in stage.traverse() {
            let prim = stage.prim(&path).unwrap();
            let mut parts = BTreeMap::new();
            parts.insert("name".to_owned(), path.name().to_owned());
            for attr in ["opacity", "rotation"] {
                let Some(spec) = prim.attr(attr) else {
                    continue;
                };
                if let Some(v) = &spec.value {
                    parts.insert(attr.to_owned(), v.as_f64().unwrap().to_string());
                }
                if let Some(e) = &spec.expression {
                    parts.insert(format!("{attr} expression"), e.source.clone());
                }
                for (t, k) in &spec.keyframes {
                    let v = k.value.as_f64().unwrap().to_string();
                    parts.insert(format!("{attr} at {}", t.flicks()), v);
                }
            }
            let within = path.parent().and_then(|p| number(&p));
            let Some(n) = number(&path) else {
                continue;
            };
            all.insert(
                n,
                Seen {
                    path,
                    within,
                    parts,
                },
            );
        }
        all
    }

    fn exchange(&mut self, when: &str) {
        let [a, b] = &mut self.stages;
        for _ in 0..2 {
            for id in [root(), proposal()] {
                for back in [false, true] {
                    let (from, to) = if back {
                        (&mut *b, &mut *a)
                    } else {
                        (&mut *a, &mut *b)
                    };
                    let has = to.sublayer(&id).unwrap().version();
                    let update = from.sublayer(&id).unwrap().export_updates(&has).unwrap();
                    to.import_updates(&id, &update).unwrap();
                }
            }
        }
        let text = |s: &Stage| serde_json::to_string(&s.flatten()).unwrap();
        assert_eq!(text(a), text(b), "{when}: the two see different projects");
    }

    /// One random edit by `who`.
    fn edit(&mut self, who: usize, rng: &mut Rng) {
        let seen = self.seen_at(Self::at(who));
        let word = self.new_word(who);
        let pick = |rng: &mut Rng| {
            let at = rng.below(seen.len().max(1));
            seen.iter().nth(at).map(|(n, s)| (*n, s.clone()))
        };
        let attr = ["opacity", "rotation"][rng.below(2)];
        let time = Time([0, 10, 20][rng.below(3)]);
        let float = json!({"type": "float", "value": word});
        let (commands, text): (Vec<(&str, Json)>, String) = match (rng.below(16), pick(rng)) {
            (0..=2, _) | (_, None) => {
                let into = pick(rng).filter(|_| rng.below(3) > 0);
                let within = into.as_ref().map(|(n, _)| *n);
                let into = into.map_or(String::new(), |(_, s)| s.path.to_string());
                let name = format!("w{word}");
                let path = format!("{into}/{name}");
                let number = json!({"type": "int", "value": word});
                self.places
                    .insert(word as i64, vec![(who, within, self.now)]);
                let ty = ["Layer", "Folder", "Comp"][rng.below(3)];
                let make = vec![
                    ("prim.create", json!({"path": path, "prim_type": ty})),
                    (
                        "attr.set",
                        json!({"path": path, "attr": "n", "value": number}),
                    ),
                ];
                (make, name)
            }
            (3, Some((_, s))) => (
                vec![("prim.delete", json!({"path": s.path}))],
                String::new(),
            ),
            (4..=5, Some((_, s))) => {
                let name = format!("w{word}");
                let params = json!({"path": s.path, "name": name});
                (vec![("prim.rename", params)], name)
            }
            (6..=7, Some((n, s))) => {
                let (m, into) = pick(rng).unwrap();
                if s.path.is_prefix_of(&into.path) || s.within == Some(m) {
                    return;
                }
                let to = format!("{}/{}", into.path, s.path.name());
                self.places
                    .get_mut(&n)
                    .unwrap()
                    .push((who, Some(m), self.now));
                let params = json!({"from": s.path, "to": to, "index": rng.below(3)});
                (vec![("prim.move", params)], String::new())
            }
            (8..=10, Some((_, s))) => {
                let key = json!({"value": float});
                let params = json!({"path": s.path, "attr": attr, "time": time, "keyframe": key});
                (vec![("key.set", params)], word.to_string())
            }
            (11, Some((_, s))) => {
                let params = json!({"path": s.path, "attr": attr, "source": word.to_string()});
                (vec![("attr.set_expression", params)], word.to_string())
            }
            (_, Some((_, s))) => {
                let params = json!({"path": s.path, "attr": attr, "value": float});
                (vec![("attr.set", params)], word.to_string())
            }
        };
        if std::env::var("APART_SEED").is_ok() {
            println!("{who} {} does {commands:?}", CROWD[who]);
        }
        self.wrote[who].push(text.clone());
        self.gone[who].clear();
        self.writers.insert(text, (who, self.now));
        self.undone[who].clear();
        let stage = &mut self.stages[Self::at(who)];
        let own = if who >= 2 { proposal() } else { root() };
        stage.set_edit_target(&own).unwrap();
        let author = AuthorId::new(CROWD[who]).unwrap();
        let commands = commands.into_iter();
        let commands: Vec<_> = commands
            .map(|(id, params)| (self.reg.get(id).unwrap().clone(), params))
            .collect();
        let done = stage.transact(&author, "edit", |tx| {
            for (command, params) in commands {
                command.run_json(tx, params)?;
            }
            Ok::<_, bae_model::CommandError>(())
        });
        done.unwrap_or_else(|e| panic!("{e}"));
        stage.set_edit_target(&root()).unwrap();
    }

    fn undo_or_redo(&mut self, who: usize, undo: bool) -> bool {
        let author = AuthorId::new(CROWD[who]).unwrap();
        let stage = &mut self.stages[Self::at(who)];
        let done = match undo {
            true => stage.undo(&author),
            false => stage.redo(&author),
        };
        if done.is_some() {
            let (from, to) = match undo {
                true => (&mut self.wrote[who], &mut self.gone[who]),
                false => (&mut self.gone[who], &mut self.wrote[who]),
            };
            let step = from.pop().expect("a step");
            match undo {
                true => self.dead.insert(step.clone()),
                false => self.dead.remove(&step),
            };
            to.push(step);
        }
        if std::env::var("APART_SEED").is_ok() {
            let what = if undo { "undoes" } else { "redoes" };
            println!("step {}: {who} {} {what} -> {done:?}", self.now, CROWD[who]);
        }
        done.is_some()
    }

    /// Who opens the project now sees what is on the screen of the others.
    fn opens_the_same(&self) {
        let layers = self.stages[0].sublayers().map(|l| {
            let all = l.export_snapshot().unwrap();
            bae_model::Sublayer::from_snapshot(l.id().clone(), &all).unwrap()
        });
        let anew = Stage::from_sublayers(layers.collect()).unwrap();
        let text = |s: &Stage| serde_json::to_string(&s.flatten()).unwrap();
        assert_eq!(text(&anew), text(&self.stages[0]), "opened anew");
    }

    /// What `who`'s undo or redo took away of what the others did after `since`.
    fn lost(&mut self, who: usize, since: usize, before: &BTreeMap<i64, Seen>) -> Vec<String> {
        let after = self.seen();
        let mut lost = Vec::new();
        for (n, was) in before {
            let is = after.get(n);
            for (part, value) in &was.parts {
                let (whose, when) = self.writers[value];
                if self.dead.contains(value) {
                    continue;
                }
                if whose != who
                    && when >= since
                    && is.and_then(|s| s.parts.get(part)) != Some(value)
                {
                    lost.push(format!("{part} {value} of {}", CROWD[whose]));
                }
            }
            let Some(is) = is else {
                continue;
            };
            let places = self.places.get_mut(n).unwrap();
            if is.within != was.within {
                let (whose, _, when) = *places.last().unwrap();
                if whose != who && when >= since {
                    lost.push(format!("the place of {} by {}", is.path, CROWD[whose]));
                }
                let there = places.iter().rposition(|(_, p, _)| *p == is.within);
                match there {
                    Some(at) => places.truncate(at + 1),
                    None => places.push((who, is.within, self.now)),
                }
            }
        }
        lost
    }
}

fn seeds(all: std::ops::RangeInclusive<u64>) -> std::ops::RangeInclusive<u64> {
    let one = std::env::var("APART_SEED").ok();
    let one = one.and_then(|s| s.parse().ok());
    one.map_or(all, |s| s..=s)
}

/// Two people and two agents of one name edit, undo and redo as it comes:
/// nobody's undo takes away what another of them did last, and all see the same.
#[test]
fn nobodys_undo_takes_away_what_another_did() {
    let mut lost = Vec::new();
    let mut undone = 0;
    for seed in seeds(1..=100) {
        let mut rng = Rng::new(seed);
        let mut crowd = Crowd::new();
        let crew = 3 + rng.below(2);
        for step in 0..60 {
            let who = rng.below(crew);
            let what = rng.below(8);
            crowd.now = step;
            if what > 2 {
                crowd.edit(who, &mut rng);
                crowd.exchange(&format!("seed {seed}, step {step}"));
                continue;
            }
            let before = crowd.seen();
            let done = crowd.undo_or_redo(who, what < 2);
            undone += usize::from(done);
            crowd.exchange(&format!("seed {seed}, step {step}"));
            let since = match (what, done) {
                (_, false) => 0,
                (0 | 1, _) => {
                    crowd.undone[who].push(step);
                    0
                }
                _ => crowd.undone[who].pop().expect("undone before"),
            };
            for l in crowd.lost(who, since, &before) {
                lost.push(format!("seed {seed}, step {step}: {} took {l}", CROWD[who]));
            }
        }
    }
    let shown = lost.iter().take(12).cloned().collect::<Vec<_>>().join("\n");
    let n = lost.len();
    assert!(
        lost.is_empty(),
        "{n} things lost in {undone} undone or redone:\n{shown}"
    );
}

/// The same with each hearing of the other's only now and then: all see the
/// same again after every exchange, also who opens the project then.
#[test]
fn all_see_the_same_after_undoing_apart() {
    for seed in seeds(1..=100) {
        let mut rng = Rng::new(seed);
        let mut crowd = Crowd::new();
        for step in 0..80 {
            let who = rng.below(4);
            crowd.now = step;
            match rng.below(9) {
                what @ 0..=2 => _ = crowd.undo_or_redo(who, what < 2),
                3 => {
                    crowd.exchange(&format!("seed {seed}, step {step}"));
                    crowd.opens_the_same();
                }
                _ => crowd.edit(who, &mut rng),
            }
        }
        crowd.exchange(&format!("seed {seed}, at the end"));
        crowd.opens_the_same();
    }
}

/// One property of one layer, edited by three in one app, who undo and redo in
/// any order, also single steps out of the middle: it is always as if the steps
/// that are undone had never been.
#[test]
fn an_undone_step_might_never_have_been() {
    #[derive(Clone)]
    struct Step {
        who: usize,
        /// What it wrote: the part and what of it.
        part: usize,
        wrote: Option<f64>,
        live: bool,
        id: u64,
        /// It took this one of the agent's back.
        took: Option<usize>,
    }
    for seed in seeds(1..=300) {
        let mut rng = Rng::new(seed);
        let reg = CommandRegistry::with_builtins();
        let mut stage = Stage::new();
        let who = ["user:a", "user:b", "agent:claude"].map(|w| AuthorId::new(w).unwrap());
        let layer = json!({"path": "/one", "prim_type": "Layer"});
        reg.execute(&mut stage, &who[0], "prim.create", layer)
            .unwrap();
        stage.clear_undo();
        let mut steps: Vec<Step> = Vec::new();
        // What each can redo, the next one last; the steps as they are in `steps`.
        let mut undone: [Vec<usize>; 3] = Default::default();
        for step in 0..60 {
            let me = rng.below(3);
            let mine = |s: &Step| s.who == me && s.live;
            match rng.below(9) {
                0 | 1 => {
                    let last = steps.iter().rposition(mine);
                    assert_eq!(stage.undo(&who[me]).is_some(), last.is_some());
                    if let Some(last) = last {
                        steps[last].live = false;
                        undone[me].push(last);
                        if let Some(took) = steps[last].took {
                            steps[took].live = true;
                            steps[took].who = 2;
                        }
                    }
                }
                2 => {
                    let next = undone[me].pop();
                    let took = next.and_then(|next| steps[next].took);
                    let there = took.is_none_or(|took| steps[took].live);
                    let done = stage.redo(&who[me]).is_some();
                    assert_eq!(done, next.is_some() && there);
                    if let Some(next) = next.filter(|_| there) {
                        steps[next].live = true;
                    }
                    if let Some(took) = took.filter(|_| there) {
                        steps[took].live = false;
                        steps[took].who = 3;
                    }
                }
                // One of the agent's is taken back by the second.
                3 => {
                    let agents: Vec<usize> = (0..steps.len())
                        .filter(|i| steps[*i].who == 2 && steps[*i].live)
                        .collect();
                    if let Some(&at) = agents.get(rng.below(agents.len().max(1))) {
                        let id = steps[at].id;
                        assert!(stage.undo_step(&who[1], "Take Back", &who[2], id).is_some());
                        assert!(stage.undo_step(&who[1], "Take Back", &who[2], id).is_none());
                        steps[at].live = false;
                        steps[at].who = 3;
                        steps.push(Step {
                            who: 1,
                            part: 9,
                            wrote: None,
                            live: true,
                            id: 0,
                            took: Some(at),
                        });
                        undone[1].clear();
                    }
                }
                _ => {
                    let v = f64::from(step);
                    let part = rng.below(4);
                    let now = |steps: &[Step]| {
                        let last = steps.iter().rfind(|s| s.live && s.part == part);
                        last.and_then(|s| s.wrote)
                    };
                    let removes = part == 3 && now(&steps).is_some() && rng.below(2) == 0;
                    let time = [10, 20][part % 2];
                    let at = json!({"path": "/one", "attr": "x", "time": time});
                    let key = serde_json::to_value(Keyframe::linear(Value::Float(v))).unwrap();
                    let (id, params) = match part {
                        0 => (
                            "attr.set",
                            json!({"path": "/one", "attr": "x", "value": {"type": "float", "value": v}}),
                        ),
                        1 => (
                            "attr.set_expression",
                            json!({"path": "/one", "attr": "x", "source": v.to_string()}),
                        ),
                        _ if removes => ("key.remove", at),
                        _ => {
                            let mut set = at;
                            set["keyframe"] = key;
                            ("key.set", set)
                        }
                    };
                    reg.execute(&mut stage, &who[me], id, params).unwrap();
                    steps.push(Step {
                        who: me,
                        part,
                        wrote: (!removes).then_some(v),
                        live: true,
                        id: stage.undo_steps(&who[me]).last().unwrap(),
                        took: None,
                    });
                    undone[me].clear();
                }
            }
            let expected = [0, 1, 2, 3].map(|part| {
                let last = steps.iter().rfind(|s| s.live && s.part == part);
                last.and_then(|s| s.wrote)
            });
            let prim = stage.prim(&p("/one")).unwrap();
            let is = prim.attr("x").cloned().unwrap_or_default();
            let key = |t| is.keyframes.get(&Time(t))?.value.as_f64();
            let value = is.value.as_ref().and_then(Value::as_f64);
            let expression = is.expression.as_ref().map(|e| e.source.parse().unwrap());
            let is = [value, expression, key(10), key(20)];
            assert_eq!(is, expected, "seed {seed}, step {step}");
        }
    }
}

/// A step of the agent the user takes back from the middle: a step of the user,
/// whose undo gives it back, and that the agent cannot redo.
#[test]
fn a_step_taken_out_is_a_step_of_who_took_it() {
    let mut two = Two::new(1);
    let [a, b] = [0, 1].map(|who| AuthorId::new(WHO[who]).unwrap());
    two.run(1, "attr.set", set("opacity", 1.0));
    let step = two.stages[0].undo_steps(&b).last().unwrap();
    two.run(1, "attr.set", set("rotation", 1.0));
    two.run(0, "attr.set", set("x", 1.0));
    let event = two.stages[0].undo_step(&a, "Take Back", &b, step).unwrap();
    assert_eq!(event.author.as_ref(), Some(&a));
    assert_eq!(two.number("/c/one", "opacity"), None);
    assert_eq!(two.number("/c/one", "rotation"), Some(1.0));
    assert_eq!(two.stages[0].undo_label(&a), Some("Take Back"));
    assert!(!two.stages[0].can_redo(&b));
    two.undo(0);
    assert_eq!(two.number("/c/one", "opacity"), Some(1.0));
    assert_eq!(two.number("/c/one", "x"), Some(1.0));
    // It is the agent's again, where it was among its steps.
    let steps: Vec<_> = two.stages[0].steps_by(&b).collect();
    assert_eq!(steps[0], (step, "Set Value"));
    assert_eq!(steps.len(), 2);
    two.redo(0);
    assert_eq!(two.number("/c/one", "opacity"), None);
    two.undo(0);
    two.undo(1);
    assert_eq!(two.number("/c/one", "rotation"), None);
    two.undo(1);
    assert_eq!(two.number("/c/one", "opacity"), None);
}

/// An agent's sublayer turned off: the project is as if the agent had done
/// nothing, and what the user changes then does not go under it again.
#[test]
fn a_hidden_proposal_is_not_there() {
    let reg = CommandRegistry::with_builtins();
    let mut stage = Stage::new();
    stage.create_sublayer(proposal(), 0).unwrap();
    let [me, agent] = ["user:a", "agent:claude"].map(|a| AuthorId::new(a).unwrap());
    let run = |stage: &mut Stage, who: &AuthorId, id: &str, params: Json| {
        let own = if who.is_agent() { proposal() } else { root() };
        stage.set_edit_target(&own).unwrap();
        reg.execute(stage, who, id, params).unwrap();
        stage.set_edit_target(&root()).unwrap();
    };
    let layer = |path: &str| json!({"path": path, "prim_type": "Layer"});
    let value = |path: &str, v: f64| json!({"path": path, "attr": "x", "value": {"type": "float", "value": v}});
    let is = |stage: &Stage, path: &str| stage.prim(&p(path))?.value("x")?.as_f64();
    for path in ["/a", "/b"] {
        run(&mut stage, &me, "prim.create", layer(path));
        run(&mut stage, &me, "attr.set", value(path, 1.0));
        run(&mut stage, &agent, "attr.set", value(path, 2.0));
    }
    run(&mut stage, &agent, "prim.create", layer("/new"));
    assert!(
        stage.hide_sublayer(&root(), true).is_none(),
        "the user's own"
    );
    let event = stage.hide_sublayer(&proposal(), true).unwrap();
    assert_eq!(event.origin, bae_model::EventOrigin::Stack);
    assert!(stage.hide_sublayer(&proposal(), true).is_none());
    assert_eq!([is(&stage, "/a"), is(&stage, "/b")], [Some(1.0); 2]);
    assert_eq!(stage.traverse(), [p("/a"), p("/b")]);
    let copies = [stage.reading_copy(), stage.snapshot_reader()().unwrap()];
    for copy in copies {
        assert_eq!(copy.traverse(), stage.traverse());
        assert_eq!(is(&copy, "/a"), Some(1.0));
    }
    // It is saved all the same.
    assert_eq!(stage.layer_stack().len(), 2);
    run(&mut stage, &me, "attr.set", value("/a", 3.0));
    assert_eq!(is(&stage, "/a"), Some(3.0));
    stage.hide_sublayer(&proposal(), false).unwrap();
    assert_eq!([is(&stage, "/a"), is(&stage, "/b")], [Some(3.0), Some(2.0)]);
    assert!(stage.has_prim(&p("/new")));
    stage.undo(&me).unwrap();
    assert_eq!(is(&stage, "/a"), Some(2.0));
}
