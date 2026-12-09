// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Android 14 WindowOrientationListener.AccelSensorJudge state and event filter.
//! The caller owns the original sensor Handler and invokes the proposed-rotation
//! callback outside its lock, as the Java judge does.

#[cfg(native_services_image)]
use native_framework::native_floating_decimal as native_float_client;

const HISTORY: usize = 200;
const NANOS_PER_MS: i64 = 1_000_000;
const PROPOSAL_SETTLE: i64 = 40 * NANOS_PER_MS;
const FLAT_DELAY: i64 = 500 * NANOS_PER_MS;
const SWING_DELAY: i64 = 300 * NANOS_PER_MS;
const ACCELERATION_DELAY: i64 = 500 * NANOS_PER_MS;
const TOUCH_DELAY: i64 = 500 * NANOS_PER_MS;
const FLAT_TIME: i64 = 1000 * NANOS_PER_MS;
const SWING_TIME: i64 = 300 * NANOS_PER_MS;
const MAX_FILTER_DELTA: i64 = 1000 * NANOS_PER_MS;
const DEFAULT_TOLERANCE: [[i32; 2]; 4] = [[-25, 70], [-25, 65], [-25, 60], [-25, 65]];
const RADIANS_TO_DEGREES: f32 = (180.0 / std::f64::consts::PI) as f32;

fn java_round(value: f64) -> i32 {
    // Java Math.round(double) uses floor(a + 0.5), including negative ties.
    (value + 0.5).floor() as i32
}

/// Mirrors the Java member values; timestamp comparison uses wrapping arithmetic
/// where Java's signed `long` would wrap after the MIN_VALUE sentinel.
#[allow(dead_code)]
pub(in crate::window_manager) struct AccelSensorJudge {
    tilt_tolerance: [[i32; 2]; 4],
    last_filtered_timestamp: i64,
    last_filtered: [f32; 3],
    proposed_rotation: i32,
    predicted_rotation: i32,
    predicted_timestamp: i64,
    flat_timestamp: i64,
    flat: bool,
    swing_timestamp: i64,
    swinging: bool,
    acceleration_timestamp: i64,
    accelerating: bool,
    touch_ended_timestamp: i64,
    touched: bool,
    overhead: bool,
    tilt_history: [f32; HISTORY],
    tilt_timestamps: [i64; HISTORY],
    tilt_index: usize,
}

#[allow(dead_code)]
impl AccelSensorJudge {
    /// `config_autoRotationTiltTolerance` is read by the caller from this
    /// DisplayRotation's Context. Invalid entries retain the original defaults;
    /// the caller emits AOSP's `Slog.wtf` for each invalid range/length.
    pub(in crate::window_manager) fn new(resource_tolerance: &[i32]) -> (Self, bool) {
        let mut tolerance = DEFAULT_TOLERANCE;
        let mut valid = resource_tolerance.len() == 8;
        if resource_tolerance.len() == 8 {
            for (rotation, pair) in tolerance.iter_mut().enumerate() {
                let min = resource_tolerance[rotation * 2];
                let max = resource_tolerance[rotation * 2 + 1];
                if (-90..=90).contains(&min) && min <= max && max <= 90 {
                    *pair = [min, max];
                } else {
                    valid = false;
                }
            }
        }
        let judge = Self {
            tilt_tolerance: tolerance,
            last_filtered_timestamp: 0,
            last_filtered: [0.0; 3],
            proposed_rotation: 0,
            predicted_rotation: 0,
            predicted_timestamp: 0,
            flat_timestamp: 0,
            flat: false,
            swing_timestamp: 0,
            swinging: false,
            acceleration_timestamp: 0,
            accelerating: false,
            touch_ended_timestamp: i64::MIN,
            touched: false,
            overhead: false,
            tilt_history: [0.0; HISTORY],
            tilt_timestamps: [0; HISTORY],
            tilt_index: 0,
        };
        (judge, valid)
    }

    pub(in crate::window_manager) fn proposed_rotation(&self) -> i32 {
        self.proposed_rotation
    }
    pub(in crate::window_manager) fn on_touch_start(&mut self) {
        self.touched = true;
    }
    pub(in crate::window_manager) fn on_touch_end(&mut self, elapsed_nanos: i64) {
        self.touched = false;
        self.touch_ended_timestamp = elapsed_nanos;
    }

