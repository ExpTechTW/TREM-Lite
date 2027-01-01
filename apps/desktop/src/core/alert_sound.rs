//! When a trigger sounds. The strongest PGA and the highest level each climb
//! through steps; reaching a step for the first time announces it. A step is
//! given up, and can sound again, only after enough frames in a row below it,
//! so a reading that hovers around a threshold sounds once.

use super::event::Event;

/// Frames below a step before it is given up.
const PGA_HOLD: u32 = 30;
const SHINDO_HOLD: u32 = 15;

/// Dropped whenever the alert ends: the next one starts from silence.
#[derive(Debug)]
pub struct AlertSound {
    pga: f64,
    level: i32,
    /// The step reached: 0 none, 1 over 8 gal, 2 over 200 gal.
    pga_step: u8,
    /// 0 none, 1 triggered, 2 level 2 or more, 3 level 4 or more.
    level_step: u8,
    /// Frames spent below steps 1 and 2 of the PGA, 2 and 3 of the level.
    pga_below: [u32; 2],
    level_below: [u32; 2],
}

impl Default for AlertSound {
    fn default() -> Self {
        Self {
            pga: -1.0,
            level: -1,
            pga_step: 0,
            level_step: 0,
            pga_below: [0; 2],
            level_below: [0; 2],
        }
    }
}

/// Counts a frame below a step; true once there were `hold` in a row.
fn given_up(count: &mut u32, below: bool, hold: u32) -> bool {
    *count = if below { *count + 1 } else { 0 };
    let up = *count >= hold;
    if up {
        *count = 0;
    }
    up
}

impl AlertSound {
    /// One triggered station: the strongest PGA of the frame so far, and its
    /// own level. Called station by station, so a frame that jumps two steps
    /// announces both, in the order the stations bring them.
    pub fn raise(&mut self, pga: f64, level: i32) -> [Option<Event>; 2] {
        let mut out = [None, None];
        if pga > self.pga {
            if pga > 200.0 && self.pga_step != 2 {
                out[0] = Some(Event::RtsPga2);
                self.pga_step = 2;
            } else if pga > 8.0 && self.pga_step == 0 {
                out[0] = Some(Event::RtsPga1);
                self.pga_step = 1;
            }
            self.pga = pga;
            if pga > 8.0 {
                self.pga_below[0] = 0;
            }
            if pga > 200.0 {
                self.pga_below[1] = 0;
            }
        }
        if level > self.level {
            if level > 3 && self.level_step != 3 {
                out[1] = Some(Event::RtsShindo2);
                self.level_step = 3;
            } else if level > 1 && self.level_step < 2 {
                out[1] = Some(Event::RtsShindo1);
                self.level_step = 2;
            } else if self.level_step == 0 {
                out[1] = Some(Event::RtsShindo0);
                self.level_step = 1;
            }
            self.level = level;
            if level > 1 {
                self.level_below[0] = 0;
            }
            if level > 3 {
                self.level_below[1] = 0;
            }
        }
        out
    }

    /// The end of a frame: its strongest PGA and highest level among triggered
    /// stations, -1 for none.
    pub fn settle(&mut self, pga: f64, level: i32) {
        if self.pga != 0.0 && pga < self.pga {
            if self.pga_step == 2 {
                if given_up(&mut self.pga_below[1], pga < 200.0, PGA_HOLD) {
                    self.pga_step = 1;
                }
            } else if self.pga_step == 1 && given_up(&mut self.pga_below[0], pga < 8.0, PGA_HOLD) {
                self.pga_step = 0;
            }
            self.pga = pga;
        }
        if self.level != 0 && level < self.level {
            if self.level_step == 3 {
                if given_up(&mut self.level_below[1], level < 4, SHINDO_HOLD) {
                    self.level_step = 2;
                }
            } else if self.level_step == 2
                && given_up(&mut self.level_below[0], level < 2, SHINDO_HOLD)
            {
                self.level_step = 1;
            }
            self.level = level;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(sound: &mut AlertSound, stations: &[(f64, i32)]) -> Vec<&'static str> {
        let mut out = Vec::new();
        for &(pga, level) in stations {
            for event in sound.raise(pga, level).into_iter().flatten() {
                out.push(match event {
                    Event::RtsPga1 => "pga1",
                    Event::RtsPga2 => "pga2",
                    Event::RtsShindo0 => "shindo0",
                    Event::RtsShindo1 => "shindo1",
                    Event::RtsShindo2 => "shindo2",
                    _ => "?",
                });
            }
        }
        let pga = stations.iter().map(|s| s.0).fold(-1.0, f64::max);
        let level = stations.iter().map(|s| s.1).max().unwrap_or(-1);
        sound.settle(pga, level);
        out
    }

    #[test]
    fn each_step_sounds_once_on_the_way_up() {
        let mut s = AlertSound::default();
        assert_eq!(frame(&mut s, &[(1.0, 0)]), ["shindo0"]);
        assert_eq!(frame(&mut s, &[(1.0, 0), (9.0, 1)]), ["pga1"]);
        assert_eq!(
            frame(&mut s, &[(9.0, 2), (250.0, 5)]),
            ["shindo1", "pga2", "shindo2"]
        );
        assert!(frame(&mut s, &[(300.0, 9)]).is_empty());
    }

    #[test]
    fn hovering_around_a_threshold_does_not_repeat_it() {
        let mut s = AlertSound::default();
        frame(&mut s, &[(1.0, 2)]);
        for _ in 0..10 {
            assert!(frame(&mut s, &[(1.0, 1)]).is_empty());
            assert!(frame(&mut s, &[(1.0, 2)]).is_empty());
        }
    }
}
