//! What an item of the project is, at a glance: the same icon and colour in the Project panel,
//! before a layer's name in the Timeline, in the Flowchart and in the Media Browser.

use std::path::Path;

use bae_model::{PrimView, Value, asset};
use bae_ui::icons::{self, Icon};
use bae_ui::theme::color;
use egui::{Color32, Painter, Rect, StrokeKind};

/// What footage is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Media {
    Video,
    Picture,
    Sequence,
    Sound,
    /// In its colour.
    Solid(Color32),
    Model,
    Data,
    Placeholder,
}

impl Media {
    /// The footage item `item`.
    pub(crate) fn of(item: &PrimView<'_>) -> Self {
        let has = |attr, unsaid| item.value(attr).and_then(Value::as_bool).unwrap_or(unsaid);
        match item.value("kind").and_then(Value::as_str) {
            Some("solid") => {
                let of = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                Self::Solid(match item.value("solid_color") {
                    Some(Value::Color([r, g, b, _])) => Color32::from_rgb(of(*r), of(*g), of(*b)),
                    _ => color::ICON,
                })
            }
            Some("sequence") => Self::Sequence,
            Some("model") => Self::Model,
            Some("data") => Self::Data,
            Some("placeholder") => Self::Placeholder,
            _ if has("has_audio", false) && !has("has_video", true) => Self::Sound,
            _ if asset::is_still(item) || item.value("duration").is_none() => Self::Picture,
            _ => Self::Video,
        }
    }

    /// A file that is not in the project, by its name.
    pub(crate) fn of_file(path: &Path) -> Self {
        const SOUND: &[&str] = &[
            "wav", "mp3", "m4a", "aac", "aif", "aiff", "aifc", "flac", "ogg", "opus", "caf", "wma",
        ];
        let extension = path.extension().unwrap_or_default().to_string_lossy();
        let extension = extension.to_ascii_lowercase();
        if SOUND.contains(&extension.as_str()) {
            return Self::Sound;
        }
        let formats = crate::import::formats().iter();
        let mut of_it = formats.filter(|f| f.extensions().contains(&extension.as_str()));
        match of_it.any(|f| f.is_image()) {
            true => Self::Picture,
            false => Self::Video,
        }
    }

    /// Its icon and colour, for the ones that have one.
    fn icon(self) -> Option<(Icon, Color32)> {
        Some(match self {
            Self::Video => (Icon::Video, Color32::from_rgb(0x8e, 0xa6, 0xff)),
            Self::Picture => (Icon::Picture, Color32::from_rgb(0x7f, 0xcb, 0x8e)),
            Self::Sequence => (Icon::PictureSequence, Color32::from_rgb(0x5c, 0xc4, 0xc4)),
            Self::Sound => (Icon::Sound, SOUND_COLOR),
            Self::Model => (Icon::Cube, Color32::from_rgb(0xcf, 0x9c, 0xf0)),
            Self::Data => (Icon::Data, color::ICON),
            Self::Solid(_) | Self::Placeholder => return None,
        })
    }

    pub(crate) fn paint(self, painter: &Painter, rect: Rect) {
        match self.icon() {
            Some((icon, color)) => icons::paint(painter, rect, icon, color),
            None => match self {
                Self::Solid(fill) => {
                    let square = rect.shrink(rect.width() * 0.1);
                    let edge = egui::Stroke::new(1.0, color::ICON_DIM);
                    painter.rect_filled(square, 0.0, fill);
                    painter.rect_stroke(square, 0.0, edge, StrokeKind::Inside);
                }
                // (It has no picture: colour bars.)
                _ => crate::footage_status::paint_icon(painter, rect),
            },
        }
    }
}

/// Also of the waveform in the Project panel.
pub(crate) const SOUND_COLOR: Color32 = Color32::from_rgb(0xf0, 0xb3, 0x5a);
