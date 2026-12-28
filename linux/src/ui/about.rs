//! The About dialog, with credits for the models yawp runs.

use std::rc::Rc;

use adw::prelude::*;

use crate::app::{APP_ID, App};

pub fn show(app: &Rc<App>) {
    let about = adw::AboutDialog::builder()
        .application_name("yawp")
        .application_icon(APP_ID)
        .developer_name("Bhuvanesh")
        .version(env!("CARGO_PKG_VERSION"))
        .comments("Fast, private voice typing. Speak, and it's typed. Your voice never leaves your computer.")
        .website("https://github.com/bebhuvan/yawp")
        .issue_url("https://github.com/bebhuvan/yawp/issues")
        .license_type(gtk::License::MitX11)
        .build();
    about.add_credit_section(
        Some("Speech models"),
        &[
            "Parakeet by NVIDIA (CC BY 4.0)",
            "Nemotron 3.5 ASR Streaming by NVIDIA (OpenMDW-1.1)",
            "Silero VAD by Silero Team (MIT)",
        ],
    );
    about.add_credit_section(
        Some("Typeface"),
        &["Albert Sans by the Albert Sans Project Authors (SIL Open Font License 1.1)"],
    );
    about.add_credit_section(
        Some("Built on"),
        &[
            "sherpa-onnx https://github.com/k2-fsa/sherpa-onnx",
            "ONNX Runtime https://onnxruntime.ai",
            "Matching names by sound, adapted from Hex by Christopher Langton (MIT)",
            "GTK https://gtk.org",
            "libadwaita https://gnome.pages.gitlab.gnome.org/libadwaita/",
            "gtk4-layer-shell https://github.com/wmww/gtk4-layer-shell (MIT)",
        ],
    );
    app.show_window();
    let parent = app.gtk.active_window();
    about.present(parent.as_ref());
}
