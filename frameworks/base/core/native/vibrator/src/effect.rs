// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Framework VibrationEffect / Composed values used by VibrationSettings' startup fallbacks.
//! These factories admit the original DEFAULT_AMPLITUDE and non-repeating calls. Other effect
//! construction/playback APIs are not represented by success stubs or service-private waveforms.
use binder::{ExceptionCode, Status};
use native_throwable_print_abi::{leaf, LocalExceptionReadout};
use native_throwable_text_abi::Description;
pub mod combined;

/// Original effect IDs used by the service fallback table (android.hardware.vibrator.Effect).
pub const CLICK: i32 = 0;
/// Original double click ID.
pub const DOUBLE_CLICK: i32 = 1;
/// Original tick ID.
pub const TICK: i32 = 2;
/// Original heavy click ID.
pub const HEAVY_CLICK: i32 = 5;
/// Original texture tick ID, following fifteen ringtone IDs.
pub const TEXTURE_TICK: i32 = 21;

/// Original Framework segments. No HAL execution or service policy belongs to these values.
#[derive(Clone, Debug, PartialEq)]
pub enum Segment {
    /// StepSegment: Java's stored duration is int even though the factory accepts long.
    Step {
        /// Normalized amplitude, or original DEFAULT_AMPLITUDE (-1).
        amplitude: f32,
        /// Frequency in Hz; zero requests the device default.
        frequency_hz: f32,
        /// Stored Java int duration after the original long-to-int narrowing.
        duration_ms: i32,
    },
    /// PrebakedSegment, including its retained fallback and strength fields.
    Prebaked {
        /// Original vibrator HAL effect ID.
        effect_id: i32,
        /// Whether unsupported hardware effects permit a service fallback.
        fallback: bool,
        /// Original EffectStrength value.
        strength: i32,
    },
    /// PrimitiveSegment of an original VibrationEffect.Composition.
    Primitive {
        /// Vibrator HAL primitive ID.
        primitive_id: i32,
        /// Original amplitude scale.
        scale: f32,
        /// Pause before the primitive.
        delay_ms: i32,
    },
}
/// Non-repeating Composed effect used by the original constructor resource path.
#[derive(Clone, Debug, PartialEq)]
pub struct VibrationEffect { segments: Vec<Segment> }
impl VibrationEffect {
    /// Original createOneShot(milliseconds, DEFAULT_AMPLITUDE).
    pub fn one_shot_default(milliseconds: i64) -> binder::Result<Self> {
        Self::steps(vec![Segment::Step { amplitude: -1.0, frequency_hz: 0.0, duration_ms: milliseconds as i32 }])
    }
    /// Original createWaveform(timings, -1), starting off and alternating with default amplitude.
    pub fn waveform_off_on(timings: &[i64]) -> binder::Result<Self> {
        Self::steps(timings.iter().enumerate().map(|(index, &duration)| Segment::Step {
            amplitude: if index % 2 == 0 { 0.0 } else { -1.0 }, frequency_hz: 0.0,
            duration_ms: duration as i32,
        }).collect())
    }
    /// Original get(EFFECT_TICK, false): MEDIUM strength, known-valid effect and repeat=-1.
    pub fn prebaked_tick_without_fallback() -> Self {
        Self::prebaked(TICK, false)
    }
    /// Original VibrationEffect.get with MEDIUM strength for predefined policy effects.
    pub fn prebaked(effect_id: i32, fallback: bool) -> Self {
        Self { segments: vec![Segment::Prebaked { effect_id, fallback, strength: 1 }] }
    }
    /// Composition used for the selected Policy feedback curves.
    pub fn primitives(values: &[(i32, f32, i32)]) -> binder::Result<Self> {
        let mut segments = Vec::with_capacity(values.len());
        for &(primitive_id, scale, delay_ms) in values {
            if !(0..=8).contains(&primitive_id) || !(0.0..=1.0).contains(&scale) || delay_ms < 0 {
                return Err(invalid("Invalid vibration primitive"));
            }
            segments.push(Segment::Primitive { primitive_id, scale, delay_ms });
        }
        let value = Self { segments };
        value.validate()?;
        Ok(value)
    }
    fn steps(segments: Vec<Segment>) -> binder::Result<Self> {
        let value = Self { segments };
        value.validate()?;
        Ok(value)
    }
    /// Composed validation for the admitted factory values: Step amplitude/frequency and
    /// Prebaked ID/strength are construction invariants, not accepted unvalidated input.
    pub fn validate(&self) -> binder::Result<()> {
        let mut nonzero = false;
        for segment in &self.segments {
            if let Segment::Step { duration_ms, .. } = segment {
                // Frequency is exactly zero and amplitude is exactly 0 or DEFAULT_AMPLITUDE.
                // Preserve StepSegment duration validation BEFORE Composed's all-zero check.
                if *duration_ms < 0 { return Err(invalid(&format!("duration must be >= 0, got {duration_ms}"))); }
                nonzero |= *duration_ms != 0;
            } else {
                // Original PrebakedSegment duration is unknown (-1), which is nonzero.
                nonzero = true;
            }
        }
        if !nonzero {
            let text = self.segments.iter().map(|segment| match segment {
                Segment::Step { amplitude, duration_ms, .. } => format!(
                    "Step{{amplitude={}, frequencyHz=0.0, duration={duration_ms}}}",
                    if *amplitude == 0.0 { "0.0" } else { "-1.0" }),
                _ => unreachable!("steps receives only original StepSegments"),
            }).collect::<Vec<_>>().join(", ");
            return Err(invalid(&format!("at least one timing must be non-zero (segments=[{text}])")));
        }
        Ok(())
    }
    /// The original stored list; callers cannot alter this value through a borrowed slice.
    pub fn segments(&self) -> &[Segment] { &self.segments }
    /// Current admitted factories all pass the original non-repeating index.
    pub fn repeat_index(&self) -> i32 { -1 }
    /// Original Composed.getDuration: first unknown duration wins, otherwise Java long sum.
    pub fn duration(&self) -> i64 {
        if self.repeat_index() >= 0 { return i64::MAX; }
        let mut total = 0i64;
        for segment in &self.segments {
            let duration = match segment { Segment::Step { duration_ms, .. } => i64::from(*duration_ms),
                Segment::Prebaked { .. } | Segment::Primitive { .. } => -1 };
            if duration < 0 { return duration; }
            total = total.wrapping_add(duration);
        }
        total
    }
}
static LEAF: LocalExceptionReadout = LocalExceptionReadout { print_no_args: None,
    describe: Some(leaf::native_throwable_leaf_describe_utf8), print_stack: Some(leaf::native_throwable_leaf_print),
    leaf_view: Some(leaf::native_throwable_leaf_view), java_error: false, thread_death: false, runtime_exception: true,
    root_view: None, get_cause: None, unknown_host: false, dead_system: false,
};
static INCOMPLETE: LocalExceptionReadout = LocalExceptionReadout { describe: None, ..LEAF };
fn invalid(message: &str) -> Status {
    exception("java.lang.IllegalArgumentException", ExceptionCode::ILLEGAL_ARGUMENT, message)
}
fn exception(class: &'static str, code: ExceptionCode, message: &str) -> Status {
    extern "C" { fn native_stack_trace_capture() -> *mut std::ffi::c_void; }
    let trace = unsafe { native_stack_trace_capture() };
    let description = Description::utf8(class, Some(message));
    let readout = if description.code() == 0 { &LEAF } else { &INCOMPLETE };
    let original = unsafe { binder::LocalException::from_owned(
        leaf::native_throwable_leaf_create(description, trace),
        (readout as *const LocalExceptionReadout).cast(),
        leaf::native_throwable_leaf_retain, leaf::native_throwable_leaf_release) };
    Status::new_exception_str(code, Some(message)).with_local_exception(original)
}
