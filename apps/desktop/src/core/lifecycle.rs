//! The things in force — EEWs, shake reports, long-period reports: released,
//! updated and ended.
//!
//! An item leaves its list once it is over; its id and last serial are
//! remembered a while longer, so the same serial sent again is nothing new.

use std::collections::HashMap;
use std::sync::Arc;

use super::event::Event;
use super::types::{Area, Eew, Intensity, Lpgm, Mode};
use super::{clock, Engine};

/// How long an id is remembered, from when it was first seen.
const REMEMBER_MS: i64 = 600_000;

/// An EEW ends this long after its shake, a cancelled one this long after the
/// cancellation.
const EEW_MS: i64 = 240_000;
const CANCELLED_MS: i64 = 60_000;
/// A shake report ends this long after its shake, which is its id; a
/// long-period one this long after it came.
const REPORT_MS: i64 = 600_000;

/// The EEWs this app shows: CWA's. The feed also carries other agencies'.
const AUTHOR: &str = "cwa";

struct Serial {
    first: i64,
    last: i64,
}

#[derive(Default)]
struct Ids(HashMap<String, Serial>);

impl Ids {
    /// Takes in an id not heard of yet; false for one that was.
    fn meet(&mut self, id: &str, serial: i64, now: i64) -> bool {
        if self.0.contains_key(id) {
            return false;
        }
        let serial = Serial {
            first: now,
            last: serial,
        };
        self.0.insert(id.to_string(), serial);
        true
    }

    /// Whether this is a newer serial of an id seen before; it is then the
    /// last one taken.
    fn newer(&mut self, id: &str, serial: i64) -> bool {
        match self.0.get_mut(id) {
            Some(seen) if seen.last < serial => {
                seen.last = serial;
                true
            }
            _ => false,
        }
    }

    fn forget_old(&mut self, now: i64) {
        self.0.retain(|_, seen| now - seen.first <= REMEMBER_MS);
    }
}

#[derive(Default)]
pub struct Seen {
    eews: Ids,
    intensity: Ids,
}

fn eew_expired(eew: &Eew, now: i64) -> bool {
    now - eew.eq.time > EEW_MS
}

fn eew_over(eew: &Eew, now: i64) -> bool {
    eew_expired(eew, now) || eew.ended || eew.cancelled() && now - eew.cancelled_at > CANCELLED_MS
}

/// Whether the towns at any level differ, whatever their order.
fn area_changed(a: &Area, b: &Area) -> bool {
    a.len() != b.len()
        || a.iter().any(|(level, before)| {
            let Some(after) = b.get(level) else {
                return true;
            };
            before.len() != after.len() || !before.iter().all(|code| after.contains(code))
        })
}

impl Engine {
    /// Take a list of EEWs, whole or partial: end the ones that are over, then
    /// release or update from each entry. An empty list only ages the ones
    /// here.
    pub(super) fn process_eews(&mut self, list: Vec<Eew>) {
        let now = clock::now();
        for eew in self.active.eews.clone() {
            if eew_over(&eew, now) {
                self.emit(Event::EewEnd(Eew { ended: true, ..eew }));
            }
        }
        self.active.eews.retain(|eew| !eew_over(eew, now));
        for eew in list {
            self.take_eew(eew, now);
        }
        self.seen.eews.forget_old(now);
    }

    fn take_eew(&mut self, mut eew: Eew, now: i64) {
        if eew.eq.time == 0 || eew_expired(&eew, now) || eew.ended {
            return self.log_skipped(&eew, now);
        }
        let index = self.active.eews.iter().position(|e| e.id == eew.id);
        let before = index.map(|i| self.active.eews[i].status);
        let (id, serial) = (eew.id.clone(), eew.serial);

        if before.is_none() && !self.seen.eews.0.contains_key(&id) {
            if eew.author != AUTHOR {
                log::debug!(target: "data", "略過 {} 的預警 {id} 第 {serial} 報：只顯示 {AUTHOR}", eew.author);
                return;
            }
            // The serial it arrived with: first seen at the 3rd, the same 3rd
            // sent again (a reconnect, another EEW's change) is no update.
            self.seen.eews.meet(&id, serial, now);
            if eew.cancelled() {
                eew.cancelled_at = 0;
            }
            self.active.eews.push(eew.clone());
            self.emit(Event::EewRelease(eew));
            return;
        }

        if !self.seen.eews.newer(&id, serial) {
            return;
        }
        if eew.cancelled() {
            eew.cancelled_at = now;
        }
        // Ended here already (cancelled over 60 s ago) and yet a newer serial
        // came: it is current again.
        if before.is_none() {
            log::info!(target: "data", "預警 {id} 本機已結束，又收到第 {serial} 報，重新顯示");
        }
        match index {
            Some(i) => self.active.eews[i] = eew.clone(),
            None => self.active.eews.push(eew.clone()),
        }
        self.emit(Event::EewUpdate(eew.clone()));
        if before == Some(eew.status) {
            return;
        }
        if eew.cancelled() {
            self.emit(Event::EewCancel(eew));
        } else if eew.alert() {
            self.emit(Event::EewAlert(eew));
        }
    }

