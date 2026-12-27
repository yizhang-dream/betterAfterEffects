//! The picture of a project item, drawn as a layer of it is: a composition at its poster time,
//! footage at its first frame, what a sound looks like; and what its file says of itself.
//!
//! Only the item that is selected last is wanted: one that is asked for takes the place of the one
//! before, and what was being made of that is thrown away.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bae_media::{AlphaMode, MediaLibrary, OpenOptions, SampleType};
use bae_model::{Change, PrimPath, Stage, Time, Value};
use bae_motion::query;
use bae_render::eval::EvaluatorFrames;
use bae_render::{
    AnimEvaluator, CompEvaluator as _, OutputAlpha, RenderPurpose, RenderRequest, Renderer,
    Resolution,
};
use bae_ui::PanelContext;
use egui::{ColorImage, Context, TextureHandle};
use serde_json::json;

use super::Thumbnails;
use crate::gpu_preview::{PreviewEffects, PreviewSources};
use crate::item_icon::Media;

/// Points of the picture in the Project panel (AE 26).
pub(crate) const SIZE: [u32; 2] = [114, 64];
/// Pictures that are kept.
const KEPT: usize = 12;
/// How long an item stays selected before its picture is made, and how long the project stays as
/// it is before a picture of it is made again.
const SELECTED: Duration = Duration::from_millis(80);
const UNCHANGED: Duration = Duration::from_millis(1500);
/// When to try again what could not be made now.
const LATER: Duration = Duration::from_secs(1);

/// Work of which only the last that was asked for is wanted.
pub(crate) struct Latest<J, R> {
    newest: AtomicU64,
    next: Mutex<Option<(u64, J)>>,
    made: Mutex<Option<(u64, R)>>,
}

impl<J, R> Default for Latest<J, R> {
    fn default() -> Self {
        Self {
            newest: AtomicU64::new(0),
            next: Mutex::new(None),
            made: Mutex::new(None),
        }
    }
}

impl<J, R> Latest<J, R> {
    /// Wants `job` and nothing that was asked for before; its number.
    fn ask(&self, job: J) -> u64 {
        let number = self.forget();
        *self.next.lock().unwrap() = Some((number, job));
        number
    }

    /// Wants nothing any more.
    fn forget(&self) -> u64 {
        *self.next.lock().unwrap() = None;
        self.newest.fetch_add(1, Ordering::AcqRel) + 1
    }

    /// What was made of the job `number`.
    fn take(&self, number: u64) -> Option<R> {
        let mut made = self.made.lock().unwrap();
        made.take_if(|(n, _)| *n == number).map(|(_, r)| r)
    }

    /// Works until nothing is wanted. `make` asks now and then whether its job still is.
    pub(super) fn work(&self, make: impl Fn(J, &dyn Fn() -> bool) -> R) {
        loop {
            // (Not in the pattern: it would be locked while it works.)
            let next = self.next.lock().unwrap().take();
            let Some((number, job)) = next else {
                return;
            };
            let wanted = || self.newest.load(Ordering::Acquire) == number;
            let result = make(job, &wanted);
            if wanted() {
                *self.made.lock().unwrap() = Some((number, result));
            }
        }
    }
}

/// `None`: it could not be made now.
pub(super) type Wanted = Latest<Job, Option<Made>>;

pub(crate) struct Job {
    item: PrimPath,
    stage: Box<dyn FnOnce() -> bae_model::Result<Stage> + Send>,
    files: Arc<HashMap<PrimPath, PathBuf>>,
    library: Arc<MediaLibrary>,
    /// `None`: the picture there is still holds, or none is to be shown.
    renderer: Option<Arc<Mutex<Renderer>>>,
    sources: Option<PreviewSources>,
    effects: Option<PreviewEffects>,
    /// At least so many pixels.
    size: [u32; 2],
    ctx: Context,
}

/// What came of a [`Job`].
pub(crate) struct Made {
    picture: Option<Picture>,
    facts: Facts,
    /// What the picture is of: the item and all it shows.
    of: HashSet<PrimPath>,
}

enum Picture {
    Image(ColorImage),
    /// The lowest and highest sample of each part of a sound.
    Sound(Vec<[f32; 2]>),
}

