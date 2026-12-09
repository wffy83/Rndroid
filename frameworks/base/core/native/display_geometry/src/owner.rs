// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DisplayShape and RoundedCorners value caches, shared across Framework consumers.
#![allow(missing_docs)]

#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_client;

#[cfg(not(native_framework_libcore))]
extern crate self as native_display_geometry;
#[cfg(not(native_framework_libcore))]
extern crate native_rect;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::{
    ffi::c_void,
    sync::{Arc, Mutex},
};
#[cfg(native_framework_libcore)]
mod factory;
#[cfg(native_framework_libcore)]
mod cutout_specification;
#[cfg(native_framework_libcore)]
pub use factory::{cutout, mask_cutout, resource, rounded_corners, shape, window_corner_radius};
mod parcel_original;
pub use parcel_original::{geometry_read_original, geometry_write_original,
    cutout_read_original, cutout_write_original};

/// # Safety
/// Value is a live reference of kind; emit synchronously borrows the resulting UTF-8 text.
#[no_mangle]
pub unsafe extern "C" fn native_display_geometry_format(
    value: *const c_void,
    kind: i32,
    context: *mut c_void,
    emit: unsafe extern "C" fn(*mut c_void, *const u8, usize),
) {
    let text = match kind {
        0 => {
            let value = &*value.cast::<Shape>();
            let shape = &value._key;
            let spec = shape.spec.as_ref().expect("DisplayShape.toString dereferences original spec");
            let hash = spec.iter().fold(0_i32, |hash, unit| {
                hash.wrapping_mul(31).wrapping_add(i32::from(*unit))
            });
            format!("DisplayShape{{ spec={hash} displayWidth={} displayHeight={} physicalPixelDisplaySizeRatio={} rotation={} offsetX={} offsetY={} scale={}}}",
                shape.width, shape.height, native_float_client::to_string(shape.ratio),
                value.rotation, value.offset_x, value.offset_y, native_float_client::to_string(value.scale))
        }
        1 => {
            let corners = &(*value.cast::<Corners>())._values;
            let values = corners
                .iter()
                .map(|c| {
                    let Some(c) = c else { return "null".to_owned(); };
                    let position = match c[0] {
                        0 => "TopLeft",
                        1 => "TopRight",
                        2 => "BottomRight",
                        3 => "BottomLeft",
                        _ => "Invalid",
                    };
                    format!(
                        "RoundedCorner{{position={position}, radius={}, center=Point({}, {})}}",
                        c[1], c[2], c[3]
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            format!("RoundedCorners{{[{values}]}}")
        }
        _ => unreachable!("paired geometry kind"),
    };
    emit(context, text.as_ptr(), text.len());
}
/// Validates the original nullable spec dereference before its existing formatter.
/// # Safety
/// value is this owner's live allocation of the supplied original geometry kind.
pub unsafe fn geometry_validate_diagnostic(value: *const c_void, kind: i32)
    -> Result<(), native_handler_runtime::CallbackFailure> {
    if kind == 0 && (*value.cast::<Shape>())._key.spec.is_none() {
        return Err(native_throwable_sdk::null_pointer_failure());
    }
    Ok(())
}
/// # Safety
/// Both references are live instances of kind (0 DisplayShape, 1 RoundedCorners,
/// 2 the same CutoutValue allocator used by the DisplayCutout value client).
/// Equality executes in the allocating shared class owner, including its identity fast path.
#[no_mangle]
pub unsafe extern "C" fn native_display_geometry_equals(
    a: *const c_void,
    b: *const c_void,
    kind: i32,
) -> bool {
    if a == b {
        return true;
    }
    match kind {
        0 => *a.cast::<Shape>() == *b.cast::<Shape>(),
        1 => (*a.cast::<Corners>())._values == (*b.cast::<Corners>())._values,
        2 => *a.cast::<CutoutValue>() == *b.cast::<CutoutValue>(),
        _ => unreachable!("paired geometry kind"),
    }
}
#[derive(Clone, PartialEq)]
struct ShapeKey {
    spec: Option<Arc<[u16]>>,
    width: i32,
    height: i32,
    ratio: f32,
}
#[derive(PartialEq)]
struct Shape {
    _key: ShapeKey,
    rotation: i32,
    offset_x: i32,
    offset_y: i32,
    scale: f32,
}
static SHAPE_CACHE: Mutex<Option<(ShapeKey, Arc<Shape>)>> = Mutex::new(None);
fn none_shape() -> Arc<Shape> {
    static VALUE: once_cell::sync::Lazy<Arc<Shape>> = once_cell::sync::Lazy::new(|| {
        Arc::new(Shape {
            _key: ShapeKey {
                spec: Some(Arc::from([])),
                width: 0,
                height: 0,
                ratio: 0.0,
            },
            rotation: 0,
            offset_x: 0,
            offset_y: 0,
            scale: 1.0,
        })
    });
    VALUE.clone()
}
#[derive(Clone, PartialEq)]
struct CornersKey {
    top: i32,
    bottom: i32,
    width: i32,
    height: i32,
    ratio: f32,
}
struct Corners {
    _values: [Option<[i32; 4]>; 4],
}
/// Original RoundedCorners.getRoundedCorner's immediate getRadius consumer.
/// The immutable copied RoundedCorner carrier can fold to this nullable scalar;
/// its isEmpty/null/index behavior and allocating geometry owner stay here.
/// # Safety
/// value is a live same-owner Corners allocation for this synchronous read.
pub unsafe fn rounded_corner_radius(value: *const c_void, position: i32)
    -> Result<Option<i32>, native_handler_runtime::CallbackFailure> {
    let values = &(*value.cast::<Corners>())._values;
    let corner = values.get(position as usize).ok_or_else(||
        native_throwable_sdk::array_index_out_of_bounds_message(Some(
            &format!("length=4; index={position}").to_utf16_vec())))?
        .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    Ok(if corner[1] == 0 || corner[2] <= 0 || corner[3] <= 0 { None } else { Some(corner[1]) })
}
static CORNERS_CACHE: Mutex<Option<(CornersKey, Arc<Corners>)>> = Mutex::new(None);
/// # Safety
/// Spec is a borrowed UTF-8 buffer. Returned handle must be retained/released in this owner.
pub(crate) unsafe fn native_display_shape_create(
    spec: *const u8,
    length: usize,
    width: i32,
    height: i32,
    ratio: f32,
) -> *const c_void {
    let bytes = if length == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(spec, length)
    };
    let key = ShapeKey {
        spec: Some(Arc::from(std::str::from_utf8(bytes).expect("factory UTF-8 spec")
            .to_utf16_vec())),
        width,
        height,
        ratio,
    };
    {
        let cache = SHAPE_CACHE.lock().unwrap();
        if let Some((_, value)) = cache.as_ref().filter(|(old, _)| *old == key) {
            return Arc::into_raw(value.clone()).cast();
        }
    }
    // Original allocation occurs BETWEEN cache lookup and replacement locks, not under one
    // encompassing lock. A constructor does not parse a Path; getPath is a separate operation.
    let value = Arc::new(Shape {
        _key: key.clone(),
        rotation: 0,
        offset_x: 0,
        offset_y: 0,
        scale: 1.0,
    });
    *SHAPE_CACHE.lock().unwrap() = Some((key, value.clone()));
    Arc::into_raw(value).cast()
}
/// # Safety
/// Returned handle is released via kind 1; dimensions/radii are original Java int values.
pub(crate) unsafe fn native_rounded_corners_create(
    top: i32,
    bottom: i32,
    width: i32,
    height: i32,
    ratio: f32,
) -> *const c_void {
    let key = CornersKey {
        top,
        bottom,
        width,
        height,
        ratio,
    };
    {
        let cache = CORNERS_CACHE.lock().unwrap();
        if let Some((_, value)) = cache.as_ref().filter(|(old, _)| *old == key) {
            return Arc::into_raw(value.clone()).cast();
        }
    }
    let mut radii = [top.max(0), bottom.max(0)];
    if ratio != 1.0 {
        for radius in &mut radii {
            *radius = (f64::from(*radius as f32 * ratio) + 0.5) as i32;
        }
    }
    let mut values = [[0; 4]; 4];
    for (position, corner) in values.iter_mut().enumerate() {
        let radius = radii[usize::from(position >= 2)];
        let x = if radius <= 0 {
            0
        } else if position == 0 || position == 3 {
            radius
        } else {
            width.wrapping_sub(radius)
        };
        let y = if radius <= 0 {
            0
        } else if position <= 1 {
            radius
        } else {
            height.wrapping_sub(radius)
        };
        *corner = [position as i32, radius, x, y];
    }
    let value = Arc::new(Corners { _values: values.map(Some) });
    *CORNERS_CACHE.lock().unwrap() = Some((key, value.clone()));
    Arc::into_raw(value).cast()
}
/// # Safety
/// Value is live and kind matches its original allocating class (0 shape, 1 corners,
/// 2 the CutoutValue allocator used by the DisplayCutout value client).
#[no_mangle]
pub unsafe extern "C" fn native_display_geometry_retain(value: *const c_void, kind: i32) {
    match kind {
        0 => Arc::increment_strong_count(value.cast::<Shape>()),
        1 => Arc::increment_strong_count(value.cast::<Corners>()),
        2 => Arc::increment_strong_count(value.cast::<CutoutValue>()),
        _ => unreachable!("paired geometry kind"),
    }
}
/// # Safety
/// Consumes one reference, using the original allocating class's destructor.
#[no_mangle]
pub unsafe extern "C" fn native_display_geometry_release(value: *const c_void, kind: i32) {
    match kind {
        0 => drop(Arc::from_raw(value.cast::<Shape>())),
        1 => drop(Arc::from_raw(value.cast::<Corners>())),
        2 => drop(Arc::from_raw(value.cast::<CutoutValue>())),
        _ => unreachable!("paired geometry kind"),
    }
}

// Original immutable value constructors used by Parcel do not update factory caches.
// Native wire uses the original fields, but is not the Java typed-array envelope.
fn no_corners() -> Arc<Corners> {
    static VALUE: once_cell::sync::Lazy<Arc<Corners>> = once_cell::sync::Lazy::new(|| {
        Arc::new(Corners {
            _values: [Some([0, 0, 0, 0]), Some([1, 0, 0, 0]), Some([2, 0, 0, 0]), Some([3, 0, 0, 0])],
        })
    });
    VALUE.clone()
}
/// Returns one strong reference to DisplayShape.NONE, distinct from the resource factory cache.
#[no_mangle]
pub extern "C" fn native_display_shape_none() -> *const c_void {
    Arc::into_raw(none_shape()).cast()
}
/// Returns one strong reference to RoundedCorners.NO_ROUNDED_CORNERS.
#[no_mangle]
pub extern "C" fn native_rounded_corners_no_corners() -> *const c_void {
    Arc::into_raw(no_corners()).cast()
}

/// # Safety
/// `value` is a live DisplayShape allocated by this owner. The returned
/// reference is independently retained and must be released through kind 0.
#[no_mangle]
pub unsafe extern "C" fn native_display_shape_set_rotation(
    value: *const c_void,
    rotation: i32,
) -> *const c_void {
    let old = &*value.cast::<Shape>();
    Arc::into_raw(Arc::new(Shape {
        _key: old._key.clone(),
        rotation,
        offset_x: old.offset_x,
        offset_y: old.offset_y,
        scale: old.scale,
    }))
    .cast()
}

/// # Safety
/// `value` is a live RoundedCorners allocated by this owner and `rotation`
/// is one of 1..=3. The returned object owns an independent reference.
#[no_mangle]
pub unsafe extern "C" fn native_rounded_corners_rotate(
    value: *const c_void,
    rotation: i32,
    initial_width: i32,
    initial_height: i32,
) -> *const c_void {
    let old = &*value.cast::<Corners>();
    let flipped = rotation == 1 || rotation == 3;
    let width = if flipped {
        initial_height
    } else {
        initial_width
    };
    let height = if flipped {
        initial_width
    } else {
        initial_height
    };
    let mut values = [[0_i32; 4]; 4];
    for (position, corner) in old._values.iter().enumerate() {
        let corner = corner.as_ref().expect("original factory rounded corner is nonnull");
        let rotated = (position as i32 - rotation + 4) % 4;
        let radius = corner[1];
        let x = if radius <= 0 {
            0
        } else if rotated == 0 || rotated == 3 {
            radius
        } else {
            width.wrapping_sub(radius)
        };
        let y = if radius <= 0 {
            0
        } else if rotated <= 1 {
            radius
        } else {
            height.wrapping_sub(radius)
        };
        values[rotated as usize] = [rotated, radius, x, y];
    }
    Arc::into_raw(Arc::new(Corners { _values: values.map(Some) })).cast()
}

/// Original DisplayShape.setScale, used directly by the same-platform InsetsState
/// owner. It creates a new immutable value even when the requested scale equals one.
/// # Safety
/// `value` is a live kind-0 allocation from this owner. The returned strong reference
/// is independently owned and must be adopted/released through the same allocator.
pub unsafe fn display_shape_set_scale(value: *const c_void, scale: f32) -> *const c_void {
    let old = &*value.cast::<Shape>();
    Arc::into_raw(Arc::new(Shape {
        _key: old._key.clone(), rotation: old.rotation,
        offset_x: old.offset_x, offset_y: old.offset_y, scale,
    })).cast()
}

/// Original DisplayShape.setOffset, always a new value in this same allocator.
/// # Safety
/// value is this owner's retained kind-0 object; the returned reference is owned.
pub unsafe fn display_shape_set_offset(value: *const c_void, x: i32, y: i32) -> *const c_void {
    let old = &*value.cast::<Shape>();
    Arc::into_raw(Arc::new(Shape { _key: old._key.clone(), rotation: old.rotation,
        offset_x: x, offset_y: y, scale: old.scale })).cast()
}

/// Original RoundedCorners.inset / insetWithFrame. Null restored corner entries
/// throw at their actual dereference. Empty corners become new position-only
/// values; a clipped nonempty corner retains its radius with zero center.
/// # Safety
/// value is this owner's retained kind-1 object; output owns a reference here.
pub unsafe fn rounded_corners_inset(value: *const c_void, insets: [i32; 4],
    reference_frame: Option<crate::native_rect::Rect>)
    -> Result<*const c_void, native_handler_runtime::CallbackFailure> {
    let old = &*value.cast::<Corners>();
    let [left, top, right, bottom] = insets;
    let mut values = [None; 4];
    for (position, destination) in values.iter_mut().enumerate() {
        let corner = old._values[position].ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let radius = corner[1];
        if radius == 0 || corner[2] <= 0 || corner[3] <= 0 {
            *destination = Some([position as i32, 0, 0, 0]);
            continue;
        }
        let (x, y) = match reference_frame {
            None => (corner[2], corner[3]),
            Some(frame) => {
                let width = frame.right.wrapping_sub(frame.left);
                let height = frame.bottom.wrapping_sub(frame.top);
                (if position == 0 || position == 3 { radius } else { width.wrapping_sub(radius) },
                 if position == 0 || position == 1 { radius } else { height.wrapping_sub(radius) })
            },
        };
        let present = match position {
            0 => radius > top && radius > left,
            1 => radius > top && radius > right,
            2 => radius > bottom && radius > right,
            3 => radius > bottom && radius > left,
            _ => unreachable!("original four-position loop"),
        };
        *destination = Some([position as i32, radius,
            if present { x.wrapping_sub(left) } else { 0 },
            if present { y.wrapping_sub(top) } else { 0 }]);
    }
    Ok(Arc::into_raw(Arc::new(Corners { _values: values })).cast())
}

/// Original RoundedCorners.scale, retaining the same object at one. Otherwise
/// each corner is a distinct value, with Java float-to-int truncation for radius/center.
/// # Safety
/// `value` is a live kind-1 allocation. The output owns one reference in this owner.
pub unsafe fn rounded_corners_scale(value: *const c_void, scale: f32)
    -> Result<*const c_void, native_handler_runtime::CallbackFailure> {
    if scale == 1.0 {
        Arc::increment_strong_count(value.cast::<Corners>());
        return Ok(value);
    }
    let old = &*value.cast::<Corners>();
    let mut values = [[0; 4]; 4];
    for (position, (destination, original)) in values.iter_mut().zip(old._values).enumerate() {
        let original = original.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        *destination = [position as i32, (original[1] as f32 * scale) as i32,
            (original[2] as f32 * scale) as i32, (original[3] as f32 * scale) as i32];
    }
    Ok(Arc::into_raw(Arc::new(Corners { _values: values.map(Some) })).cast())
}

// Resource construction, Parcel and inset/rotation use the same immutable owner.
#[derive(PartialEq)]
struct CutoutValue {
    safe: [i32; 4],
    waterfall: [i32; 4],
    bounds: [[i32; 4]; 4],
    parser: CutoutParserInfo,
}
#[allow(dead_code)]
#[derive(Clone, PartialEq)]
struct CutoutParserInfo {
    display_width: i32,
    display_height: i32,
    physical_width: i32,
    physical_height: i32,
    density: f32,
    spec: Arc<[u16]>,
    rotation: i32,
    scale: f32,
    physical_ratio: f32,
}
/// Original DisplayCutout.toString over its same immutable Parcelable/default payload.
/// # Safety
/// value is a live handle from this owner's Cutout allocator throughout this call.
pub unsafe fn cutout_diagnostic_text(value: *const c_void)
    -> Result<Vec<u16>, native_handler_runtime::CallbackFailure> {
    let cutout = &*value.cast::<CutoutValue>();
    let rect = |r: [i32; 4]| crate::native_rect::Rect { left: r[0], top: r[1], right: r[2], bottom: r[3] }.to_string_native();
    let waterfall = cutout.waterfall;
    let bounds = cutout.bounds.map(rect).join(", ");
    let parser = &cutout.parser;
    let mut text = format!("DisplayCutout{{insets={} waterfall=Insets{{left={}, top={}, right={}, bottom={}}} boundingRect={{Bounds=[{bounds}]}} cutoutPathParserInfo={{CutoutPathParserInfo{{displayWidth={} displayHeight={} physicalDisplayWidth={} physicalDisplayHeight={} density={{{}}} cutoutSpec={{",
        rect(cutout.safe), waterfall[0], waterfall[1], waterfall[2], waterfall[3],
        parser.display_width, parser.display_height, parser.physical_width, parser.physical_height,
        native_float_client::to_string(parser.density)).to_utf16_vec();
    text.extend_from_slice(&parser.spec);
    text.extend(format!("}} rotation={{{}}} scale={{{}}} physicalPixelDisplaySizeRatio={{{}}}}}}}}}",
        parser.rotation, native_float_client::to_string(parser.scale),
        native_float_client::to_string(parser.physical_ratio)).encode_utf16());
    Ok(text)
}
fn no_cutout() -> Arc<CutoutValue> {
    static VALUE: once_cell::sync::Lazy<Arc<CutoutValue>> = once_cell::sync::Lazy::new(|| {
        Arc::new(CutoutValue {
            safe: [0; 4],
            waterfall: [0; 4],
            bounds: [[0; 4]; 4],
            parser: CutoutParserInfo {
                display_width: 0,
                display_height: 0,
                physical_width: 0,
                physical_height: 0,
                density: 0.0,
                spec: Arc::from([]),
                rotation: 0,
                scale: 0.0,
                physical_ratio: 0.0,
            },
        })
    });
    VALUE.clone()
}
/// Returns one strong reference to the process-shared DisplayCutout.NO_CUTOUT identity.
#[no_mangle]
pub extern "C" fn native_display_cutout_no_cutout() -> *const c_void {
    Arc::into_raw(no_cutout()).cast()
}

/// Original ParcelableWrapper.scale creates a new inner cutout, including at one;
/// parser scale is assigned rather than multiplied.
/// # Safety
/// `value` is a live cutout allocation from this owner (static or its scaled derivative).
/// The output owns one reference for the wrapper to adopt with the same release function.
pub unsafe fn display_cutout_scale(value: *const c_void, scale: f32) -> *const c_void {
    let old = &*value.cast::<CutoutValue>();
    let scaled = |coordinates: [i32; 4]| {
        let mut rect = crate::native_rect::Rect { left: coordinates[0], top: coordinates[1],
            right: coordinates[2], bottom: coordinates[3] };
        rect.scale(scale);
        [rect.left, rect.top, rect.right, rect.bottom]
    };
    let safe = scaled(old.safe);
    let bounds = old.bounds.map(scaled);
    let waterfall = scaled(old.waterfall);
    let mut parser = old.parser.clone();
    parser.scale = scale;
    Arc::into_raw(Arc::new(CutoutValue { safe, bounds, waterfall, parser })).cast()
}

/// Original DisplayCutout safe-inset fields, for same-platform Rust readers.
/// # Safety
/// value is retained from this original allocator throughout this read.
pub unsafe fn display_cutout_safe_insets(value: *const c_void) -> [i32; 4] {
    (*value.cast::<CutoutValue>()).safe
}

/// Original DisplayCutout.getWaterfallInsets, reading the same immutable value
/// supplied by its factory, inset/copy or Parcel producer.
/// # Safety
/// value is a live retained DisplayCutout handle from this original owner.
pub unsafe fn display_cutout_waterfall_insets(value: *const c_void) -> [i32; 4] {
    (*value.cast::<CutoutValue>()).waterfall
}

/// Original immutable four bounding Rect values, in left/top/right/bottom order.
/// # Safety
/// value is retained from this DisplayCutout allocator throughout the read.
pub unsafe fn display_cutout_bounds(value: *const c_void) -> [[i32; 4]; 4] {
    (*value.cast::<CutoutValue>()).bounds
}

/// DisplayCutout.getRotated and WmDisplayCutout's initial safe-inset calculation.
///
/// # Safety
/// The value is live and was allocated by this owner. The rotation delta is in 0..=3.
pub unsafe fn display_cutout_for_rotation(value: *const c_void, width: i32,
    height: i32, delta: usize, target_rotation: i32) -> *const c_void {
    use crate::native_rect::Rect;
    let old = &*value.cast::<CutoutValue>();
    let mut bounds = old.bounds;
    let mut waterfall = old.waterfall;
    let mut parser = old.parser.clone();
    if delta != 0 {
        for coordinates in &mut bounds {
            let [left, top, right, bottom] = *coordinates;
            let mut rect = Rect { left, top, right, bottom };
            if !rect.is_empty() {
                rect.rotate_within(width, height, delta as i32);
                *coordinates = [rect.left, rect.top, rect.right, rect.bottom];
            }
        }
        bounds.rotate_left(delta);
        waterfall.rotate_left(delta);
        parser.rotation = target_rotation;
    }
    let (width, height) = if delta % 2 == 0 { (width, height) } else { (height, width) };
    let safe = std::array::from_fn(|side| {
        let [left, top, right, bottom] = bounds[side];
        let inset = if left >= right || top >= bottom { 0 } else {
            [right, bottom, width.wrapping_sub(left), height.wrapping_sub(top)][side].max(0)
        };
        waterfall[side].max(inset)
    });
    Arc::into_raw(Arc::new(CutoutValue { safe, waterfall, bounds, parser })).cast()
}

/// Original DisplayCutout.inset, retaining the original object in both fast
/// returns. Bounds/parser/waterfall are all preserved, including Parcel values.
/// # Safety
/// value is this owner's retained cutout. Output owns one same-owner reference.
pub unsafe fn display_cutout_inset(value: *const c_void, insets: [i32; 4]) -> *const c_void {
    let old = &*value.cast::<CutoutValue>();
    let [left, top, _, _] = insets;
    if insets == [0; 4] || (old.bounds.iter().all(|bounds| bounds[0] >= bounds[2]
        || bounds[1] >= bounds[3]) && old.waterfall == [0; 4]) {
        Arc::increment_strong_count(value.cast::<CutoutValue>());
        return value;
    }
    let inset_value = |mut original: [i32; 4]| {
        for (side, inset) in original.iter_mut().zip(insets) {
            if inset > 0 || *side > 0 { *side = side.wrapping_sub(inset).max(0); }
        }
        original
    };
    let safe = inset_value(old.safe);
    if left == 0 && top == 0 && old.safe == safe {
        Arc::increment_strong_count(value.cast::<CutoutValue>());
        return value;
    }
    let waterfall = inset_value(old.waterfall);
    let mut bounds = old.bounds;
    for bounds in &mut bounds {
        if *bounds != [0; 4] {
            bounds[0] = bounds[0].wrapping_sub(left);
            bounds[2] = bounds[2].wrapping_sub(left);
            bounds[1] = bounds[1].wrapping_sub(top);
            bounds[3] = bounds[3].wrapping_sub(top);
        }
    }
    Arc::into_raw(Arc::new(CutoutValue { safe, waterfall, bounds, parser: old.parser.clone() })).cast()
}

/// Original NO_CUTOUT identity, distinct from any equal scaled/Parcel value.
/// # Safety
/// value is retained from this original allocator.
pub unsafe fn display_cutout_is_static_default(value: *const c_void) -> bool {
    std::ptr::eq(value.cast::<CutoutValue>(), Arc::as_ptr(&no_cutout()))
}

/// # Safety
/// The input is one owned static or derived cutout reference from this allocator.
#[no_mangle]
pub unsafe extern "C" fn native_display_cutout_release_no_cutout(value: *const c_void) {
    drop(Arc::from_raw(value.cast::<CutoutValue>()));
}
/// # Safety
/// Value is live and parcel is an exclusively borrowed AParcel for this call.
#[no_mangle]
pub unsafe extern "C" fn native_display_geometry_write(
    value: *const c_void,
    kind: i32,
    parcel: *mut c_void,
) -> i32 {
    let result = (|| -> Result<(), binder::StatusCode> {
        let mut parcel = binder::binder_impl::BorrowedParcel::from_raw(parcel.cast())
            .ok_or(binder::StatusCode::UNEXPECTED_NULL)?;
        match kind {
            0 => {
                let value = &*value.cast::<Shape>();
                let spec = value._key.spec.as_ref().map(|value| String::from_utf16_lossy(value));
                parcel.write(&spec)?;
                parcel.write(&value._key.width)?;
                parcel.write(&value._key.height)?;
                parcel.write(&value._key.ratio)?;
                parcel.write(&value.rotation)?;
                parcel.write(&value.offset_x)?;
                parcel.write(&value.offset_y)?;
                parcel.write(&value.scale)?;
            }
            1 => {
                let value = &*value.cast::<Corners>();
                let empty = value._values == no_corners()._values;
                parcel.write(&if empty { 0_i32 } else { 1_i32 })?;
                if !empty {
                    for corner in &value._values {
                        let corner = corner.as_ref().ok_or(binder::StatusCode::BAD_VALUE)?;
                        for v in corner {
                            parcel.write(v)?;
                        }
                    }
                }
            }
            _ => return Err(binder::StatusCode::BAD_VALUE),
        }
        Ok(())
    })();
    result.err().map_or(0, |status| status as i32)
}
/// # Safety
/// Parcel's read cursor is exclusively borrowed, output is writable. On success consumes no
/// factory cache entry and returns one strong reference of the requested original class.
#[no_mangle]
pub unsafe extern "C" fn native_display_geometry_read(
    parcel: *mut c_void,
    kind: i32,
    output: *mut *mut c_void,
) -> i32 {
    let result = (|| -> Result<*mut c_void, binder::StatusCode> {
        let parcel = binder::binder_impl::BorrowedParcel::from_raw(parcel.cast())
            .ok_or(binder::StatusCode::UNEXPECTED_NULL)?;
        match kind {
            0 => {
                let spec: String = parcel.read()?;
                let key = ShapeKey {
                    spec: Some(Arc::from(spec.to_utf16_vec())),
                    width: parcel.read()?,
                    height: parcel.read()?,
                    ratio: parcel.read()?,
                };
                let value = Shape {
                    _key: key,
                    rotation: parcel.read()?,
                    offset_x: parcel.read()?,
                    offset_y: parcel.read()?,
                    scale: parcel.read()?,
                };
                Ok(Arc::into_raw(Arc::new(value)).cast_mut().cast())
            }
            1 => {
                if parcel.read::<i32>()? == 0 {
                    return Ok(Arc::into_raw(no_corners()).cast_mut().cast());
                }
                let mut values = [[0; 4]; 4];
                for corner in &mut values {
                    for v in corner {
                        *v = parcel.read()?;
                    }
                }
                Ok(Arc::into_raw(Arc::new(Corners { _values: values.map(Some) }))
                    .cast_mut()
                    .cast())
            }
            _ => Err(binder::StatusCode::BAD_VALUE),
        }
    })();
    match result {
        Ok(value) => {
            *output = value;
            0
        }
        Err(status) => status as i32,
    }
}