    pub(in crate::window_manager) fn reset(&mut self, clear_current_rotation: bool) {
        self.last_filtered_timestamp = i64::MIN;
        if clear_current_rotation {
            self.proposed_rotation = -1;
        }
        self.flat_timestamp = i64::MIN;
        self.flat = false;
        self.swing_timestamp = i64::MIN;
        self.swinging = false;
        self.acceleration_timestamp = i64::MIN;
        self.accelerating = false;
        self.overhead = false;
        self.predicted_rotation = -1;
        self.predicted_timestamp = i64::MIN;
        self.tilt_timestamps[0] = i64::MIN;
        self.tilt_index = 1;
        // Java deliberately does not clear mTouched or mTouchEndedTimestampNanos.
    }

    /// A real accelerometer SensorEvent. `None` means no newly certain proposal;
    /// a negative proposal still updates the judge but does not call WMS.
    pub(in crate::window_manager) fn on_sensor_changed(
        &mut self,
        values: &[f32],
        now: i64,
        current_rotation: i32,
    ) -> Result<Option<i32>, &'static str> {
        if values.len() < 3 {
            return Err("accelerometer SensorEvent needs x/y/z");
        }
        let [mut x, mut y, mut z] = [values[0], values[1], values[2]];
        let then = self.last_filtered_timestamp;
        let delta_ms = now.wrapping_sub(then) as f32 * 0.000001;
        let skip = now < then
            || now > then.wrapping_add(MAX_FILTER_DELTA)
            || (x == 0.0 && y == 0.0 && z == 0.0);
        if skip {
            self.reset(true);
        } else {
            let alpha = delta_ms / (200.0 + delta_ms);
            x = alpha * (x - self.last_filtered[0]) + self.last_filtered[0];
            y = alpha * (y - self.last_filtered[1]) + self.last_filtered[1];
            z = alpha * (z - self.last_filtered[2]) + self.last_filtered[2];
        }
        self.last_filtered_timestamp = now;
        self.last_filtered = [x, y, z];