/// How often an item is used, and what its file says.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Facts {
    pub uses: usize,
    /// Bits of a channel, whether they are floats, and what the alpha channel is.
    pub colors: Option<(u8, bool, AlphaMode)>,
    pub codec: Option<String>,
    /// Samples of a second, their bits (where the file says it) and the channels.
    pub sound: Option<(u32, Option<u32>, u16)>,
}

/// A picture as the panel has it.
pub(crate) enum Shown {
    Image(TextureHandle),
    Sound(Vec<[f32; 2]>),
}

struct Kept {
    item: PrimPath,
    revision: u64,
    /// [`crate::footage_status::Snapshot::generation`]
    files: u64,
    /// Whether a picture was asked for; `shown` is `None` where there is none.
    drawn: bool,
    shown: Option<Shown>,
    facts: Facts,
    of: HashSet<PrimPath>,
}

#[derive(PartialEq)]
struct Asked {
    item: PrimPath,
    revision: u64,
    files: u64,
    drawn: bool,
}

/// The pictures of the items that were selected last, and the one that is on its way.
#[derive(Default)]
pub(crate) struct Pictures {
    kept: Vec<Kept>,
    asked: Option<(u64, Asked)>,
    /// The item and the revision that are to be looked at, and since when.
    since: Option<(PrimPath, u64, Instant)>,
}

impl Pictures {
    /// What there is of `item` now. What is missing is asked for: at once when it was not there,
    /// and after a change of the project when nothing has changed for a while; not as long as
    /// something plays or is rendered. `picture`: whether one is to be shown.
    pub(crate) fn of(
        &mut self,
        ctx: &Context,
        cx: &PanelContext<'_>,
        item: &PrimPath,
        picture: bool,
    ) -> Option<(Option<&Shown>, &Facts)> {
        let thumbnails = cx.resources.get::<Arc<Thumbnails>>()?;
        let stage = cx.stage;
        let files = crate::footage_status::FootageStatus::shared(ctx).latest();
        self.take(ctx, thumbnails);
        if self.asked.as_ref().is_some_and(|(_, a)| a.item != *item) {
            thumbnails.item.forget();
            self.asked = None;
        }
        let kept = self.kept.iter_mut().find(|k| k.item == *item);
        let known = kept.is_some();
        // Whether all of it still holds, and whether its picture does.
        let (mut holds, mut picture_holds) = (false, false);
        if let Some(kept) = kept {
            // (The project's settings are at the root.)
            let seen = |change: &Change| {
                let path = change.path();
                path.is_root() || kept.of.iter().any(|o| o == path || o.is_ancestor_of(path))
            };
            picture_holds = kept.files == files.generation
                && (kept.drawn || !picture)
                && stage.holds_since(kept.revision, seen);
            // How often it is used is another number when layers come, go or show something else.
            let used = |change: &Change| match change {
                Change::AttrChanged { attr, .. } => attr == "source",
                _ => true,
            };
            holds = picture_holds && stage.holds_since(kept.revision, used);
            if holds {
                kept.revision = stage.revision();
            }
        }
        if !holds {
            let drawn = picture && !picture_holds;
            self.ask(ctx, cx, thumbnails, item, files.as_ref(), drawn, known);
        }
        let kept = self.kept.iter().find(|k| k.item == *item)?;
        Some((kept.shown.as_ref().filter(|_| picture), &kept.facts))
    }

    #[allow(clippy::too_many_arguments)]
    fn ask(
        &mut self,
        ctx: &Context,
        cx: &PanelContext<'_>,
        thumbnails: &Thumbnails,
        item: &PrimPath,
        files: &crate::footage_status::Snapshot,
        drawn: bool,
        known: bool,
    ) {
        let revision = cx.stage.revision();
        let asked = Asked {
            item: item.clone(),
            revision,
            files: files.generation,
            drawn,
        };
        if self.asked.as_ref().is_some_and(|(_, a)| *a == asked) {
            return;
        }
        let now = Instant::now();
        let since = match &self.since {
            Some((of, at, since)) if of == item && *at == revision => *since,
            _ => {
                self.since = Some((item.clone(), revision, now));
                now
            }
        };
        let due = since + if known { UNCHANGED } else { SELECTED };
        if now < due {
            return ctx.request_repaint_after(due - now);
        }
        if crate::common::session(cx.resources).lock().is_playing()
            || crate::render_queue::rendering(cx.resources)
            || ctx.input(|i| i.pointer.any_down())
        {
            // (Something is drawn again when that is over.)
            return;
        }
        let renderer = match drawn {
            true => crate::vision_bake::renderer(cx).map(Some),
            false => Ok(None),
        };
        let library = crate::media_library::shared(cx.resources);
        let (Ok(renderer), Some(library), Some(worker)) = (renderer, library, thumbnails.worker())
        else {
            // It is being warmed up.
            return ctx.request_repaint_after(LATER);
        };
        let scale = ctx.pixels_per_point().clamp(1.0, 2.0);
        let number = thumbnails.item.ask(Job {
            item: item.clone(),
            stage: cx.stage.snapshot_reader(),
            files: files.files.clone(),
            library,
            renderer,
            sources: cx.resources.get::<PreviewSources>().cloned(),
            effects: cx.resources.get::<PreviewEffects>().cloned(),
            size: SIZE.map(|s| (s as f32 * scale).ceil() as u32),
            ctx: ctx.clone(),
        });
        // (No room: it looks for this after what it is at.)
        let _ = worker.try_send(super::Request::Wanted);
        self.asked = Some((number, asked));
    }

