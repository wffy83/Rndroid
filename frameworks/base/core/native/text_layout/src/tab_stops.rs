// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Layout.TabStops: private stop array, reused across paragraph resets.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::SpanLease;
use std::sync::{Arc, Mutex};

struct Fields {
    stops: Option<Arc<Mutex<Box<[f32]>>>>,
    number_of_stops: usize,
    increment: f32,
}

/// Original Layout.TabStops allocation. Its private array is never replaced by
/// a value snapshot when a reset reuses the old storage.
pub struct TabStops { fields: Mutex<Fields> }
impl TabStops {
    /// Original constructor invokes reset on initially null stops.
    /// The caller retains the complete original span-array snapshot through return.
    pub fn new(increment: f32, spans: Option<&[SpanLease]>) -> Result<Self, CallbackFailure> {
        let result = Self { fields: Mutex::new(Fields {
            stops: None, number_of_stops: 0, increment: 0.0,
        }) };
        result.reset(increment, spans)?;
        Ok(result)
    }
    /// Original reset commits increment first, private array identity only after
    /// all virtual getters/sorting, and numberOfStops last. A getter failure may
    /// therefore leave writes in the old array but must not publish a new array.
    pub fn reset(&self, increment: f32, spans: Option<&[SpanLease]>)
        -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).increment = increment;
        let mut count = 0;
        if let Some(spans) = spans {
            let mut stops = self.fields.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).stops.clone();
            for span in spans {
                if let Some(tab) = span.span().object().tab_stop_span() {
                    if stops.is_none() {
                        stops = Some(new_stops(10)?);
                    } else if count == stops.as_ref().unwrap().lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner).len() {
                        let length = (count as i32).wrapping_mul(2);
                        if length < 0 { return Err(native_throwable_sdk::negative_array_size_message(Some(
                            &length.to_string().to_utf16_vec()))); }
                        let next = new_stops(length as usize)?;
                        {
                            let source = stops.as_ref().unwrap().lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                            next.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[..count]
                                .copy_from_slice(&source[..count]);
                        }
                        stops = Some(next);
                    }
                    // No TabStops/array monitor spans a user-overridden getter.
                    let value = span.call(|_| tab.tab_stop())?;
                    stops.as_ref().unwrap().lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)[count] = value as f32;
                    count += 1;
                }
            }
            if count > 1 {
                // Every entry came from an int, so this prefix cannot contain NaN.
                stops.as_ref().unwrap().lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)[..count]
                    .sort_by(|a, b| a.partial_cmp(b).unwrap());
            }
            let retired = {
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let same = match (&fields.stops, &stops) {
                    (Some(old), Some(new)) => Arc::ptr_eq(old, new),
                    (None, None) => true,
                    _ => false,
                };
                if same { None } else { std::mem::replace(&mut fields.stops, stops) }
            };
            drop(retired);
        }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).number_of_stops = count;
        Ok(())
    }
    /// Original first explicit stop strictly after h; default uses Java's float
    /// to int conversion, not floor (which differs for negative values).
    pub fn next_tab(&self, h: f32) -> f32 {
        let (count, stops, increment) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.number_of_stops, fields.stops.clone(), fields.increment)
        };
        if count > 0 {
            let stops = stops.unwrap();
            let stops = stops.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            for &stop in &stops[..count] { if stop > h { return stop; } }
        }
        Self::next_default_stop(h, increment)
    }
    /// Original static nextDefaultStop, including zero/negative increment values.
    pub fn next_default_stop(h: f32, increment: f32) -> f32 {
        (((h + increment) / increment) as i32) as f32 * increment
    }
}
fn new_stops(length: usize) -> Result<Arc<Mutex<Box<[f32]>>>, CallbackFailure> {
    let mut values = Vec::new();
    values.try_reserve_exact(length).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    values.resize(length, 0.0);
    Ok(Arc::new(Mutex::new(values.into_boxed_slice())))
}
