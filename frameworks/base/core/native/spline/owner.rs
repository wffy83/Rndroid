// Copyright (C) 2012 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Complete android.util.Spline.java, including its two original implementations.
//! Arrays are retained, not sampled/copied by a spline constructor. The mutable
//! input carries only this original fixed float[]; no class/array registry exists.
#![deny(warnings)]
#![deny(missing_docs)]
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use native_core_oj::{
    native_java_lang_string::value::SharedUtf16,
    native_string_builder::{Error as BuilderError, StringBuilder},
};
use native_handler_runtime::CallbackFailure;
use std::sync::{
    atomic::{AtomicU32, Ordering},
    Arc,
};

/// Same original Android failure, retaining its exact payload and catch facts.
pub type Result<T> = std::result::Result<T, CallbackFailure>;

/// values / member / one fixed writable original float[] / last alias or spline.
/// Atomic primitive cells preserve nontearing Java float loads/stores and retain
/// their actual raw bits. Length cannot change; neither access invokes callbacks.
#[derive(Clone)]
pub struct FloatArray(Arc<[AtomicU32]>);
impl FloatArray {
    /// Constructs one array from the producer's actual primitive input values.
    /// Later clones retain that SAME array; spline construction never copies it.
    pub fn new(values: &[f32]) -> Result<Self> {
        if values.len() > i32::MAX as usize {
            return Err(native_throwable_sdk::out_of_memory_failure());
        }
        let mut cells = Vec::new();
        cells.try_reserve_exact(values.len()).map_err(oom)?;
        cells.extend(values.iter().map(|value| AtomicU32::new(value.to_bits())));
        Ok(Self(cells.into()))
    }
    /// Original fixed array length.
    pub fn len(&self) -> usize {
        self.0.len()
    }
    /// Whether the fixed array has zero elements.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// Reads one live cell, including the original physical bounds failure.
    pub fn get(&self, index: i32) -> Result<f32> {
        if index < 0 {
            return Err(bounds(self.len(), index));
        }
        self.read(index as usize)
    }
    /// Writes the same live input array, without resizing it or touching tangents.
    pub fn set(&self, index: i32, value: f32) -> Result<()> {
        let cell = if index < 0 {
            None
        } else {
            self.0.get(index as usize)
        };
        let cell = cell.ok_or_else(|| bounds(self.len(), index))?;
        cell.store(value.to_bits(), Ordering::Relaxed);
        Ok(())
    }
    fn read(&self, index: usize) -> Result<f32> {
        self.0
            .get(index)
            .map(|cell| f32::from_bits(cell.load(Ordering::Relaxed)))
            .ok_or_else(|| bounds(self.len(), index as i32))
    }
}

/// values / member / original Native configuration's immutable value array / last
/// control-point/Curve/spline alias. This sealed value channel has NO mutable alias.
#[derive(Clone)]
pub struct ControlPoints(Arc<Vec<f32>>);
impl ControlPoints {
    /// Existing Native value-array construction and allocation policy.
    pub fn new(values: &[f32]) -> Self {
        Self(Arc::new(values.to_vec()))
    }
    /// Borrows the same immutable value array, including Curve's existing read.
    pub fn as_slice(&self) -> &[f32] {
        &self.0
    }
}
#[derive(Clone)]
enum Array {
    Writable(FloatArray),
    Native(ControlPoints),
}
impl Array {
    fn len(&self) -> usize {
        match self {
            Self::Writable(values) => values.len(),
            Self::Native(values) => values.0.len(),
        }
    }
    fn read(&self, index: usize) -> Result<f32> {
        match self {
            Self::Writable(values) => values.read(index),
            Self::Native(values) => values
                .0
                .get(index)
                .copied()
                .ok_or_else(|| bounds(values.0.len(), index as i32)),
        }
    }
}

/// Original abstract Spline and the two implementations' actual string methods.
/// An implementation supplies its actual interpolation; there is no fallback,
/// class lookup or second interpolation algorithm in the Native value facade.
pub trait Spline {
    /// Original live-array interpolation, preserving NaN/bounds/failure behavior.
    fn interpolate(&self, value: f32) -> Result<f32>;
    /// Original implementation's StringBuilder debug string.
    fn to_string(&self) -> Result<SharedUtf16>;
}