    /// Takes what came of what was asked for.
    fn take(&mut self, ctx: &Context, thumbnails: &Thumbnails) {
        let Some(number) = self.asked.as_ref().map(|(number, _)| *number) else {
            return;
        };
        let Some(made) = thumbnails.item.take(number) else {
            return;
        };
        let Some((_, asked)) = self.asked.take() else {
            return;
        };
        let Some(made) = made else {
            self.since = Some((asked.item, asked.revision, Instant::now() + LATER));
            return;
        };
        let shown = made.picture.map(|picture| match picture {
            Picture::Image(image) => {
                let options = egui::TextureOptions::LINEAR;
                Shown::Image(ctx.load_texture("project thumbnail", image, options))
            }
            Picture::Sound(peaks) => Shown::Sound(peaks),
        });
        let before = self.kept.iter().position(|k| k.item == asked.item);
        let before = before.map(|i| self.kept.remove(i));
        self.kept.push(Kept {
            item: asked.item,
            revision: asked.revision,
            files: asked.files,
            drawn: asked.drawn || before.as_ref().is_some_and(|b| b.drawn),
            shown: match asked.drawn {
                true => shown,
                false => before.and_then(|b| b.shown),
            },
            facts: made.facts,
            of: made.of,
        });
        let over = self.kept.len().saturating_sub(KEPT);
        self.kept.drain(..over);
    }
}

/// On the worker.
pub(super) fn make(job: Job, wanted: &dyn Fn() -> bool) -> Option<Made> {
    let ctx = job.ctx.clone();
    let made = make_it(job, wanted);
    ctx.request_repaint();
    made
}

fn make_it(job: Job, wanted: &dyn Fn() -> bool) -> Option<Made> {
    let mut stage = (job.stage)().ok()?;
    if !wanted() {
        return None;
    }
    let mut facts = Facts {
        uses: crate::dialogs::delete_items::usage(&stage, &job.item).0,
        ..Facts::default()
    };
    let of = shown_in(&stage, &job.item);
    let media = match crate::project::item_kind(&stage, &job.item)? {
        crate::project::ItemKind::Comp => None,
        // (It has nothing to show, but it is found without asking again.)
        crate::project::ItemKind::Folder => Some(Media::Data),
        _ => Some(Media::of(&stage.prim(&job.item)?)),
    };
    let file = job.files.get(&job.item);
    if let Some(file) = file
        && let Ok(source) = job.library.source_info(file, &OpenOptions::default())
    {
        facts.read(&source.info);
    }
    let picture = match (media, job.renderer) {
        (_, None) => None,
        (Some(Media::Sound), _) => {
            let peaks = file.and_then(|file| sound(file, job.size[0], wanted));
            peaks.map(Picture::Sound)
        }
        // They have only their icon; a solid is drawn by its colour.
        (Some(Media::Solid(_) | Media::Data | Media::Placeholder), _) => None,
        (Some(_), _) if file.is_none() => None,
        (media, Some(renderer)) => {
            let comp = match media {
                None => Some(job.item.clone()),
                Some(_) => comp_of(&mut stage, &job.item),
            };
            // Someone else may draw with it (a freeze takes minutes): later.
            let mut renderer = renderer.try_lock().ok()?;
            if let Some(sources) = &job.sources {
                for source in sources.0.snapshot().iter() {
                    renderer.providers_mut().register(source.item().clone());
                }
            }
            if let Some(effects) = &job.effects {
                renderer.sync_effects(&effects.0);
            }
            let mut evaluator = AnimEvaluator::new(None).with_purpose(RenderPurpose::Preview);
            evaluator.set_preview_files(job.files.clone());
            let drawn = comp.map(|comp| {
                let evaluator = &mut evaluator;
                frame(&mut renderer, evaluator, &stage, &comp, job.size, wanted)
            });
            match drawn {
                Some(Ok(image)) => Some(Picture::Image(image)),
                Some(Err(None)) => return None,
                Some(Err(Some(error))) => {
                    tracing::debug!("no picture of {}: {error}", job.item);
                    None
                }
                None => None,
            }
        }
    };
    Some(Made { picture, facts, of })
}

