//! When the main window comes forward by itself.

use super::event::Event;
use super::{Effect, Engine};

impl Engine {
    /// Each event the window can be brought forward for: the setting that
    /// allows it, whether it is critical, and whether PiP may stand in while
    /// the window is hidden.
    ///
    /// Each also hides the settings window — whatever the setting says, since
    /// what is on the map then matters more than the page on top of it.
    pub(super) fn attention_on(&mut self, event: &Event) {
        let (setting, critical, pip) = match event {
            Event::EewRelease(_) | Event::EewAlert(_) | Event::NewAreaAlert(_) => {
                ("show-window-eew", true, true)
            }
            Event::RtsPga2 => ("show-window-detect", true, false),
            Event::RtsPga1 => ("show-window-detect", false, false),
            Event::RtsShindo2 => ("show-window-detect", true, true),
            Event::RtsShindo1 | Event::RtsShindo0 => ("show-window-detect", false, true),
            Event::ReportRelease { .. } => ("show-window-report", false, false),
            Event::IntensityRelease(_) | Event::LpgmRelease(_) => {
                ("show-window-rts-intensity", true, false)
            }
            _ => return,
        };
        self.effect(Effect::HideSettings);
        if self.config.on(setting) {
            // What PiP shows is on its way there first.
            self.publish();
            self.effect(Effect::Surface { critical, pip });
        }
    }
}