const TOO_FEW: &[u16] = &[
    84, 104, 101, 114, 101, 32, 109, 117, 115, 116, 32, 98, 101, 32, 97, 116, 32, 108, 101, 97,
    115, 116, 32, 116, 119, 111, 32, 99, 111, 110, 116, 114, 111, 108, 32, 112, 111, 105, 110, 116,
    115, 46,
];
const STRICT_X: &[u16] = &[
    84, 104, 101, 32, 99, 111, 110, 116, 114, 111, 108, 32, 112, 111, 105, 110, 116, 115, 32, 109,
    117, 115, 116, 32, 97, 108, 108, 32, 104, 97, 118, 101, 32, 115, 116, 114, 105, 99, 116, 108,
    121, 32, 105, 110, 99, 114, 101, 97, 115, 105, 110, 103, 32, 88, 32, 118, 97, 108, 117, 101,
    115, 46,
];
const SHAPE: &[u16] = &[
    84, 104, 101, 114, 101, 32, 109, 117, 115, 116, 32, 98, 101, 32, 97, 116, 32, 108, 101, 97,
    115, 116, 32, 116, 119, 111, 32, 99, 111, 110, 116, 114, 111, 108, 32, 112, 111, 105, 110, 116,
    115, 32, 97, 110, 100, 32, 116, 104, 101, 32, 97, 114, 114, 97, 121, 115, 32, 109, 117, 115,
    116, 32, 98, 101, 32, 111, 102, 32, 101, 113, 117, 97, 108, 32, 108, 101, 110, 103, 116, 104,
    46,
];
const MONOTONIC_Y: &[u16] = &[
    84, 104, 101, 32, 99, 111, 110, 116, 114, 111, 108, 32, 112, 111, 105, 110, 116, 115, 32, 109,
    117, 115, 116, 32, 104, 97, 118, 101, 32, 109, 111, 110, 111, 116, 111, 110, 105, 99, 32, 89,
    32, 118, 97, 108, 117, 101, 115, 46,
];
fn invalid(message: &[u16]) -> CallbackFailure {
    native_throwable_sdk::illegal_argument_message(Some(message))
}
fn oom(_: std::collections::TryReserveError) -> CallbackFailure {
    native_throwable_sdk::out_of_memory_failure()
}
fn bounds(length: usize, index: i32) -> CallbackFailure {
    native_throwable_sdk::array_index_out_of_bounds_message(Some(
        &format!("length={length}; index={index}")
            .encode_utf16()
            .collect::<Vec<_>>(),
    ))
}
fn zeroes(length: usize) -> Result<Box<[f32]>> {
    let mut values = Vec::new();
    values.try_reserve_exact(length).map_err(oom)?;
    values.resize(length, 0.0);
    Ok(values.into_boxed_slice())
}
fn arrays(x: Option<Array>, y: Option<Array>) -> Result<(Array, Array, usize)> {
    let (Some(x), Some(y)) = (x, y) else {
        return Err(invalid(SHAPE));
    };
    if x.len() != y.len() || x.len() < 2 {
        return Err(invalid(SHAPE));
    }
    let n = x.len();
    Ok((x, y, n))
}
fn is_strictly_increasing(values: Option<&Array>) -> Result<bool> {
    let values = values
        .filter(|values| values.len() >= 2)
        .ok_or_else(|| invalid(TOO_FEW))?;
    let mut previous = values.read(0)?;
    for index in 1..values.len() {
        let current = values.read(index)?;
        if current <= previous {
            return Ok(false);
        }
        previous = current;
    }
    Ok(true)
}
fn is_monotonic(values: Option<&Array>) -> Result<bool> {
    let values = values
        .filter(|values| values.len() >= 2)
        .ok_or_else(|| invalid(TOO_FEW))?;
    let mut previous = values.read(0)?;
    for index in 1..values.len() {
        let current = values.read(index)?;
        if current < previous {
            return Ok(false);
        }
        previous = current;
    }
    Ok(true)
}
fn create(x: Option<Array>, y: Option<Array>) -> Result<Arc<dyn Spline + Send + Sync>> {
    if !is_strictly_increasing(x.as_ref())? {
        return Err(invalid(STRICT_X));
    }
    if is_monotonic(y.as_ref())? {
        Ok(Arc::new(MonotoneCubicSpline::construct(x, y)?))
    } else {
        Ok(Arc::new(LinearSpline::construct(x, y)?))
    }
}
/// Original createSpline: X validation precedes Y classification and the selected ctor.
pub fn create_spline(
    x: Option<&FloatArray>,
    y: Option<&FloatArray>,
) -> Result<Arc<dyn Spline + Send + Sync>> {
    create(
        x.cloned().map(Array::Writable),
        y.cloned().map(Array::Writable),
    )
}
/// Original direct cubic factory, with the direct constructor's validation order.
pub fn create_monotone_cubic_spline(
    x: Option<&FloatArray>,
    y: Option<&FloatArray>,
) -> Result<MonotoneCubicSpline> {
    MonotoneCubicSpline::new(x, y)
}
/// Original direct linear factory. Its constructor does NOT reject descending X.
pub fn create_linear_spline(
    x: Option<&FloatArray>,
    y: Option<&FloatArray>,
) -> Result<LinearSpline> {
    LinearSpline::new(x, y)
}

