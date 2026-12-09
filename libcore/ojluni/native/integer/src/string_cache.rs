// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Shared small-decimal UTF-16 value caches. Each slot owns immutable value data,
//! without a String object, identity slot or class declaration. The negative
//! slot zero is unused; the nonnegative slots hold values 0..99.
//! The mutex only makes array-reference access race-free. Construction stays outside it;
//! original check→construct→store→reload order and competing first stores remain possible.
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};
struct SmallDecimals {
    negative: [Option<Arc<Vec<u16>>>; 100],
    nonnegative: [Option<Arc<Vec<u16>>>; 100],
}
static SMALL: Mutex<SmallDecimals> = Mutex::new(SmallDecimals {
    negative: [const { None }; 100],
    nonnegative: [const { None }; 100],
});
fn lock() -> std::sync::MutexGuard<'static, SmallDecimals> {
    SMALL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
/// Decimal UTF-16 value result. Large values get fresh data; small values share
/// this formatter's cached immutable data, separate from IntegerCache.
/// Formatting reuses the existing signed-decimal algorithm; ASCII digits give the same
/// UTF-16 value as the original decimal formatter, without a second codec.
pub fn decimal_value(value: i32) -> Result<Arc<Vec<u16>>, CallbackFailure> {
    let small = (-99..=99).contains(&value);
    if !small {
        return fresh(value);
    }
    let negative = value < 0;
    let index = value.unsigned_abs() as usize;
    let cached = {
        let values = lock();
        if negative {
            values.negative[index].clone()
        } else {
            values.nonnegative[index].clone()
        }
    };
    if let Some(cached) = cached {
        return Ok(cached);
    }
    let created = fresh(value)?;
    let retired = {
        let mut values = lock();
        if negative {
            values.negative[index].replace(created)
        } else {
            values.nonnegative[index].replace(created)
        }
    };
    drop(retired);
    let values = lock();
    Ok(if negative {
        &values.negative[index]
    } else {
        &values.nonnegative[index]
    }
    .as_ref()
    .expect("small decimal value slot after store")
    .clone())
}
fn fresh(value: i32) -> Result<Arc<Vec<u16>>, CallbackFailure> {
    Ok(Arc::new(super::decimal_string(value)?))
}
