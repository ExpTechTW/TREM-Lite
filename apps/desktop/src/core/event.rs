//! What happens in the app, and who hears of it.

use std::sync::Arc;

use super::types::{Eew, Intensity, Lpgm, Report};
use super::{journal, Engine};

/// One thing that happened.
pub enum Event {
    /// The main window was hidden (tray, minimised) or shown again.
    MainWindowHidden(bool),
    /// The station feed fell silent, or came back.
    Offline(bool),
    /// An update is downloaded and waits for a restart; its version label.
    UpdateReady(String),
    /// A station frame, or none: `Engine::active` has it.
    Rts,
    /// A live/replay boundary: every module drops its history.
    ModeReset,

    EewRelease(Eew),
    EewUpdate(Eew),
    EewAlert(Eew),
    EewCancel(Eew),
    EewEnd(Eew),
    /// Cities expected at 5弱 or more, some of them new.
    NewAreaAlert(Vec<&'static str>),

    IntensityRelease(Arc<Intensity>),
    IntensityUpdate(Arc<Intensity>),
    IntensityEnd(Arc<Intensity>),
    LpgmRelease(Arc<Lpgm>),

    /// `update`: a report already released whose earthquake CWA has revised.
    ReportRelease {
        report: Arc<Report>,
        update: bool,
    },
    /// An update's announcement is over — spoken, cut off, or never started.
    ReportSpeechEnd(String),
    /// `report`: the one a replay was started from.
    Replay {
        active: bool,
        report: Option<String>,
    },

    RtsPga1,
    RtsPga2,
    RtsShindo0,
    RtsShindo1,
    RtsShindo2,
}

type Handler = fn(&mut Engine, &Event);

/// Who hears an event, in order. The journal is first, so the log says what
/// happened before what each module did about it; the data's own modules come
/// before the window, so what it is brought forward for is ready.
pub const HANDLERS: [(&str, Handler); 14] = [
    ("journal", journal::on_event),
    ("audio", Engine::sounds_on),
    ("notifications", Engine::notices_on),
    ("speech", Engine::spoken_on),
    ("rts", Engine::rts_on),
    ("eew", Engine::eew_box_on),
    ("estimate", Engine::estimate_on),
    ("intensity", Engine::overlay_on),
    ("report", Engine::reports_on),
    ("focus", Engine::focus_on),
    ("window", Engine::attention_on),
    ("update", Engine::updates_on),
    ("data", Engine::data_on),
    ("view", Engine::view_on),
];