/// x,y / member / SAME original arrays, observed live / this spline DROP.
/// m / member / private constructor-computed tangents / this spline DROP.
/// Constructor-local secants retire on its success/failure; no lifetime graph is expanded.
pub struct MonotoneCubicSpline {
    x: Array,
    y: Array,
    m: Box<[f32]>,
}
impl MonotoneCubicSpline {
    /// Original direct constructor: shape, secant allocation, tangent allocation,
    /// each X interval, then the exact tangent-adjustment checks.
    pub fn new(x: Option<&FloatArray>, y: Option<&FloatArray>) -> Result<Self> {
        Self::construct(
            x.cloned().map(Array::Writable),
            y.cloned().map(Array::Writable),
        )
    }
    fn construct(x: Option<Array>, y: Option<Array>) -> Result<Self> {
        let (x, y, n) = arrays(x, y)?;
        let mut d = zeroes(n - 1)?;
        let mut m = zeroes(n)?;
        for i in 0..n - 1 {
            let h = x.read(i + 1)? - x.read(i)?;
            if h <= 0.0 {
                return Err(invalid(STRICT_X));
            }
            d[i] = (y.read(i + 1)? - y.read(i)?) / h;
        }
        m[0] = d[0];
        for i in 1..n - 1 {
            m[i] = (d[i - 1] + d[i]) * 0.5;
        }
        m[n - 1] = d[n - 2];
        for i in 0..n - 1 {
            if d[i] == 0.0 {
                m[i] = 0.0;
                m[i + 1] = 0.0;
            } else {
                let a = m[i] / d[i];
                let b = m[i + 1] / d[i];
                if a < 0.0 || b < 0.0 {
                    return Err(invalid(MONOTONIC_Y));
                }
                let h = native_core_oj::native_java_math::hypot(f64::from(a), f64::from(b)) as f32;
                if h > 3.0 {
                    let t = 3.0 / h;
                    m[i] *= t;
                    m[i + 1] *= t;
                }
            }
        }
        Ok(Self { x, y, m })
    }
}
impl Spline for MonotoneCubicSpline {
    fn interpolate(&self, value: f32) -> Result<f32> {
        let n = self.x.len();
        if value.is_nan() {
            return Ok(value);
        }
        if value <= self.x.read(0)? {
            return self.y.read(0);
        }
        if value >= self.x.read(n - 1)? {
            return self.y.read(n - 1);
        }
        let mut i = 0;
        while value >= self.x.read(i + 1)? {
            i += 1;
            if value == self.x.read(i)? {
                return self.y.read(i);
            }
        }
        let h = self.x.read(i + 1)? - self.x.read(i)?;
        let t = (value - self.x.read(i)?) / h;
        Ok(
            (self.y.read(i)? * (1.0 + 2.0 * t) + h * self.m[i] * t) * (1.0 - t) * (1.0 - t)
                + (self.y.read(i + 1)? * (3.0 - 2.0 * t) + h * self.m[i + 1] * (t - 1.0)) * t * t,
        )
    }
    fn to_string(&self) -> Result<SharedUtf16> {
        describe(&self.x, &self.y, &self.m, true)
    }
}

/// x,y / member / SAME original arrays, observed live / this spline DROP.
/// m / member / private constructor-computed slopes / this spline DROP.
pub struct LinearSpline {
    x: Array,
    y: Array,
    m: Box<[f32]>,
}
impl LinearSpline {
    /// Original direct constructor only validates shape, then computes slopes.
    /// Zero/negative/NaN X intervals retain their original IEEE-754 arithmetic.
    pub fn new(x: Option<&FloatArray>, y: Option<&FloatArray>) -> Result<Self> {
        Self::construct(
            x.cloned().map(Array::Writable),
            y.cloned().map(Array::Writable),
        )
    }
    fn construct(x: Option<Array>, y: Option<Array>) -> Result<Self> {
        let (x, y, n) = arrays(x, y)?;
        let mut m = zeroes(n - 1)?;
        for i in 0..n - 1 {
            m[i] = (y.read(i + 1)? - y.read(i)?) / (x.read(i + 1)? - x.read(i)?);
        }
        Ok(Self { x, y, m })
    }
}
impl Spline for LinearSpline {
    fn interpolate(&self, value: f32) -> Result<f32> {
        let n = self.x.len();
        if value.is_nan() {
            return Ok(value);
        }
        if value <= self.x.read(0)? {
            return self.y.read(0);
        }
        if value >= self.x.read(n - 1)? {
            return self.y.read(n - 1);
        }
        let mut i = 0;
        while value >= self.x.read(i + 1)? {
            i += 1;
            if value == self.x.read(i)? {
                return self.y.read(i);
            }
        }
        Ok(self.y.read(i)? + self.m[i] * (value - self.x.read(i)?))
    }
    fn to_string(&self) -> Result<SharedUtf16> {
        describe(&self.x, &self.y, &self.m, false)
    }
}

