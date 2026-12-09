// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! FloatingDecimal's native immutable UTF-16 result in its sole CoreOj owner.
//! Exceptional image buffers remain shared; there is no String object/identity layer.
use std::{collections::TryReserveError,sync::{Arc,OnceLock}};

/// Original exceptional image selected by the numeric producer, not by text lookup.
#[derive(Clone,Copy)]
pub enum Exceptional {
    /// Original B2AC_NOT_A_NUMBER imageString.
    NaN,
    /// Original B2AC_POSITIVE_INFINITY imageString.
    PositiveInfinity,
    /// Original B2AC_NEGATIVE_INFINITY imageString.
    NegativeInfinity,
}
struct Images{positive:Arc<Vec<u16>>,negative:Arc<Vec<u16>>,nan:Arc<Vec<u16>>}
// Same original three static final converter fields, initialized in declaration order.
// Aliases retain the same immutable native value; no object/hash slot is created.
static IMAGES:OnceLock<Images>=OnceLock::new();
fn images()->&'static Images{IMAGES.get_or_init(||Images{
    positive:Arc::new(vec![73,110,102,105,110,105,116,121]),
    negative:Arc::new(vec![45,73,110,102,105,110,105,116,121]),
    nan:Arc::new(vec![78,97,78]),
})}
/// Retains an original static image value.
pub fn exceptional_image(image:Exceptional)->Arc<Vec<u16>>{
    let images=images();match image{
        Exceptional::NaN=>images.nan.clone(),
        Exceptional::PositiveInfinity=>images.positive.clone(),
        Exceptional::NegativeInfinity=>images.negative.clone(),
    }
}
/// Original Float Java-format result. Exceptional values return the same static
/// image; ordinary values keep the mature formatter and allocate only their text.
/// Only a value-buffer allocation fact is returned to the actual Core API throw
/// point; no Throwable object or formatter engine is copied into a client.
pub fn for_float(bits:u32)->Result<Arc<Vec<u16>>,TryReserveError>{
    // Original class initialization precedes even an ordinary conversion.
    let images=images();
    let magnitude=bits&0x7fff_ffff;
    if magnitude>0x7f80_0000{return Ok(images.nan.clone())}
    if magnitude==0x7f80_0000{return Ok(if bits>>31==0{images.positive.clone()}else{images.negative.clone()})}
    let text=super::float_to_string(bits);
    let mut units=Vec::new();units.try_reserve_exact(text.len())?;
    units.extend(text.encode_utf16());Ok(Arc::new(units))
}