impl Facts {
    fn read(&mut self, info: &bae_media::MediaInfo) {
        if let Some(video) = &info.video {
            let float = video.sample_type != SampleType::UInt;
            self.colors = Some((video.bit_depth, float, video.alpha));
            self.codec = Some(video.codec.clone());
        }
        if let Some(sound) = info.audio.first() {
            let samples = sound.codec.strip_prefix("pcm_");
            let digits = |of: &str| of.chars().filter(char::is_ascii_digit).collect::<String>();
            let bits = samples.and_then(|of| digits(of).parse().ok());
            self.sound = Some((sound.sample_rate, bits, sound.channels));
            if self.codec.is_none() && samples.is_none() {
                self.codec = Some(sound.codec.clone());
            }
        }
    }
}

/// `item` and all that is seen in it.
fn shown_in(stage: &Stage, item: &PrimPath) -> HashSet<PrimPath> {
    let mut all = HashSet::new();
    let mut next = vec![item.clone()];
    while let Some(item) = next.pop() {
        if all.contains(&item) {
            continue;
        }
        if query::comp_info(stage, &item).is_some() {
            for layer in query::comp_layers(stage, &item) {
                let layer = stage.prim(&layer);
                next.extend(layer.and_then(|l| l.value("source")?.as_prim_ref().cloned()));
            }
        }
        all.insert(item);
    }
    all
}

/// A composition of the size of the footage `item` with one layer of it, in the worker's own
/// copy of the project: drawn like that it looks as in every other one.
fn comp_of(stage: &mut Stage, item: &PrimPath) -> Option<PrimPath> {
    let view = stage.prim(item)?;
    let number = |attr: &str| view.value(attr).and_then(Value::as_f64);
    let comp = json!({
        "name": "Thumbnail",
        "width": number("width").filter(|w| *w >= 1.0)?.max(4.0) as u32,
        "height": number("height").filter(|h| *h >= 1.0)?.max(4.0) as u32,
        "pixel_aspect": number("pixel_aspect").filter(|p| *p > 0.0).unwrap_or(1.0),
        "duration": Time::from_seconds(1.0),
    });
    let author = bae_model::AuthorId::new("user:thumbnail").ok()?;
    let mut commands = bae_model::CommandRegistry::with_builtins();
    bae_motion::register_commands(&mut commands);
    let before: HashSet<PrimPath> = query::comps(stage).into_iter().collect();
    let made = commands.execute(stage, &author, "comp.create", comp);
    made.inspect_err(|e| tracing::debug!("no comp for a picture: {e}"))
        .ok()?;
    let comp = query::comps(stage)
        .into_iter()
        .find(|c| !before.contains(c))?;
    let layer = json!({"comp": comp, "kind": "footage", "source": item});
    let made = commands.execute(stage, &author, "layer.create", layer);
    made.inspect_err(|e| tracing::debug!("no layer for a picture: {e}"))
        .ok()?;
    Some(comp)
}