fn builder_failure(error: BuilderError) -> CallbackFailure {
    match error {
        BuilderError::Allocation(message) => match message {
            Some(message) => native_throwable_sdk::out_of_memory_message(Some(
                &message.encode_utf16().collect::<Vec<_>>(),
            )),
            None => native_throwable_sdk::out_of_memory_failure(),
        },
        BuilderError::StringBounds(message) => {
            native_throwable_sdk::string_index_out_of_bounds_message(Some(
                &message.encode_utf16().collect::<Vec<_>>(),
            ))
        }
        BuilderError::Bounds(message) => native_throwable_sdk::index_out_of_bounds_message(Some(
            &message.encode_utf16().collect::<Vec<_>>(),
        )),
        BuilderError::NegativeSize(size) => native_throwable_sdk::negative_array_size_message(
            Some(&size.to_string().encode_utf16().collect::<Vec<_>>()),
        ),
        BuilderError::ArrayBounds { length, index } => bounds(length, index),
    }
}
fn append(builder: &StringBuilder, units: &[u16]) -> Result<()> {
    builder.append_utf16(Some(units)).map_err(builder_failure)
}
fn append_float(builder: &StringBuilder, value: f32) -> Result<()> {
    // Same Core FloatingDecimal algorithm. Its f32 Java-format result is ASCII
    // and at most 15 characters (nine digits and exponent -45..38). This stack
    // transcode allocates no extra String object or UTF-16 value buffer.
    let text = native_core_oj::native_floating_decimal::float_to_string(value.to_bits());
    let mut units = [0u16; 32];
    assert!(text.len() <= units.len(), "original Float format bound");
    for (index, byte) in text.bytes().enumerate() {
        units[index] = u16::from(byte);
    }
    append(builder, &units[..text.len()])
}
fn describe(x: &Array, y: &Array, m: &[f32], cubic: bool) -> Result<SharedUtf16> {
    let builder = StringBuilder::new().map_err(builder_failure)?;
    let n = x.len();
    if cubic {
        append(
            &builder,
            &[
                77, 111, 110, 111, 116, 111, 110, 101, 67, 117, 98, 105, 99, 83, 112, 108, 105,
                110, 101, 123, 91,
            ],
        )?;
    } else {
        append(
            &builder,
            &[
                76, 105, 110, 101, 97, 114, 83, 112, 108, 105, 110, 101, 123, 91,
            ],
        )?;
    }
    for i in 0..n {
        if i != 0 {
            append(&builder, &[44, 32])?;
        }
        append(&builder, &[40])?;
        append_float(&builder, x.read(i)?)?;
        append(&builder, &[44, 32])?;
        append_float(&builder, y.read(i)?)?;
        if cubic || i < n - 1 {
            append(&builder, &[58, 32])?;
            append_float(&builder, m[i])?;
        }
        append(&builder, &[41])?;
    }
    append(&builder, &[93, 125])?;
    builder
        .string_value()
        .map_err(builder_failure)
}

/// Existing Native value facade. inner / member / SAME original Spline / DROP.
/// Its constructors accept sealed immutable ControlPoints and the original
/// factories validate their shape. With stable last-X and n>=2 the
/// search cannot pass n-2 (last-X either clamps or stops it), even with NaNs.
/// No mutable array can enter this facade; the original mutable API above keeps
/// its real fallible interpolation. This is not a second interpolation engine.
pub struct NativeSpline(Arc<dyn Spline + Send + Sync>);
impl NativeSpline {
    /// Existing Native constructor; preserves the original factory's actual CF.
    pub fn new(x: &ControlPoints, y: &ControlPoints) -> Result<Self> {
        create(
            Some(Array::Native(x.clone())),
            Some(Array::Native(y.clone())),
        )
        .map(Self)
    }
    /// Original explicit linear mapping for device configurations that request it.
    pub fn new_linear(x: &ControlPoints, y: &ControlPoints) -> Result<Self> {
        let spline = LinearSpline::construct(Some(Array::Native(x.clone())), Some(Array::Native(y.clone())))?;
        Ok(Self(Arc::new(spline)))
    }
    /// Existing infallible immutable-value read; only unreachable shape errors panic.
    pub fn interpolate(&self, value: f32) -> f32 {
        self.0
            .interpolate(value)
            .expect("immutable validated control-point array bounds")
    }
    /// Same implementation's original debug String, without a local renderer.
    pub fn to_string(&self) -> Result<SharedUtf16> {
        self.0.to_string()
    }
}
