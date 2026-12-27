//! What undo costs (not kept: numbers for the pull request).
use bae_model::{AuthorId, CommandRegistry, PrimPath, Stage, SublayerId};
use serde_json::json;
use std::time::Instant;

fn scene(reg: &CommandRegistry, me: &AuthorId) -> (Stage, Vec<String>) {
    let mut stage = Stage::new();
    let run = |stage: &mut Stage, id: &str, p| drop(reg.execute(stage, me, id, p).unwrap());
    run(
        &mut stage,
        "prim.create",
        json!({"path": "/c", "prim_type": "Comp"}),
    );
    let command = reg.get("attr.set").unwrap().clone();
    let create = reg.get("prim.create").unwrap().clone();
    let mut layers = Vec::new();
    stage
        .transact(me, "scene", |tx| {
            for i in 0..1000 {
                let path = format!("/c/l{i}");
                create.run_json(tx, json!({"path": path, "prim_type": "Layer"}))?;
                for a in 0..12 {
                    let v = json!({"type": "float", "value": f64::from(a * i) + 0.5});
                    command.run_json(
                        tx,
                        json!({"path": path, "attr": format!("a{a}"), "value": v}),
                    )?;
                }
                layers.push(path);
            }
            Ok::<_, bae_model::CommandError>(())
        })
        .unwrap();
    stage.clear_undo();
    (stage, layers)
}

fn size(stage: &Stage) -> usize {
    stage
        .sublayers()
        .map(|l| l.export_snapshot().unwrap().len())
        .sum()
}

#[test]
fn what_undo_costs() {
    let reg = CommandRegistry::with_builtins();
    let me = AuthorId::new("user:me").unwrap();
    let other = AuthorId::new("user:other").unwrap();
    for agent in [false, true] {
        let (mut stage, layers) = scene(&reg, &me);
        if agent {
            let id = SublayerId::new("agent/claude").unwrap();
            stage.create_sublayer(id.clone(), 0).unwrap();
            stage.set_edit_target(&id).unwrap();
            for l in layers.iter().take(200) {
                let v = json!({"type": "float", "value": 9.0});
                let p = json!({"path": l, "attr": "a3", "value": v});
                reg.execute(
                    &mut stage,
                    &AuthorId::new("agent:claude").unwrap(),
                    "attr.set",
                    p,
                )
                .unwrap();
            }
            stage.set_edit_target(&SublayerId::root()).unwrap();
        }
        let before = size(&stage);
        let mut best = [f64::MAX; 5];
        for round in 0..5 {
            // A drag.
            let t = Instant::now();
            for i in 0..2000 {
                let v = json!({"type": "float", "value": f64::from(i + round * 7)});
                let p = json!({"path": layers[500], "attr": "a1", "value": v});
                reg.execute(&mut stage, &me, "attr.set", p).unwrap();
            }
            best[0] = best[0].min(t.elapsed().as_secs_f64() * 1e6 / 2000.0);
            // A hundred steps back.
            let t = Instant::now();
            for _ in 0..100 {
                stage.undo(&me).unwrap();
            }
            best[1] = best[1].min(t.elapsed().as_secs_f64() * 1e3);
            let t = Instant::now();
            for _ in 0..100 {
                stage.redo(&me).unwrap();
            }
            best[2] = best[2].min(t.elapsed().as_secs_f64() * 1e3);
            // Deleted and back, a hundred layers one by one.
            for l in &layers[..100] {
                reg.execute(&mut stage, &me, "prim.delete", json!({"path": l}))
                    .unwrap();
            }
            let t = Instant::now();
            for _ in 0..100 {
                stage.undo(&me).unwrap();
            }
            best[3] = best[3].min(t.elapsed().as_secs_f64() * 1e3);
        }
        let after = size(&stage);
        // With somebody else's edit since.
        for i in 0..100 {
            let v = json!({"type": "float", "value": f64::from(i)});
            let p = json!({"path": layers[i as usize], "attr": "a1", "value": v});
            reg.execute(&mut stage, &me, "attr.set", p).unwrap();
        }
        let p = json!({"path": layers[7], "attr": "a2", "value": {"type": "float", "value": 1.0}});
        reg.execute(&mut stage, &other, "attr.set", p).unwrap();
        let t = Instant::now();
        for _ in 0..100 {
            stage.undo(&me).unwrap();
        }
        best[4] = t.elapsed().as_secs_f64() * 1e3;
        assert!(stage.has_prim(&PrimPath::new(&layers[0]).unwrap()));
        println!(
            "COST agent layer {agent}: drag {:.2} us each, 100 undo {:.2} ms, 100 redo {:.2} ms, 100 deletes undone {:.2} ms, 100 undo after another's {:.2} ms, size {:.1} -> {:.1} KiB",
            best[0],
            best[1],
            best[2],
            best[3],
            best[4],
            before as f64 / 1024.0,
            after as f64 / 1024.0
        );
    }
}
