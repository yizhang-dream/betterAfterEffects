//! The decoder component: offered where files need it, whether they are being imported
//! or are in the project already (opened, relinked, added by somebody else). An import
//! holds its complete selection until the component is there or skipped: a mixed drop
//! still creates a single import command and a single undo step.
use super::{ImportDefaults, Probed, finish_import, probe_selected};
use crate::footage_status::FootageStatus;
use bae_media::{SequenceMode, component};
use bae_model::{PrimPath, psd::ImportKind};
use bae_ui::{
    PanelContext,
    dialog::{self, Outcome},
    tr,
};
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{Arc, OnceLock},
};

#[derive(Clone, Debug)]
pub(super) struct ImportJob {
    pub(super) paths: Vec<PathBuf>,
    pub(super) defaults: ImportDefaults,
    pub(super) sequence: SequenceMode,
    pub(super) parent: Option<PrimPath>,
    pub(super) comp: Option<PrimPath>,
    pub(super) create_comp: bool,
    pub(super) photoshop_kind: ImportKind,
}

/// What waits for the component.
#[derive(Clone, Debug)]
enum For {
    Import(Box<ImportJob>, Box<Probed>),
    /// Footage of the project.
    Project,
}

/// A download on its thread.
#[derive(Clone, Debug, Default)]
struct Installing {
    #[cfg(all(windows, target_arch = "x86_64"))]
    progress: Arc<component::Progress>,
    /// Whether the component is there now.
    done: Arc<OnceLock<bool>>,
}

#[derive(Clone, Debug)]
pub struct DecoderDialog {
    what: For,
    /// The names of the files that need it.
    files: Vec<String>,
    installing: Option<Installing>,
    failed: bool,
}

/// What the dialogs keep of it between frames.
#[derive(Debug, Default)]
pub(crate) struct Decoder {
    /// Files of the project it was offered for.
    asked: HashSet<PathBuf>,
    /// Out of the way while it downloads.
    hidden: Option<Box<DecoderDialog>>,
}

impl Decoder {
    /// The dialog to open now: one that was hidden and is done, or one for footage of
    /// the project that nobody was asked about yet.
    pub(crate) fn next(&mut self, ctx: &egui::Context) -> Option<Box<DecoderDialog>> {
        if let Some(hidden) = &self.hidden {
            let installing = hidden.installing.as_ref();
            let done = installing.is_none_or(|i| i.done.get().is_some());
            return done.then(|| self.hidden.take()).flatten();
        }
        // (The status exists once the project's footage was looked at.)
        let files = FootageStatus::shared(ctx).latest().needing_decoder();
        if files.is_empty() || files.iter().all(|f| self.asked.contains(f)) {
            return None;
        }
        self.asked.extend(files.iter().cloned());
        if component::installed() {
            FootageStatus::shared(ctx).try_again();
            return None;
        }
        tracing::info!("{} files need the decoder component", files.len());
        Some(Box::new(DecoderDialog {
            what: For::Project,
            files: files.iter().map(|f| super::file_name(f)).collect(),
            installing: None,
            failed: false,
        }))
    }
}

/// The names shown at most.
const NAMES: usize = 6;

