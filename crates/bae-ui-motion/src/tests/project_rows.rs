//! The small pictures before the names in the Project panel.

use super::*;
use crate::thumbnails::Thumbnails;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A project with `count` pictures of `size` in `dir`.
fn pictures(dir: &Path, count: usize, size: [u32; 2]) -> Harness {
    let first = dir.join("picture 0 of them.png");
    let mut file = png::Encoder::new(std::fs::File::create(&first).unwrap(), size[0], size[1]);
    file.set_color(png::ColorType::Rgb);
    let pixel = |i: u32| [(i % size[0] / 5) as u8, (i / size[0] / 3) as u8, 120];
    let pixels: Vec<u8> = (0..size[0] * size[1]).flat_map(pixel).collect();
    let mut file = file.write_header().unwrap();
    file.write_image_data(&pixels).unwrap();
    file.finish().unwrap();
    let files: Vec<_> = (0..count)
        .map(|i| {
            let path = dir.join(format!("picture {i} of them.png"));
            if i > 0 {
                std::fs::copy(&first, &path).unwrap();
            }
            json!({"path": path, "name": format!("picture {i}"), "attrs": {
                "width": {"type": "int", "value": size[0]},
                "height": {"type": "int", "value": size[1]},
                "has_audio": {"type": "bool", "value": false},
            }})
        })
        .collect();
    let mut h = Harness::new();
    h.resources.insert(Arc::new(Thumbnails::default()));
    h.run("item.import", json!({ "files": files }));
    h
}

/// Frames until every row that is seen has its picture.
fn settle(h: &Harness, panel: &mut ProjectPanel) {
    let mut patience = Patience::new(0);
    // (The files are looked for on a thread of its own first.)
    while panel.row_pictures.count() == 0 || panel.row_pictures.is_waiting() {
        h.frame("project", panel, Vec::new());
        patience.check(panel.row_pictures.count(), "the pictures of the rows");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Only the rows that are seen get one, the others when they come into sight; none is left of
/// a project that was closed.
#[test]
fn the_rows_that_are_seen_have_their_pictures() {
    let dir = tempfile::tempdir().unwrap();
    let h = pictures(dir.path(), 90, [320, 180]);
    let mut panel = ProjectPanel::default();
    h.frame("project", &mut panel, Vec::new());
    assert_eq!(panel.row_pictures.count(), 0, "nothing is waited for");
    settle(&h, &mut panel);
    let seen = panel.row_pictures.count();
    assert!((10..60).contains(&seen), "{seen}");
    scroll(&h, &mut panel, -400.0);
    // (A turn of the wheel goes on for some frames.)
    for _ in 0..30 {
        h.frame("project", &mut panel, Vec::new());
    }
    settle(&h, &mut panel);
    let now = panel.row_pictures.count();
    assert!(now > seen && now < 90, "{seen}, then {now}");
    assert!(panel.row_pictures.bytes() <= 2 << 20);
    h.session().lock().project += 1;
    h.frame("project", &mut panel, Vec::new());
    assert_eq!(panel.row_pictures.bytes(), 0);
}

fn scroll(h: &Harness, panel: &mut ProjectPanel, by: f32) {
    let wheel = Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0.0, by),
        phase: egui::TouchPhase::Move,
        modifiers: egui::Modifiers::NONE,
    };
    let over = Event::PointerMoved(pos2(300.0, 400.0));
    h.frame("project", panel, vec![over, wheel]);
}

/// What the pictures cost the window while a list of a thousand is scrolled up and down:
/// `cargo test --release -p bae-ui-motion --lib -- --ignored --nocapture a_thousand_rows`
#[test]
#[ignore = "a measurement"]
fn a_thousand_rows_go_by() {
    const FRAMES: usize = 1200;
    let dir = tempfile::tempdir().unwrap();
    let mut h = pictures(dir.path(), 1000, [1280, 720]);
    let mut middle = |pictures: bool, stops: bool| {
        let mut prefs = bae_prefs::Preferences::default();
        prefs.set("appearance.disable_thumbnails_in_project_panel", !pictures);
        (h.resources).insert(Arc::new(bae_prefs::PrefsStore::new(prefs)));
        let mut panel = ProjectPanel::default();
        h.frame("project", &mut panel, Vec::new());
        if pictures {
            settle(&h, &mut panel);
        }
        let mut times = Vec::new();
        for i in 0..FRAMES {
            let by = if i / 200 % 2 == 0 { -90.0 } else { 90.0 };
            let began = Instant::now();
            scroll(&h, &mut panel, by);
            times.push(began.elapsed().as_secs_f64() * 1000.0);
            if stops && i % 20 == 19 {
                let until = Instant::now() + Duration::from_millis(250);
                while Instant::now() < until {
                    let began = Instant::now();
                    h.frame("project", &mut panel, Vec::new());
                    times.push(began.elapsed().as_secs_f64() * 1000.0);
                    std::thread::sleep(Duration::from_millis(7));
                }
            }
        }
        let mean = times.iter().sum::<f64>() / times.len() as f64;
        times.sort_by(f64::total_cmp);
        let (half, most) = (times[times.len() / 2], times[times.len() * 99 / 100]);
        let (count, size) = (panel.row_pictures.count(), panel.row_pictures.bytes());
        println!(
            "pictures {pictures}, stops {stops}: {mean:.3} ms a frame, half of them under {half:.3}, 99 of 100 under {most:.3}; {count} pictures, {:.1} MB",
            size as f64 / 1e6
        );
        half
    };
    for stops in [false, true] {
        let mut more = Vec::new();
        for _ in 0..3 {
            let without = middle(false, stops);
            more.push(middle(true, stops) - without);
        }
        println!("stops {stops}: {more:.3?} ms more a frame");
    }
}