    fn log_skipped(&self, eew: &Eew, now: i64) {
        let which = format!("預警 {} 第 {} 報", eew.id, eew.serial);
        // The server still sends it as current (issued within 240 s of the
        // shake) yet the clock here says it is old: the clock is wrong, and
        // every EEW is being dropped. Said loudly, since nothing else shows it.
        let current = eew.time != 0 && eew.eq.time != 0 && eew.time - eew.eq.time <= EEW_MS;
        if self.mode == Mode::Live && current && !eew.ended {
            let late = (now - eew.time + 500) / 1000;
            log::warn!(target: "data", "略過{which}：本機時間比它的發布時間晚 {late} 秒，時鐘可能不準");
        } else if eew.ended {
            log::debug!(target: "data", "略過{which}：已結束");
        } else {
            log::debug!(target: "data", "略過{which}：發震超過 240 秒或沒有發震時間");
        }
    }

    /// Take shake reports: end the ones that are over, then release or update
    /// from each.
    pub(super) fn process_intensity(&mut self, list: Vec<Intensity>) {
        let now = clock::now();
        let over = |r: &Intensity| now - r.id > REPORT_MS || r.ended;
        for report in self.active.intensity.clone() {
            if over(&report) {
                let report = Intensity {
                    ended: true,
                    ..report
                };
                self.emit(Event::IntensityEnd(Arc::new(report)));
            }
        }
        self.active.intensity.retain(|r| !over(r));
        for report in list.into_iter().filter(|r| r.id != 0 && !over(r)) {
            self.take_intensity(report, now);
        }
        self.seen.intensity.forget_old(now);
    }

    fn take_intensity(&mut self, report: Intensity, now: i64) {
        let id = report.id.to_string();
        let index = self.active.intensity.iter().position(|r| r.id == report.id);
        // Counted from 1 whatever serial it arrived with; the same report sent
        // again is then stopped by its unchanged area.
        if index.is_none() && self.seen.intensity.meet(&id, 1, now) {
            self.active.intensity.push(report.clone());
            self.emit(Event::IntensityRelease(Arc::new(report)));
            return;
        }
        if !self.seen.intensity.newer(&id, report.serial) {
            return;
        }
        match index {
            // Ended here already (older than 600 s, or marked ended) and yet a
            // newer serial came.
            None => {
                log::info!(target: "data", "震度報告 {id} 本機已結束，又收到第 {} 報，重新顯示", report.serial);
                self.active.intensity.push(report.clone());
            }
            Some(i) => {
                if !area_changed(&report.area, &self.active.intensity[i].area) {
                    return;
                }
                self.active.intensity[i] = report.clone();
            }
        }
        self.emit(Event::IntensityUpdate(Arc::new(report)));
    }

    /// Take long-period reports: drop the ones that are over, release the new
    /// ones. Only an HTTP replay brings any.
    pub(super) fn process_lpgm(&mut self, list: Vec<Lpgm>) {
        let now = clock::now();
        let over = |r: &Lpgm| now - r.time > REPORT_MS || r.ended;
        self.active.lpgm.retain(|r| !over(r));
        for mut report in list {
            let known = self.active.lpgm.iter().any(|r| r.id == report.id);
            if report.id == 0 || report.ended || known {
                continue;
            }
            report.time = now;
            self.active.lpgm.push(report.clone());
            self.emit(Event::LpgmRelease(Arc::new(report)));
        }
    }

    /// Everything in force is dropped, then ended in the new mode's name.
    pub(super) fn drop_active(&mut self) {
        let active = std::mem::take(&mut self.active);
        self.seen = Seen::default();
        for eew in active.eews {
            self.emit(Event::EewEnd(Eew { ended: true, ..eew }));
        }
        for report in active.intensity {
            self.emit(Event::IntensityEnd(Arc::new(Intensity {
                ended: true,
                ..report
            })));
        }
    }
}
