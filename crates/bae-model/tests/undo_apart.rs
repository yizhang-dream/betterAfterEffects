//! Everybody does their own: undo takes back what is still one's own work and
//! leaves what somebody else (a person or an agent) made of it since, here in
//! one app and between two computers (`docs/spec/data-model.md`, section 5).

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
        [("in one app", Two::new(1)), ("on two computers", Two::new(2))]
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
        assert_eq!(two.number("/c/one", "opacity"), Some(5.0), "{how}, and back");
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