        let mut accelerating = false;
        let mut flat = false;
        let mut swinging = false;
        if !skip {
            let magnitude = (f64::from(x * x + y * y + z * z).sqrt()) as f32;
            if magnitude < 1.0 {
                self.clear_predicted();
            } else {
                // SensorManager.STANDARD_GRAVITY is 9.80665f in the API-34 source.
                if !(5.80665..=13.80665).contains(&magnitude) {
                    accelerating = true;
                    self.acceleration_timestamp = now;
                }
                let tilt =
                    java_round(f64::from(z / magnitude).asin() * f64::from(RADIANS_TO_DEGREES));
                self.add_tilt(now, tilt as f32);
                if self.is_flat(now) {
                    flat = true;
                    self.flat_timestamp = now;
                }
                if self.is_swinging(now, tilt as f32) {
                    swinging = true;
                    self.swing_timestamp = now;
                }
                if tilt <= -40 {
                    self.overhead = true;
                } else if tilt >= -15 {
                    self.overhead = false;
                }
                if self.overhead || tilt.abs() > 80 {
                    self.clear_predicted();
                } else {
                    let mut orientation = java_round(
                        -f64::from(-x).atan2(f64::from(y)) * f64::from(RADIANS_TO_DEGREES),
                    );
                    if orientation < 0 {
                        orientation += 360;
                    }
                    let mut nearest = (orientation + 45) / 90;
                    if nearest == 4 {
                        nearest = 0;
                    }
                    if self.tilt_acceptable(nearest, tilt)
                        && Self::orientation_acceptable(nearest, orientation, current_rotation)
                    {
                        if self.predicted_rotation != nearest {
                            self.predicted_rotation = nearest;
                            self.predicted_timestamp = now;
                        }
                    } else {
                        self.clear_predicted();
                    }
                }
            }
        }
        self.flat = flat;
        self.swinging = swinging;
        self.accelerating = accelerating;
        let old = self.proposed_rotation;
        if self.predicted_rotation < 0 || self.predicted_acceptable(now) {
            self.proposed_rotation = self.predicted_rotation;
        }
        Ok(
            (self.proposed_rotation != old && self.proposed_rotation >= 0)
                .then_some(self.proposed_rotation),
        )
    }

    fn clear_predicted(&mut self) {
        self.predicted_rotation = -1;
        self.predicted_timestamp = i64::MIN;
    }
    fn tilt_acceptable(&self, rotation: i32, tilt: i32) -> bool {
        let [min, max] = self.tilt_tolerance[rotation as usize];
        tilt >= min && tilt <= max
    }
    fn orientation_acceptable(rotation: i32, angle: i32, current: i32) -> bool {
        if current >= 0 {
            if rotation == current || rotation == (current + 1) % 4 {
                let lower = rotation * 90 - 45 + 45 / 2;
                if rotation == 0 {
                    if angle >= 315 && angle < lower + 360 {
                        return false;
                    }
                } else if angle < lower {
                    return false;
                }
            }
            if rotation == current || rotation == (current + 3) % 4 {
                let upper = rotation * 90 + 45 - 45 / 2;
                if rotation == 0 {
                    if angle <= 45 && angle > upper {
                        return false;
                    }
                } else if angle > upper {
                    return false;
                }
            }
        }
        true
    }
    fn predicted_acceptable(&self, now: i64) -> bool {
        now >= self.predicted_timestamp.wrapping_add(PROPOSAL_SETTLE)
            && now >= self.flat_timestamp.wrapping_add(FLAT_DELAY)
            && now >= self.swing_timestamp.wrapping_add(SWING_DELAY)
            && now >= self.acceleration_timestamp.wrapping_add(ACCELERATION_DELAY)
            && !self.touched
            && now >= self.touch_ended_timestamp.wrapping_add(TOUCH_DELAY)
    }
    fn add_tilt(&mut self, now: i64, tilt: f32) {
        self.tilt_history[self.tilt_index] = tilt;
        self.tilt_timestamps[self.tilt_index] = now;
        self.tilt_index = (self.tilt_index + 1) % HISTORY;
        self.tilt_timestamps[self.tilt_index] = i64::MIN;
    }
    fn previous_tilt_index(&self, index: usize) -> Option<usize> {
        let previous = if index == 0 { HISTORY - 1 } else { index - 1 };
        (self.tilt_timestamps[previous] != i64::MIN).then_some(previous)
    }
    fn is_flat(&self, now: i64) -> bool {
        let mut index = self.tilt_index;
        while let Some(previous) = self.previous_tilt_index(index) {
            index = previous;
            if self.tilt_history[index] < 80.0 {
                break;
            }
            if self.tilt_timestamps[index].wrapping_add(FLAT_TIME) <= now {
                return true;
            }
        }
        false
    }
    fn is_swinging(&self, now: i64, tilt: f32) -> bool {
        let mut index = self.tilt_index;
        while let Some(previous) = self.previous_tilt_index(index) {
            index = previous;
            if self.tilt_timestamps[index].wrapping_add(SWING_TIME) < now {
                break;
            }
            if self.tilt_history[index] + 20.0 <= tilt {
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn first_sample_resets_then_stable_vertical_sample_proposes() {
        let (mut judge, valid) = AccelSensorJudge::new(&[-25, 70, -25, 65, -25, 60, -25, 65]);
        assert!(valid);
        judge.reset(true); // WindowOrientationListener.enable's original call.
        assert_eq!(
            judge.on_sensor_changed(&[0.0, 9.80665, 0.0], 1_000_000_000, 0),
            Ok(None)
        );
        assert_eq!(
            judge.on_sensor_changed(&[0.0, 9.80665, 0.0], 1_020_000_000, 0),
            Ok(None)
        );
        assert_eq!(
            judge.on_sensor_changed(&[0.0, 9.80665, 0.0], 1_070_000_000, 0),
            Ok(Some(0))
        );
    }
    #[test]
    fn touch_suppresses_new_proposal_without_erasing_existing_one() {
        let (mut judge, _) = AccelSensorJudge::new(&[]);
        judge.reset(true);
        judge
            .on_sensor_changed(&[0.0, 9.80665, 0.0], 1_000_000_000, -1)
            .unwrap();
        judge.on_touch_start();
        judge
            .on_sensor_changed(&[0.0, 9.80665, 0.0], 1_020_000_000, -1)
            .unwrap();
        assert_eq!(
            judge.on_sensor_changed(&[0.0, 9.80665, 0.0], 1_080_000_000, -1),
            Ok(None)
        );
        judge.on_touch_end(1_080_000_000);
        assert_eq!(
            judge.on_sensor_changed(&[0.0, 9.80665, 0.0], 1_600_000_000, -1),
            Ok(Some(0))
        );
    }
}

// Only primitive fields frozen by the caller's original WOL monitor. Every
// judge writer runs under that monitor; the concrete local StringWriter and
// Float formatter cannot call back into this listener. The private State loan
// ends before any clock/formatter/Throwable/print operation. No object is copied.
pub(in crate::window_manager) struct AnrAccelFields {
    proposed_rotation:i32,predicted_rotation:i32,last_filtered:[f32;3],last_filtered_timestamp:i64,
    last_tilt:f32,flat:bool,swinging:bool,accelerating:bool,overhead:bool,touched:bool,
    tilt_tolerance:[[i32;2];4],
}
impl AccelSensorJudge {
    pub(in crate::window_manager) fn anr_dump_fields(&self)->AnrAccelFields{
        let index=if self.tilt_index==0{HISTORY}else{self.tilt_index}-1;
        AnrAccelFields{proposed_rotation:self.proposed_rotation,predicted_rotation:self.predicted_rotation,
            last_filtered:self.last_filtered,last_filtered_timestamp:self.last_filtered_timestamp,
            last_tilt:if self.tilt_timestamps[index]!=i64::MIN{self.tilt_history[index]}else{f32::NAN},
            flat:self.flat,swinging:self.swinging,accelerating:self.accelerating,overhead:self.overhead,touched:self.touched,
            tilt_tolerance:self.tilt_tolerance}
    }
}
impl AnrAccelFields{
    pub(in crate::window_manager) fn dump_anr(&self,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,prefix:&[u16])->Result<(),native_framework::native_handler_runtime::CallbackFailure>{
        use crate::window_manager::wms_instance::anr_diagnostics::{line_prefix_str,print,print_str,line_str};
        line_prefix_str(writer,prefix,"AccelSensorJudge")?;let mut prefix=prefix.to_vec();prefix.extend([32,32]);
        line_prefix_str(writer,&prefix,&format!("mProposedRotation={}",self.proposed_rotation))?;
        line_prefix_str(writer,&prefix,&format!("mPredictedRotation={}",self.predicted_rotation))?;
        for (label,value)in [("mLastFilteredX=",self.last_filtered[0]),("mLastFilteredY=",self.last_filtered[1]),("mLastFilteredZ=",self.last_filtered[2])]{
            line_prefix_str(writer,&prefix,&format!("{label}{}",native_float_client::to_string(value)))?;
        }
        let delta=native_framework::native_system_clock_client::elapsed_realtime_nanos().wrapping_sub(self.last_filtered_timestamp);
        line_prefix_str(writer,&prefix,&format!("mLastFilteredTimestampNanos={} ({}ms ago)",self.last_filtered_timestamp,native_float_client::to_string(delta as f32*0.000001f32)))?;
        line_prefix_str(writer,&prefix,&format!("mTiltHistory={{last: {}}}",native_float_client::to_string(self.last_tilt)))?;
        for(label,value)in [("mFlat=",self.flat),("mSwinging=",self.swinging),("mAccelerating=",self.accelerating),("mOverhead=",self.overhead),("mTouched=",self.touched)]{
            line_prefix_str(writer,&prefix,&format!("{label}{value}"))?;
        }
        print(writer,&prefix)?;print_str(writer,"mTiltToleranceConfig=[")?;
        for(index,pair)in self.tilt_tolerance.iter().enumerate(){if index!=0{print_str(writer,", ")?;}
            print_str(writer,"[")?;print_str(writer,&pair[0].to_string())?;print_str(writer,", ")?;print_str(writer,&pair[1].to_string())?;print_str(writer,"]")?;
        }line_str(writer,"]")
    }
}
