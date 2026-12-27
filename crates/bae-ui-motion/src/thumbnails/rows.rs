//! The very small pictures before the names in the Project panel's list: of the rows that are seen,
//! made when the list stands still, the ones seen last first. They are in memory only, in a few
//! large textures; those not seen for the longest time make room.

use std::collections::HashMap;
use std::hash::{Hash as _, Hasher as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bae_media::small::Small;
use bae_model::{PrimPath, PrimView, psd::LayerImage};
use bae_ui::PanelContext;
use egui::{ColorImage, Context, Rect, TextureHandle, TextureId, TextureOptions, pos2, vec2};

use super::Thumbnails;
use crate::footage_status::Snapshot;

/// Points of a picture in a row.
pub(crate) const ROOM: egui::Vec2 = vec2(24.0, 16.0);
/// Pixels of one, for a screen with two for a point.
const CELL: [usize; 2] = [48, 32];
/// Pictures side by side and on top of one another in a texture, and how many textures there are
/// at most: 8 MB.
const PAGE: [usize; 2] = [20, 16];
const PAGES: usize = 4;
const OF_PAGE: usize = PAGE[0] * PAGE[1];
/// How long the list stands still before any is made.
const STILL: Duration = Duration::from_millis(100);
/// Pictures that go to the graphics card in one frame of the panel.
const AT_ONCE: usize = 8;

/// The rows that are to have a picture, the most wanted one last, and what came of them.
#[derive(Default)]
pub(super) struct Rows {
    wanted: Mutex<Vec<Job>>,
    made: Mutex<Vec<(PrimPath, u64, Option<Small>)>>,
}

struct Job {
    item: PrimPath,
    /// What of ([`key_of`]).
    key: u64,
    file: PathBuf,
    layer: Option<LayerImage>,
    ctx: Context,
}

impl Rows {
    /// Makes the most wanted one; whether there was any.
    pub(super) fn work(&self) -> bool {
        let Some(job) = self.wanted.lock().unwrap().pop() else {
            return false;
        };
        let small = make(&job);
        self.made.lock().unwrap().push((job.item, job.key, small));
        job.ctx.request_repaint();
        true
    }
}

fn make(job: &Job) -> Option<Small> {
    let room = CELL.map(|side| side as u32);
    let whole = job.layer.is_none();
    let small = whole
        .then(|| bae_media::small::of(&job.file, room))
        .flatten();
    small.or_else(|| super::decoded(&job.file, job.layer, room))
}

/// What a picture is of: a file as it is now, or a layer in it.
fn key_of(files: &Snapshot, file: &Path, layer: Option<&LayerImage>) -> u64 {
    let mut hasher = std::hash::DefaultHasher::new();
    file.hash(&mut hasher);
    files.stamps.get(file).hash(&mut hasher);
    format!("{layer:?}").hash(&mut hasher);
    hasher.finish()
}

struct Of {
    key: u64,
    /// The [`Snapshot::generation`] the key was looked at in.
    generation: u64,
    /// The cell and the pixels of it that are used; `None`: it has no picture.
    cell: Option<(usize, [u32; 2])>,
}

#[derive(Default)]
pub(crate) struct RowPictures {
    pages: Vec<TextureHandle>,
    /// Whose picture is in each cell, and the frame of the panel it was seen in last.
    cells: Vec<(PrimPath, u64)>,
    of: HashMap<PrimPath, Of>,
    frame: u64,
    /// [`crate::session::Session::project`]
    project: u64,
    /// The rows of this frame without a picture, and since when these are the ones.
    missing: Vec<(PrimPath, u64)>,
    before: Vec<(PrimPath, u64)>,
    since: Option<Instant>,
    /// They are on their way.
    asked: bool,
}

impl RowPictures {
    /// Before the rows of a frame.
    pub(crate) fn begin(&mut self, ctx: &Context, cx: &PanelContext<'_>) {
        self.frame += 1;
        let Some(thumbnails) = cx.resources.get::<Arc<Thumbnails>>() else {
            return;
        };
        let project = crate::common::session(cx.resources).lock().project;
        if project != self.project {
            thumbnails.rows.wanted.lock().unwrap().clear();
            *self = Self {
                project,
                ..Self::default()
            };
        }
        let mut made = thumbnails.rows.made.lock().unwrap();
        let now = made.len().min(AT_ONCE);
        let now: Vec<_> = made.drain(..now).collect();
        let more = !made.is_empty();
        drop(made);
        for (item, key, small) in now {
            self.put(ctx, item, key, small);
        }
        if more {
            ctx.request_repaint();
        }
    }

    /// The picture of `item`, whose row is seen, and its size inside [`ROOM`].
    pub(crate) fn picture(
        &mut self,
        item: &PrimView<'_>,
        files: &Snapshot,
    ) -> Option<(TextureId, Rect, egui::Vec2)> {
        let path = item.path();
        if let Some(of) = self.of.get_mut(path) {
            if of.generation != files.generation {
                let file = files.files.get(path)?;
                let layer = LayerImage::from_asset(item);
                if key_of(files, file, layer.as_ref()) == of.key {
                    of.generation = files.generation;
                }
            }
            if of.generation == files.generation {
                let (cell, used) = of.cell?;
                self.cells[cell].1 = self.frame;
                let page = self.pages.get(cell / OF_PAGE)?;
                let [x, y] = corner(cell).map(|at| at as f32);
                let [width, height] = used.map(|side| side as f32);
                let all = vec2((PAGE[0] * CELL[0]) as f32, (PAGE[1] * CELL[1]) as f32);
                let uv = Rect::from_min_max(
                    pos2(x / all.x, y / all.y),
                    pos2((x + width) / all.x, (y + height) / all.y),
                );
                let fit = (ROOM.x / width).min(ROOM.y / height);
                return Some((page.id(), uv, vec2(width, height) * fit));
            }
        }
        if files.files.contains_key(path) {
            let came = self.before.iter().find(|(before, _)| before == path);
            let came = came.map_or(self.frame, |(_, came)| *came);
            self.missing.push((path.clone(), came));
        }
        None
    }

    /// After the rows of a frame: what is missing is asked for, once the list stands still and
    /// nothing plays or is rendered.
    pub(crate) fn end(&mut self, ctx: &Context, cx: &PanelContext<'_>, files: &Snapshot) {
        let missing = std::mem::take(&mut self.missing);
        let same = missing.len() == self.before.len()
            && missing.iter().zip(&self.before).all(|(a, b)| a.0 == b.0);
        // (Those that came since are no reason to begin again.)
        let fewer = !same
            && missing
                .iter()
                .all(|m| self.before.iter().any(|b| b.0 == m.0));
        self.before = missing;
        let Some(thumbnails) = cx.resources.get::<Arc<Thumbnails>>() else {
            return;
        };
        let forget = || thumbnails.rows.wanted.lock().unwrap().clear();
        if self.before.is_empty() {
            if self.asked {
                forget();
            }
            (self.since, self.asked) = (None, false);
            return;
        }
        let busy = crate::common::session(cx.resources).lock().is_playing()
            || crate::render_queue::rendering(cx.resources);
        if busy || !(same || fewer && self.asked) {
            if self.asked {
                forget();
            }
            (self.since, self.asked) = (Some(Instant::now()), false);
            if !busy {
                ctx.request_repaint_after(STILL);
            }
            return;
        }
        if self.asked {
            return;
        }
        let since = *self.since.get_or_insert_with(Instant::now);
        if let Some(left) = STILL.checked_sub(since.elapsed()).filter(|d| !d.is_zero()) {
            return ctx.request_repaint_after(left);
        }
        let mut rows: Vec<_> = self.before.iter().collect();
        // The ones that came into sight last at the end, from the top down among them.
        rows.reverse();
        rows.sort_by_key(|(_, came)| *came);
        let jobs = rows.into_iter().filter_map(|(item, _)| {
            let file = files.files.get(item)?;
            let layer = LayerImage::from_asset(&cx.stage.prim(item)?);
            Some(Job {
                item: item.clone(),
                key: key_of(files, file, layer.as_ref()),
                file: file.clone(),
                layer,
                ctx: ctx.clone(),
            })
        });
        *thumbnails.rows.wanted.lock().unwrap() = jobs.collect();
        self.asked = true;
        if let Some(worker) = thumbnails.worker() {
            // (No room: it looks for them after what it is at.)
            let _ = worker.try_send(super::Request::Wanted);
        }
    }

    /// Keeps what was made of `item`.
    fn put(&mut self, ctx: &Context, item: PrimPath, key: u64, small: Option<Small>) {
        let before = self.of.get(&item).and_then(|of| of.cell);
        let cell = small.and_then(|small| {
            let cell = match before {
                Some((cell, _)) => cell,
                None => self.free_cell(ctx)?,
            };
            let size = small.size.map(|side| side as usize);
            let picture = ColorImage::from_rgba_premultiplied(size, &small.rgba);
            let page = &mut self.pages[cell / OF_PAGE];
            page.set_partial(corner(cell), picture, TextureOptions::LINEAR);
            let mine = (item.clone(), self.frame);
            match self.cells.get_mut(cell) {
                Some(old) => *old = mine,
                None => self.cells.push(mine),
            }
            Some((cell, small.size))
        });
        let of = Of {
            key,
            // (Looked at when it is seen: the file may be another one since.)
            generation: u64::MAX,
            cell,
        };
        self.of.insert(item, of);
    }

    /// The next one, or the one of the picture not seen for the longest time.
    fn free_cell(&mut self, ctx: &Context) -> Option<usize> {
        let next = self.cells.len();
        if next < PAGES * OF_PAGE {
            if next == self.pages.len() * OF_PAGE {
                let size = [PAGE[0] * CELL[0], PAGE[1] * CELL[1]];
                let empty = ColorImage::filled(size, egui::Color32::TRANSPARENT);
                let name = format!("project rows {}", self.pages.len());
                (self.pages).push(ctx.load_texture(name, empty, TextureOptions::LINEAR));
            }
            return Some(next);
        }
        let (cell, (item, _)) = (self.cells.iter().enumerate())
            .filter(|(_, (_, seen))| *seen < self.frame)
            .min_by_key(|(_, (_, seen))| *seen)?;
        let item = item.clone();
        self.of.remove(&item);
        Some(cell)
    }

    /// What the pictures take on the graphics card.
    #[cfg(test)]
    pub(crate) fn bytes(&self) -> usize {
        self.pages.len() * OF_PAGE * CELL[0] * CELL[1] * 4
    }

    /// How many there are, and whether a row that is seen still has none.
    #[cfg(test)]
    pub(crate) fn count(&self) -> usize {
        self.of.values().filter(|of| of.cell.is_some()).count()
    }

    #[cfg(test)]
    pub(crate) fn is_waiting(&self) -> bool {
        !self.before.is_empty()
    }
}

/// Where a cell begins in its texture.
fn corner(cell: usize) -> [usize; 2] {
    let at = cell % OF_PAGE;
    [at % PAGE[0] * CELL[0], at / PAGE[0] * CELL[1]]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As many as there are cells are kept; then the one not seen for the longest time goes.
    #[test]
    fn the_picture_not_seen_for_the_longest_time_makes_room() {
        let ctx = Context::default();
        let mut rows = RowPictures::default();
        let item = |i: usize| PrimPath::new(&format!("/assets/i{i}")).unwrap();
        let small = || {
            Some(Small {
                size: [48, 27],
                rgba: vec![255; 48 * 27 * 4],
            })
        };
        let all = PAGES * OF_PAGE;
        for i in 0..all {
            rows.frame += 1;
            rows.put(&ctx, item(i), 7, small());
        }
        assert_eq!((rows.of.len(), rows.pages.len()), (all, PAGES));
        assert!(rows.bytes() <= 8 << 20);
        // The first was seen again.
        rows.frame += 1;
        rows.cells[0].1 = rows.frame;
        rows.frame += 1;
        rows.put(&ctx, item(all), 7, small());
        assert!(rows.of.contains_key(&item(0)) && !rows.of.contains_key(&item(1)));
        assert_eq!((rows.of.len(), rows.pages.len()), (all, PAGES));
        // Another picture of the same item stays where it is; one without takes no room.
        let cell = rows.of[&item(all)].cell.unwrap().0;
        rows.put(&ctx, item(all), 8, small());
        assert_eq!(rows.of[&item(all)].cell.unwrap().0, cell);
        rows.put(&ctx, item(all + 1), 7, None);
        assert_eq!(rows.cells.len(), all);
    }
}
