//! Small pictures, made by one thread with a low priority: of the files the Media Browser lists,
//! of the item selected in the Project panel ([`Pictures`]) and of the rows of its list
//! ([`RowPictures`]).

use egui::{ColorImage, Context};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, mpsc};

mod items;
mod rows;
pub(crate) use items::{Facts, Pictures, Shown};
pub(crate) use rows::{ROOM, RowPictures};

pub(crate) type ResultImage = (PathBuf, Option<ColorImage>);

enum Request {
    File {
        path: PathBuf,
        reply: mpsc::Sender<ResultImage>,
        ctx: Context,
    },
    /// Something is in [`Thumbnails::item`] or [`Thumbnails::rows`].
    Wanted,
}

#[derive(Default)]
pub(crate) struct Thumbnails {
    worker: OnceLock<Option<mpsc::SyncSender<Request>>>,
    item: Arc<items::Wanted>,
    rows: Arc<rows::Rows>,
}

impl Thumbnails {
    fn worker(&self) -> Option<&mpsc::SyncSender<Request>> {
        self.worker
            .get_or_init(|| {
                let (tx, rx) = mpsc::sync_channel::<Request>(2);
                let (item, rows) = (self.item.clone(), self.rows.clone());
                std::thread::Builder::new()
                    .name("bae-media-thumbnails".into())
                    .spawn(move || {
                        bae_gpu::warm_up::lower_priority();
                        let _ = crate::import::formats();
                        while let Ok(job) = rx.recv() {
                            let mut job = Some(job);
                            // The file a browser waits for first, then the item that is
                            // selected, then row by row what there is.
                            loop {
                                if let Some(Request::File { path, reply, ctx }) = job.take() {
                                    let image = thumbnail(&path);
                                    let _ = reply.send((path, image));
                                    ctx.request_repaint();
                                }
                                item.work(items::make);
                                job = rx.try_recv().ok();
                                if job.is_none() && !rows.work() {
                                    break;
                                }
                            }
                        }
                    })
                    .ok()?;
                Some(tx)
            })
            .as_ref()
    }

    pub(crate) fn request(
        &self,
        path: &Path,
        reply: &mpsc::Sender<ResultImage>,
        ctx: &Context,
    ) -> bool {
        self.worker().is_some_and(|tx| {
            tx.try_send(Request::File {
                path: path.to_owned(),
                reply: reply.clone(),
                ctx: ctx.clone(),
            })
            .is_ok()
        })
    }
}

impl bae_gpu::WarmUp for Thumbnails {
    fn name(&self) -> &str {
        "media browser thumbnails"
    }
    fn run(&self, _: &Arc<bae_gpu::GpuContext>) -> Result<(), String> {
        self.worker()
            .map(|_| ())
            .ok_or_else(|| "could not start media thumbnail worker".into())
    }
}

fn thumbnail(path: &Path) -> Option<ColorImage> {
    const ROOM: [u32; 2] = [96, 64];
    let small = bae_media::small::of(path, ROOM).or_else(|| decoded(path, None, ROOM))?;
    let size = small.size.map(|side| side as usize);
    Some(ColorImage::from_rgba_premultiplied(size, &small.rgba))
}

/// The first picture of a file, or of a `layer` in it, inside `room`.
fn decoded(
    path: &Path,
    layer: Option<bae_model::psd::LayerImage>,
    room: [u32; 2],
) -> Option<bae_media::small::Small> {
    let options = bae_media::OpenOptions {
        psd_layer: layer,
        ..Default::default()
    };
    let mut source = crate::import::formats().open(path, &options).ok()?;
    let frame = source
        .decode_cpu(&bae_media::FrameRequest::new(0).straight())
        .ok()?;
    if frame.width == 0 || frame.height == 0 {
        return None;
    }
    // EXR and float TIFF hold linear light: shown as a new project draws them.
    let info = source.info();
    let float = (info.video.as_ref()).is_some_and(|v| v.sample_type != bae_media::SampleType::UInt);
    let samples = bae_color::interpret::Samples::of(&info.format, float);
    let color = bae_color::interpret::input_transform(
        &Default::default(),
        &Default::default(),
        &bae_color::WorkingSpace::unmanaged(),
        samples,
        bae_color::ae_working_space,
    )
    .unwrap_or_default();
    let seen = |rgb| color.apply(rgb);
    Some(bae_media::small::shrink(&frame, room, seen))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_and_import_read_the_same_media_and_its_sidecar() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("still.png");
        std::fs::write(&path, crate::tests::PNG_1X1).unwrap();
        std::fs::write(path.with_extension("xmp"), r#"<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:dc="http://purl.org/dc/elements/1.1/"><rdf:Description><dc:title><rdf:Alt><rdf:li>Still</rdf:li></rdf:Alt></dc:title></rdf:Description></rdf:RDF>"#).unwrap();
        let image = thumbnail(&path).expect("decoded thumbnail");
        assert_eq!(image.size, [1, 1]);
        let result = crate::import::probe(&[path], &Default::default());
        assert_eq!(
            result.files[0].attrs["dc:title"],
            bae_model::Value::String("Still".into())
        );
    }
}