/// `comp` at its poster time, at least of `size`. `Err(None)`: not wanted any more, or not ready.
fn frame(
    renderer: &mut Renderer,
    evaluator: &mut AnimEvaluator,
    stage: &Stage,
    comp: &PrimPath,
    size: [u32; 2],
    wanted: &dyn Fn() -> bool,
) -> Result<ColorImage, Option<String>> {
    let failed = |e: bae_render::RenderError| Some(e.to_string());
    let info = query::comp_info(stage, comp).ok_or(None)?;
    let poster = stage
        .prim(comp)
        .and_then(|c| c.value("poster_time")?.as_time());
    let last = info.duration - info.frame_rate.frame_to_time(1);
    let time = poster.unwrap_or(Time::ZERO).min(last).max(Time::ZERO);
    // The smallest of AE's resolutions that is large enough.
    let factor = (info.width / size[0]).min(info.height / size[1]).max(1);
    let request = RenderRequest {
        resolution: Resolution::Custom(factor),
        purpose: RenderPurpose::Preview,
        depth: bae_render::BitDepth::of_bits(bae_motion::project_settings::bit_depth(stage)),
        ..RenderRequest::default()
    };
    let samples = Arc::new(bae_anim::ImageSamples::new());
    evaluator.set_image_samples(Some(samples.clone()));
    let began = Instant::now();
    let frame = loop {
        samples.clear();
        let mut scene = evaluator.evaluate(stage, comp, time).map_err(failed)?;
        for _ in 0..bae_anim::SAMPLE_ROUNDS {
            if !samples.has_requests() || !wanted() {
                break;
            }
            let mut frames = EvaluatorFrames {
                stage,
                evaluator: &mut *evaluator,
            };
            renderer
                .read_samples(&samples, &scene, &request, Some(&mut frames))
                .map_err(failed)?;
            renderer.wait_samples(&samples).map_err(failed)?;
            scene = evaluator.evaluate(stage, comp, time).map_err(failed)?;
        }
        if !wanted() {
            return Err(None);
        }
        let mut frames = EvaluatorFrames {
            stage,
            evaluator: &mut *evaluator,
        };
        let frame = renderer
            .render_frame_with(&scene, &request, Some(&mut frames))
            .map_err(failed)?;
        if !frame.incomplete {
            break frame;
        }
        if began.elapsed() > Duration::from_secs(10) {
            return Err(None);
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let display = bae_render::export::output_color(stage, false);
    renderer.set_display_transform(display.as_ref());
    let image = renderer
        .read_rgba8(&frame, OutputAlpha::Straight)
        .map_err(failed)?;
    let (width, height) = (image.width as usize, image.height as usize);
    let rows = image.data.chunks(image.bytes_per_row as usize).take(height);
    let pixels: Vec<u8> = rows.flat_map(|row| &row[..width * 4]).copied().collect();
    Ok(ColorImage::from_rgba_unmultiplied([width, height], &pixels))
}

/// What the sound `file` looks like in `columns` parts. Of a long one only a bit of each part is
/// read: an hour is there as soon as a minute.
fn sound(file: &Path, columns: u32, wanted: &dyn Fn() -> bool) -> Option<Vec<[f32; 2]>> {
    use bae_media::AudioSource as _;
    const MOST: u64 = 4096;
    let mut source = bae_media::FileAudio::open(file).ok()?;
    let frames = source.info().frame_count.filter(|n| *n > 0)?;
    let columns = u64::from(columns).min(frames);
    let mut peaks = Vec::new();
    for i in 0..columns {
        if !wanted() {
            return None;
        }
        let (from, to) = (frames * i / columns, frames * (i + 1) / columns);
        let part = source.read(from, (to - from).clamp(1, MOST)).ok()?;
        let ends = |[low, high]: [f32; 2], s: &f32| [low.min(*s), high.max(*s)];
        peaks.push(part.samples.iter().fold([0.0, 0.0], ends));
    }
    Some(peaks)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The selection goes on from one item to the next faster than their pictures are made:
    /// what was begun is thrown away, those between are never begun, the last one comes.
    #[test]
    fn only_the_item_selected_last_gets_its_picture() {
        let wanted = Latest::<&str, String>::default();
        let first = wanted.ask("first");
        let last = std::cell::Cell::new(0);
        let begun = std::cell::RefCell::new(Vec::new());
        wanted.work(|item, still| {
            begun.borrow_mut().push(item);
            assert!(still());
            if item == "first" {
                wanted.ask("between");
                last.set(wanted.ask("last"));
                assert!(!still());
            }
            item.to_uppercase()
        });
        assert_eq!(*begun.borrow(), ["first", "last"]);
        assert_eq!(wanted.take(first), None);
        assert_eq!(wanted.take(last.get()).as_deref(), Some("LAST"));
        assert_eq!(wanted.take(last.get()), None);

        // Nothing is selected any more.
        let gone = wanted.ask("gone");
        wanted.forget();
        wanted.work(|_, _| panic!("nobody wants it"));
        assert_eq!(wanted.take(gone), None);
    }
}
