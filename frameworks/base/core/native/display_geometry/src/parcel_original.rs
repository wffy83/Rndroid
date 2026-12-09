// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Parcelable field codecs in the allocating display-value owner.
//! Factory/resource caches are not consulted or rewritten by a Parcel constructor.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{Shape, ShapeKey, Corners, CutoutValue, CutoutParserInfo, no_corners, no_cutout};
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};
fn original<T>(value: binder::Result<T>) -> Result<T, CallbackFailure> {
    value.map_err(native_binder_failure_sdk::status_to_callback_failure)
}
fn read_rectangle(parcel: &BorrowedParcel<'_>) -> Option<[i32; 4]> {
    if proxy::read_int(parcel) == 0 { None } else {
        Some([proxy::read_int(parcel), proxy::read_int(parcel), proxy::read_int(parcel), proxy::read_int(parcel)])
    }
}
fn write_rectangle(parcel: &mut BorrowedParcel<'_>, rectangle: Option<[i32; 4]>) -> Result<(), CallbackFailure> {
    original(proxy::write_int(parcel, i32::from(rectangle.is_some())))?;
    if let Some(rectangle) = rectangle {
        for value in rectangle { original(proxy::write_int(parcel, value))?; }
    }
    Ok(())
}
fn read_four_rectangles(parcel: &BorrowedParcel<'_>) -> Result<[Option<[i32; 4]>; 4], CallbackFailure> {
    if proxy::read_int(parcel) != 4 {
        return Err(native_throwable_sdk::runtime_exception_message(Some(&
            "bad array lengths".to_utf16_vec())));
    }
    let mut bounds = [None; 4];
    for bounds in &mut bounds { *bounds = read_rectangle(parcel); }
    Ok(bounds)
}
/// Original DisplayShape/RoundedCorners creator, without a typed-object presence flag.
/// The returned reference belongs to this allocator; the same class client must adopt it.
pub fn geometry_read_original(parcel: &BorrowedParcel<'_>, kind: i32)
    -> Result<*const c_void, CallbackFailure> {
    match kind {
        0 => {
            let spec = proxy::read_string8_utf16(parcel).map(Arc::from);
            let width = proxy::read_int(parcel);
            let height = proxy::read_int(parcel);
            let ratio = proxy::read_float(parcel);
            let rotation = proxy::read_int(parcel);
            let offset_x = proxy::read_int(parcel);
            let offset_y = proxy::read_int(parcel);
            let scale = proxy::read_float(parcel);
            Ok(Arc::into_raw(Arc::new(Shape { _key: ShapeKey { spec, width, height, ratio },
                rotation, offset_x, offset_y, scale })).cast())
        }
        1 => {
            if proxy::read_int(parcel) == 0 { return Ok(Arc::into_raw(no_corners()).cast()); }
            let _values = read_four_rectangles(parcel)?;
            Ok(Arc::into_raw(Arc::new(Corners { _values })).cast())
        }
        _ => unreachable!("paired original geometry class"),
    }
}
/// Original Parcelable, without a typed-object presence flag. RoundedCorners
/// compares its actual values to NO_ROUNDED_CORNERS; DisplayShape writes String8.
/// # Safety
/// value is retained from this owner and kind identifies its actual class.
pub unsafe fn geometry_write_original(value: *const c_void, kind: i32,
    parcel: &mut BorrowedParcel<'_>, _flags: i32) -> Result<(), CallbackFailure> {
    match kind {
        0 => {
            let value = &*value.cast::<Shape>();
            original(proxy::write_string8_utf16(parcel, value._key.spec.as_deref()))?;
            original(proxy::write_int(parcel, value._key.width))?;
            original(proxy::write_int(parcel, value._key.height))?;
            original(proxy::write_float(parcel, value._key.ratio))?;
            original(proxy::write_int(parcel, value.rotation))?;
            original(proxy::write_int(parcel, value.offset_x))?;
            original(proxy::write_int(parcel, value.offset_y))?;
            original(proxy::write_float(parcel, value.scale))
        }
        1 => {
            let value = &*value.cast::<Corners>();
            let empty = value._values == no_corners()._values;
            original(proxy::write_int(parcel, if empty { 0 } else { 1 }))?;
            if !empty {
                original(proxy::write_int(parcel, 4))?;
                for corner in value._values { write_rectangle(parcel, corner)?; }
            }
            Ok(())
        }
        _ => unreachable!("paired original geometry class"),
    }
}
/// Original DisplayCutout.ParcelableWrapper.readCutoutFromParcel. A null result
/// is retained as null; only variant zero selects the same static NO_CUTOUT.
pub fn cutout_read_original(parcel: &BorrowedParcel<'_>)
    -> Result<Option<*const c_void>, CallbackFailure> {
    match proxy::read_int(parcel) {
        -1 => return Ok(None),
        0 => return Ok(Some(Arc::into_raw(no_cutout()).cast())),
        _ => (),
    }
    let safe = read_rectangle(parcel).unwrap_or([0; 4]);
    let bounds = read_four_rectangles(parcel)?;
    let waterfall = read_rectangle(parcel).unwrap_or([0; 4]);
    let display_width = proxy::read_int(parcel);
    let display_height = proxy::read_int(parcel);
    let physical_width = proxy::read_int(parcel);
    let physical_height = proxy::read_int(parcel);
    let density = proxy::read_float(parcel);
    let spec = Arc::from(proxy::read_string16(parcel).unwrap_or_default());
    let rotation = proxy::read_int(parcel);
    let scale = proxy::read_float(parcel);
    let physical_ratio = proxy::read_float(parcel);
    // Original constructor validates Bounds after all preceding reads and parser-info
    // construction. Rect[] has the creator's fixed length, but elements may be null.
    if bounds.iter().any(Option::is_none) {
        let rectangles = bounds.iter().map(|bounds| match bounds {
            None => "null".to_owned(),
            Some([left, top, right, bottom]) => format!("Rect({left}, {top} - {right}, {bottom})"),
        }).collect::<Vec<_>>().join(", ");
        return Err(native_throwable_sdk::illegal_argument_message(Some(&
            format!("rects must have non-null elements: rects=[{rectangles}]").to_utf16_vec())));
    }
    let bounds = bounds.map(|bounds| bounds.expect("original Bounds validated each non-null element"));
    Ok(Some(Arc::into_raw(Arc::new(CutoutValue { safe, waterfall, bounds,
        parser: CutoutParserInfo { display_width, display_height, physical_width, physical_height,
            density, spec, rotation, scale, physical_ratio } })).cast()))
}
/// Original wrapper writer: identity, not equality, selects variant zero.
/// # Safety
/// Every nonnull reference is retained from the same DisplayCutout allocator.
pub unsafe fn cutout_write_original(value: Option<*const c_void>,
    parcel: &mut BorrowedParcel<'_>, _flags: i32) -> Result<(), CallbackFailure> {
    let value = match value {
        None => return original(proxy::write_int(parcel, -1)),
        Some(value) if std::ptr::eq(value.cast::<CutoutValue>(), Arc::as_ptr(&no_cutout())) =>
            return original(proxy::write_int(parcel, 0)),
        Some(value) => &*value.cast::<CutoutValue>(),
    };
    original(proxy::write_int(parcel, 1))?;
    write_rectangle(parcel, Some(value.safe))?;
    original(proxy::write_int(parcel, 4))?;
    for bounds in value.bounds { write_rectangle(parcel, Some(bounds))?; }
    write_rectangle(parcel, Some(value.waterfall))?;
    original(proxy::write_int(parcel, value.parser.display_width))?;
    original(proxy::write_int(parcel, value.parser.display_height))?;
    original(proxy::write_int(parcel, value.parser.physical_width))?;
    original(proxy::write_int(parcel, value.parser.physical_height))?;
    original(proxy::write_float(parcel, value.parser.density))?;
    original(proxy::write_string16(parcel, Some(&value.parser.spec)))?;
    original(proxy::write_int(parcel, value.parser.rotation))?;
    original(proxy::write_float(parcel, value.parser.scale))?;
    original(proxy::write_float(parcel, value.parser.physical_ratio))
}

