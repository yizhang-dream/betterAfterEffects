//! The two places to download BAE from by hand, side by side: on the page About, and where BAE
//! could not update itself.

use bae_platform::links;
use bae_ui::widgets;
use egui::Ui;

use crate::i18n::tr;

pub const ZH: &[(&str, &str)] = &[
    ("GitHub Downloads", "GitHub 下载页"),
    ("rimlight.studio Downloads", "rimlight.studio 下载页"),
];

/// Draws both links; `version` is the one GitHub's page is of, the newest without one.
pub(crate) fn links(ui: &mut Ui, version: Option<&str>) {
    let both = [
        ("GitHub Downloads", links::github_downloads(version)),
        ("rimlight.studio Downloads", links::DOWNLOADS.to_owned()),
    ];
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        for (name, page) in both {
            if widgets::link(ui, tr(name)).clicked() {
                bae_platform::open(std::path::Path::new(&page));
            }
        }
    });
}
