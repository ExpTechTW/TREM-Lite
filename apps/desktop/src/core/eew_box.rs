//! What the EEW box shows: one warning at a time, in turns, or without a
//! warning the places where stations are triggered. The box in the window and
//! the picture-in-picture one both draw it.

use std::time::Duration;

use super::event::Event;
use super::types::Eew;
use super::view::{EewCard, TriggerCard};
use super::{clock, Engine};

/// How long a warning is held without an update.
const HOLD_MS: i64 = 600_000;

#[derive(Default)]
pub struct EewBox {
    /// Each warning as it was last released or updated, and when.
    held: Vec<(Eew, i64)>,
    /// Whose turn it is.
    turn: usize,
}

impl Engine {
    pub(super) fn eew_box_start(&mut self) {
        self.every(Duration::from_secs(5), Engine::rotate_eew_box);
        // The warnings whose end never came. Announced as an end, so that
        // every module clears what it drew for the EEW — the predicted
        // intensity included — not only the box.
        self.every(Duration::from_secs(60), |e| {
            let now = clock::real_now();
            let over = e.eew_box.held.iter().filter(|(_, at)| now - at > HOLD_MS);
            for (eew, _) in over.cloned().collect::<Vec<_>>() {
                e.emit(Event::EewEnd(Eew { ended: true, ..eew }));
            }
        });
    }

    pub(super) fn eew_box_on(&mut self, event: &Event) {
        match event {
            Event::EewRelease(eew) | Event::EewUpdate(eew) => {
                let now = clock::real_now();
                let held = &mut self.eew_box.held;
                match held.iter_mut().find(|(e, _)| e.id == eew.id) {
                    Some(slot) => *slot = (eew.clone(), now),
                    None => held.push((eew.clone(), now)),
                }
                self.refresh_eew_box();
            }
            Event::EewEnd(eew) => {
                self.eew_box.held.retain(|(e, _)| e.id != eew.id);
                self.rotate_eew_box();
            }
            Event::ModeReset => {
                self.eew_box = EewBox::default();
                self.refresh_eew_box();
            }
            _ => {}
        }
    }

    pub(super) fn refresh_eew_box(&mut self) {
        let count = self.active.eews.len();
        let EewBox { held, turn } = &self.eew_box;
        let panel = &mut self.view.panel;
        if count > 0 && !held.is_empty() {
            panel.trigger = None;
            if let Some((eew, _)) = held.get(*turn) {
                let mut unit = eew.author.to_uppercase();
                if count > 1 {
                    unit = format!("{unit} {}/{count}", turn + 1);
                }
                panel.eew = Some(EewCard {
                    eew: eew.clone(),
                    unit,
                });
            }
        } else {
            let (max, places) = &self.rts.trigger;
            panel.eew = None;
            panel.trigger = (!places.is_empty()).then(|| TriggerCard {
                max: *max,
                places: places.iter().take(8).cloned().collect(),
            });
        }
    }

    /// Refresh the box, then pass the turn on.
    fn rotate_eew_box(&mut self) {
        // One that ended may have been the last in line.
        if self.eew_box.turn >= self.eew_box.held.len() {
            self.eew_box.turn = 0;
        }
        self.refresh_eew_box();
        if !self.active.eews.is_empty() && !self.eew_box.held.is_empty() {
            self.eew_box.turn = (self.eew_box.turn + 1) % self.eew_box.held.len();
        }
    }
}
