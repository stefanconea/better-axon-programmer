//! The settings a user can edit, as plain numbers, and how they are applied to a settings block.

use crate::config::{ConfigBlock, LoseSignal, Sensitivity, SignalType};

pub const NEUTRAL_LIMIT: f32 = 100.0;

#[derive(Clone, Debug, PartialEq)]
pub struct EditableSettings {
    pub sensitivity: Option<Sensitivity>,

    pub damping: f32,

    pub pwm_power: f32,

    pub inversion: bool,

    pub soft_start: Option<u8>,

    pub signal_type: Option<SignalType>,

    pub lose_signal: Option<LoseSignal>,

    pub startup_beep: bool,

    pub left_range: f32,

    pub right_range: f32,

    pub neutral: f32,

    pub over_load_seconds: [f32; 3],

    pub over_load_percent: [f32; 3],
}

impl EditableSettings {
    pub fn from_block(b: &ConfigBlock) -> Self {
        let mut s = [0f32; 3];
        let mut p = [0f32; 3];
        for l in 1..=3 {
            s[l - 1] = b.over_load_seconds(l) as f32;
            p[l - 1] = b.over_load_percent(l) as f32;
        }
        Self {
            sensitivity: b.sensitivity(),
            damping: b.damping() as f32,
            pwm_power: b.pwm_power_percent() as f32,
            inversion: b.inversion(),
            soft_start: b.soft_start_level(),
            signal_type: b.signal_type(),
            lose_signal: b.lose_signal(),
            startup_beep: b.startup_beep(),
            left_range: b.left_range() as f32,
            right_range: b.right_range() as f32,
            neutral: b.neutral() as f32,
            over_load_seconds: s,
            over_load_percent: p,
        }
    }

    pub fn apply(&self, block: &mut ConfigBlock, baseline: &EditableSettings) {
        if self.sensitivity != baseline.sensitivity {
            if let Some(s) = self.sensitivity {
                block.set_sensitivity(s);
            }
        }
        if self.damping != baseline.damping {
            block.set_damping(self.damping.round().clamp(0.0, 255.0) as u8);
        }
        if self.pwm_power != baseline.pwm_power {
            block.set_pwm_power_percent(self.pwm_power as f64);
        }
        if self.inversion != baseline.inversion {
            block.set_inversion(self.inversion);
        }
        if self.soft_start != baseline.soft_start {
            if let Some(level) = self.soft_start {
                block.set_soft_start_level(level);
            }
        }
        if self.signal_type != baseline.signal_type {
            if let Some(t) = self.signal_type {
                block.set_signal_type(t);
            }
        }
        if self.lose_signal != baseline.lose_signal {
            if let Some(m) = self.lose_signal {
                block.set_lose_signal(m);
            }
        }
        if self.startup_beep != baseline.startup_beep {
            block.set_startup_beep(self.startup_beep);
        }
        if self.left_range != baseline.left_range {
            block.set_left_range(self.left_range.round() as i32);
        }
        if self.right_range != baseline.right_range {
            block.set_right_range(self.right_range.round() as i32);
        }
        if self.neutral != baseline.neutral {
            block.set_neutral(self.neutral.round().clamp(-NEUTRAL_LIMIT, NEUTRAL_LIMIT) as i16);
        }
        for i in 0..3 {
            if self.over_load_seconds[i] != baseline.over_load_seconds[i] {
                block.set_over_load_seconds(i + 1, self.over_load_seconds[i] as f64);
            }
            if self.over_load_percent[i] != baseline.over_load_percent[i] {
                block.set_over_load_percent(i + 1, self.over_load_percent[i] as f64);
            }
        }
    }
}
