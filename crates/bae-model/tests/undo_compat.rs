//! A file with undone deletes, moves and values, for another version to read (not kept).
use bae_model::{AuthorId, CommandRegistry, Project};
use serde_json::json;

#[test]
fn passes_on() {
    let (Ok(file), Ok(mode)) = (std::env::var("COMPAT_FILE"), std::env::var("COMPAT_MODE")) else {
        return;
    };
    let reg = CommandRegistry::with_builtins();
    let [me, other] = ["user:me", "user:other"].map(|a| AuthorId::new(a).unwrap());
    if mode == "write" {
        let mut project = Project::new();
        let stage = &mut project.stage;
        stage.set_names_apart(true);
        let mut run = |stage: &mut bae_model::Stage, who: &AuthorId, id: &str, p| {
            drop(reg.execute(stage, who, id, p).unwrap());
        };
        for (path, ty) in [
            ("/comps", "Folder"),
            ("/comps/c", "Comp"),
            ("/comps/c/layers", "Folder"),
        ] {
            run(
                stage,
                &me,
                "prim.create",
                json!({"path": path, "prim_type": ty}),
            );
        }
        for i in 0..20 {
            let path = format!("/comps/c/layers/l{i}");
            run(
                stage,
                &me,
                "prim.create",
                json!({"path": path, "prim_type": "Layer"}),
            );
            let v = json!({"type": "float", "value": f64::from(i)});
            run(
                stage,
                &other,
                "attr.set",
                json!({"path": path, "attr": "transform:opacity", "value": v}),
            );
        }
        for i in 0..10 {
            let path = format!("/comps/c/layers/l{i}");
            run(stage, &me, "prim.delete", json!({"path": path}));
        }
        for _ in 0..7 {
            stage.undo(&me).unwrap();
        }
        run(
            stage,
            &me,
            "prim.rename",
            json!({"path": "/comps/c/layers/l5", "name": "renamed"}),
        );
        run(
            stage,
            &other,
            "attr.set",
            json!({"path": "/comps/c/layers/renamed", "attr": "transform:opacity", "value": {"type": "float", "value": 77.0}}),
        );
        stage.undo(&me).unwrap();
        stage.redo(&me).unwrap();
        stage.undo(&me).unwrap();
        project.save_as(&file).unwrap();
        println!(
            "COMPAT {}",
            serde_json::to_string(&project.stage.flatten()).unwrap()
        );
    } else {
        let mut project = Project::open(&file).unwrap();
        println!(
            "COMPAT {}",
            serde_json::to_string(&project.stage.flatten()).unwrap()
        );
        // And goes on in it, and saves.
        let v = json!({"type": "float", "value": 5.0});
        let p = json!({"path": "/comps/c/layers/l4", "attr": "transform:opacity", "value": v});
        reg.execute(&mut project.stage, &me, "attr.set", p).unwrap();
        project.stage.undo(&me).unwrap();
        project.save().unwrap();
    }
}