impl DecoderDialog {
    pub(super) fn new(job: ImportJob, original: Probed) -> Self {
        Self {
            files: original.need_decoder.clone(),
            what: For::Import(Box::new(job), Box::new(original)),
            installing: None,
            failed: false,
        }
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    fn download(&mut self, ctx: &egui::Context) {
        let installing = Installing::default();
        let (progress, done) = (installing.progress.clone(), installing.done.clone());
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("bae-decoder-download".into())
            .spawn(move || {
                let result = component::install(&progress);
                if let Err(error) = &result
                    && !progress.canceled()
                {
                    tracing::warn!("Could not install the decoder: {error}");
                }
                let _ = done.set(result.is_ok());
                ctx.request_repaint();
            });
        self.failed = spawned.is_err();
        self.installing = spawned.is_ok().then_some(installing);
    }

    /// The component is there: the files are read now.
    fn go_on(&self, ctx: &egui::Context, cx: &mut PanelContext<'_>) {
        FootageStatus::shared(ctx).try_again();
        if let For::Import(job, _) = &self.what {
            let probed = probe_selected(&job.paths, &job.defaults, job.sequence);
            finish_import(cx, job, probed);
        }
    }

    /// Without it: what else was picked is imported.
    fn skip(&mut self, cx: &mut PanelContext<'_>) {
        if let For::Import(job, original) = &mut self.what {
            finish_import(cx, job, std::mem::take(original));
        }
    }

    /// False: closed.
    pub(crate) fn ui(&mut self, ctx: &egui::Context, cx: &mut PanelContext<'_>) -> bool {
        if let Some(&ok) = self.installing.as_ref().and_then(|i| i.done.get()) {
            #[cfg(all(windows, target_arch = "x86_64"))]
            let canceled = self
                .installing
                .as_ref()
                .is_some_and(|i| i.progress.canceled());
            #[cfg(not(all(windows, target_arch = "x86_64")))]
            let canceled = false;
            self.installing = None;
            if ok {
                self.go_on(ctx, cx);
                cx.notice(tr("The decoder is installed."));
                return false;
            }
            self.failed = !canceled;
        }
        let id = egui::Id::new("bae-ui-motion.decoder");
        let busy = self.installing.is_some();
        let (title, close) = match &self.what {
            For::Import(..) => (tr("Import File"), tr("Skip unavailable files")),
            For::Project => (tr("Decoder Needed"), tr("Not Now")),
        };
        let shown = dialog::window(ctx, id, title, |ui| {
            ui.set_width(468.);
            ui.label(tr("This computer has no decoder for these files:"));
            for name in self.files.iter().take(NAMES) {
                ui.label(format!("• {name}"));
            }
            if self.files.len() > NAMES {
                let more = self.files.len() - NAMES;
                ui.label(tr("and {n} more").replace("{n}", &more.to_string()));
            }
            ui.add_space(6.0);
            if self.failed {
                ui.strong(tr(
                    "That did not work. Try again: a download goes on where it stopped.",
                ));
            }
            self.offer(ui, ctx);
            ui.add_space(6.0);
            if cfg!(windows) {
                ui.label(tr(
                    "For H.265 alone, the “HEVC Video Extensions” from the Microsoft Store work too.",
                ));
            }
            if let Some(path) = component::directory() {
                let (folder, files) = match cfg!(windows) {
                    true => (
                        "bin",
                        "avcodec-62.dll, avformat-62.dll, avutil-60.dll, swresample-6.dll",
                    ),
                    false => (
                        "lib",
                        "libavcodec.62.dylib, libavformat.62.dylib, libavutil.60.dylib, libswresample.6.dylib",
                    ),
                };
                ui.label(
                    tr("Without internet: put these four files of FFmpeg 8.1 into the folder below, then click Retry. {files}")
                        .replace("{files}", files),
                );
                let folder = path.join(folder).display().to_string();
                ui.add(egui::Label::new(folder).wrap().selectable(true));
            }
            match busy {
                true => dialog::buttons_labeled(ui, true, tr("Continue in Background"), close),
                false => dialog::buttons_labeled(ui, true, tr("Retry"), close),
            }
        });
        let closed = dialog::closed_by_title_bar(ctx, id);
        match shown {
            // The download goes on; this comes back when it is over.
            Some(Outcome::Ok) if busy => self.hide(cx),
            _ if busy && closed => self.hide(cx),
            Some(Outcome::Ok) if component::installed() => {
                self.go_on(ctx, cx);
                false
            }
            Some(Outcome::Ok) => {
                self.failed = true;
                true
            }
            Some(Outcome::Cancel) => {
                self.cancel();
                self.skip(cx);
                false
            }
            _ if closed => {
                self.skip(cx);
                false
            }
            _ => true,
        }
    }

    fn hide(&self, cx: &mut PanelContext<'_>) -> bool {
        cx.notice(tr("The decoder is downloading. You can go on working."));
        crate::dialogs::shared(cx.resources).lock().decoder.hidden = Some(Box::new(self.clone()));
        false
    }

    /// Download decoder component, or how far it is.
    #[cfg(all(windows, target_arch = "x86_64"))]
    fn offer(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        const MB: f64 = 1_000_000.0;
        let total = component::DOWNLOAD as f64;
        let Some(installing) = &self.installing else {
            let size = format!("{:.0}", total / MB);
            let label = tr("Download the Decoder ({size} MB)").replace("{size}", &size);
            if dialog::pill(ui, &label, true, true).clicked() {
                self.download(ctx);
            }
            ui.label(tr("Free: FFmpeg, from the FFmpeg-Builds project on GitHub. The files appear by themselves when it is there."));
            return;
        };
        let have = installing.progress.have() as f64;
        ui.add(egui::ProgressBar::new((have / total) as f32));
        ui.horizontal(|ui| {
            let text = match have >= total {
                true => tr("Installing…").to_owned(),
                false => tr("Downloading: {have} of {total} MB")
                    .replace("{have}", &format!("{:.1}", have / MB))
                    .replace("{total}", &format!("{:.1}", total / MB)),
            };
            ui.label(text);
            if dialog::pill(ui, tr("Stop the Download"), false, have < total).clicked() {
                self.cancel();
            }
        });
        ctx.request_repaint_after(std::time::Duration::from_millis(200));
    }
    #[cfg(not(all(windows, target_arch = "x86_64")))]
    #[allow(clippy::needless_pass_by_ref_mut)] // (Windows downloads.)
    fn offer(&mut self, _: &mut egui::Ui, _: &egui::Context) {}

    fn cancel(&self) {
        #[cfg(all(windows, target_arch = "x86_64"))]
        if let Some(installing) = &self.installing {
            installing.progress.cancel();
        }
    }
}
