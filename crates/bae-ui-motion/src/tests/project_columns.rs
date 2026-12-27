//! The columns of the Project panel's list.

use super::*;

/// A frame of the panel, and what it draws.
fn drawn(
    h: &Harness,
    panel: &mut ProjectPanel,
    events: Vec<Event>,
) -> Vec<egui::epaint::ClippedShape> {
    let mut requests = PanelRequests::default();
    let id = PanelId::new("project");
    let raw = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(700.0, 900.0))),
        events,
        ..Default::default()
    };
    let mut out = h.ctx.run_ui(raw, |ui| {
        let (stage, author, resources) = (&h.stage, &h.author, &h.resources);
        let mut cx = PanelContext::new(&id, "project", stage, author, resources, &mut requests);
        panel.ui(ui, &mut cx);
    });
    out.textures_delta.clear();
    out.shapes
}

/// Where each text that begins with `with` is, and where it is cut off.
fn texts(shapes: &[egui::epaint::ClippedShape], with: &str) -> Vec<(String, Rect, Rect)> {
    let text = |s: &egui::epaint::ClippedShape| match &s.shape {
        egui::Shape::Text(t) if t.galley.text().starts_with(with) => {
            let place = t.galley.rect.translate(t.pos.to_vec2());
            Some((t.galley.text().to_owned(), place, s.clip_rect))
        }
        _ => None,
    };
    shapes.iter().filter_map(text).collect()
}

/// Folders 60 deep: each goes on as far as the one before, and nothing of a name's column is
/// over the next one (it was over Type). The column is dragged wider, and stays so.
#[test]
fn names_deep_in_folders_stay_in_their_column() {
    let mut h = Harness::new();
    let mut parent = json!(null);
    for i in 1..=60 {
        let folder = json!({"name": format!("Level {i}"), "parent": parent});
        parent = h.run("folder.create", folder)["path"].clone();
    }
    let mut panel = ProjectPanel::default();
    drawn(&h, &mut panel, Vec::new());
    let shapes = drawn(&h, &mut panel, Vec::new());
    let of_type = texts(&shapes, "Type")[0].1.left();
    let names = texts(&shapes, "Level");
    assert!(names.len() > 3, "{}", names.len());
    for pair in names.windows(2) {
        assert!(
            (pair[1].1.left() - pair[0].1.left() - 19.0).abs() < 0.1,
            "{pair:?}"
        );
    }
    for (name, _, cut) in &names {
        assert!(
            cut.right() < of_type,
            "{name} up to {}, Type is at {of_type}",
            cut.right()
        );
    }

    // By the edge of the header, 200 points.
    let label = texts(&shapes, "Name")[0].1;
    let edge = names[0].2.right() + 1.0;
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let from = pos2(edge, label.center().y);
    let to = from + vec2(200.0, 0.0);
    drawn(&h, &mut panel, vec![Event::PointerMoved(from)]);
    drawn(&h, &mut panel, vec![button(from, true)]);
    drawn(
        &h,
        &mut panel,
        vec![Event::PointerMoved(from + vec2(90.0, 0.0))],
    );
    drawn(&h, &mut panel, vec![Event::PointerMoved(to)]);
    drawn(&h, &mut panel, vec![button(to, false)]);
    let shapes = drawn(&h, &mut panel, Vec::new());
    let moved = texts(&shapes, "Type")[0].1.left() - of_type;
    assert!((moved - 200.0).abs() < 1.0, "{moved}");
    assert!(texts(&shapes, "Level").len() > names.len() + 5);
    let width = panel.save_state().unwrap()["widths"]["Name"]
        .as_f64()
        .unwrap();
    assert!((width - 303.0).abs() < 1.0, "{width}");
}
