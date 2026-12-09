// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/InsetsSource.java
// Copyright (C) 2018 The Android Open Source Project

//! The original shared android.view.InsetsSource allocation and ID arithmetic.

#[cfg(not(native_framework_libcore))]
extern crate self as native_insets_source;
#[cfg(not(native_framework_libcore))]
extern crate native_rect;
#[cfg(not(native_framework_libcore))]
extern crate native_window_insets;

use std::ffi::c_void;
use std::sync::{Arc, Mutex};
mod sdk_owner;
pub use sdk_owner::{source_reference, source_from_borrowed_reference};

// InsetsSource's two independently allocated Rect field objects and Java-zeroed
// scalars. DEFAULT_VISIBLE excludes only IME; constructors share this owner.
#[allow(dead_code)] // Remaining source reads are later WindowInsets consumers.
#[derive(Clone)]
struct SourceFields {
    frame: [i32; 4],
    visible_frame: Option<[i32; 4]>,
    visible: bool,
    insets_rounded_corner_frame: bool,
    tmp_frame: [i32; 4],
    flags: i32,
}

#[allow(dead_code)] // ID/type reads are reached with later source dispatch.
struct Source {
    id: i32,
    kind: i32,
    fields: Mutex<SourceFields>,
}

/// Original InsetsSource Parcel constructor in this same allocator; the final ID
/// and type are read directly, not reconstructed from type bits or a caller identity.
pub fn source_read_from_parcel(parcel: &binder::binder_impl::BorrowedParcel<'_>) -> *const c_void {
    use native_binder_death::proxy;
    let id = proxy::read_int(parcel);
    let kind = proxy::read_int(parcel);
    let frame = [proxy::read_int(parcel), proxy::read_int(parcel), proxy::read_int(parcel), proxy::read_int(parcel)];
    let visible_frame = if proxy::read_int(parcel) == 0 { None } else {
        Some([proxy::read_int(parcel), proxy::read_int(parcel), proxy::read_int(parcel), proxy::read_int(parcel)])
    };
    let visible = proxy::read_int(parcel) != 0;
    let flags = proxy::read_int(parcel);
    let insets_rounded_corner_frame = proxy::read_int(parcel) != 0;
    Arc::into_raw(Arc::new(Source { id, kind, fields: Mutex::new(SourceFields {
        frame, visible_frame, visible, flags, insets_rounded_corner_frame, tmp_frame: [0; 4],
    }) })).cast()
}

/// Original InsetsSource.writeToParcel with the actual mutable frame/source fields.
/// # Safety
/// source is a retained handle from this allocator and its enclosing Android owner
/// preserves the source read interval. No source field guard spans a Parcel call.
pub unsafe fn source_write_to_parcel(source: *const c_void,
    parcel: &mut binder::binder_impl::BorrowedParcel<'_>, _flags: i32)
    -> Result<(), native_handler_runtime::CallbackFailure> {
    use native_binder_death::proxy;
    let original = native_binder_failure_sdk::status_to_callback_failure;
    let source = &*source.cast::<Source>();
    proxy::write_int(parcel, source.id).map_err(original)?;
    proxy::write_int(parcel, source.kind).map_err(original)?;
    let frame = source.fields.lock().unwrap().frame;
    for value in frame { proxy::write_int(parcel, value).map_err(original)?; }
    let frame = source.fields.lock().unwrap().visible_frame;
    proxy::write_int(parcel, i32::from(frame.is_some())).map_err(original)?;
    if let Some(frame) = frame { for value in frame { proxy::write_int(parcel, value).map_err(original)?; } }
    let visible = source.fields.lock().unwrap().visible;
    proxy::write_int(parcel, i32::from(visible)).map_err(original)?;
    let flags = source.fields.lock().unwrap().flags;
    proxy::write_int(parcel, flags).map_err(original)?;
    let rounded = source.fields.lock().unwrap().insets_rounded_corner_frame;
    proxy::write_int(parcel, i32::from(rounded)).map_err(original)
}


/// Original InsetsSource.getId, for same-platform Rust callers of this allocator.
/// This is not a C/APP interface or a second InsetsSource implementation.
/// # Safety
/// `source` is a live handle created by this owner, retained throughout this read.
pub unsafe fn source_id(source: *const c_void) -> i32 {
    (*source.cast::<Source>()).id
}

/// Original InsetsSource.getFlags on this same source allocation.
/// # Safety
/// `source` is retained from this owner for the read. Its enclosing Android
/// owner preserves the original interval; the short field borrow ends here.
pub unsafe fn source_flags(source: *const c_void) -> i32 {
    (*source.cast::<Source>()).fields.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).flags
}

/// Original InsetsSource.setFlags on this same allocation.
/// # Safety
/// `source` is retained and its enclosing Android owner serializes mutation.
pub unsafe fn source_set_flags(source: *const c_void, flags: i32) {
    (*source.cast::<Source>()).fields.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).flags = flags;
}

/// Original InsetsSource.isVisible on the same mutable source allocation.
/// # Safety
/// `source` is a live handle from this owner. Its enclosing Android lock preserves
/// the original read interval; the short fields borrow ends before any caller callback.
pub unsafe fn source_is_visible(source: *const c_void) -> bool {
    (*source.cast::<Source>()).fields.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).visible
}

/// Original isUserControllable, reading the same nullable visible Rect.
/// # Safety
/// The source is retained from this owner and serialized by its enclosing Android owner.
pub unsafe fn source_is_user_controllable(source: *const c_void) -> bool {
    (*source.cast::<Source>()).fields.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).visible_frame
        .map_or(true, |frame| frame[0] < frame[2] && frame[1] < frame[3])
}

/// Original InsetsSource.setVisible; copying a source remains a distinct operation.
/// # Safety
/// `source` is live and the enclosing Android owner serializes this mutation.
pub unsafe fn source_set_visible(source: *const c_void, visible: bool) {
    (*source.cast::<Source>()).fields.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).visible = visible;
}

/// Original InsetsSource.setVisibleFrame on the same source allocation.
/// # Safety
/// `source` is live and its enclosing Android owner serializes the update.
pub unsafe fn source_set_visible_frame(source: *const c_void, frame: Option<[i32; 4]>) {
    (*source.cast::<Source>()).fields.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).visible_frame = frame;
}

/// Original InsetsSource.setInsetsRoundedCornerFrame on this source.
/// # Safety
/// `source` is live and its enclosing Android owner serializes the update.
pub unsafe fn source_set_rounded_corner_frame(source: *const c_void, rounded: bool) {
    (*source.cast::<Source>()).fields.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).insets_rounded_corner_frame = rounded;
}

/// Original InsetsSource.insetsRoundedCornerFrame reads the same live source.
/// # Safety
/// `source` is a retained handle from this owner; no ownership is transferred.
pub unsafe fn source_rounded_corner_frame(source: *const c_void) -> bool {
    (*source.cast::<Source>()).fields.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).insets_rounded_corner_frame
}

/// Original InsetsSource.getFrame values, without replacing the shared Rect.
/// # Safety
/// `source` is live and serialized by its enclosing Android owner.
pub unsafe fn source_frame(source: *const c_void) -> [i32; 4] {
    (*source.cast::<Source>()).fields.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).frame
}

/// Original nullable InsetsSource.getVisibleFrame values.
/// # Safety
/// `source` is live and serialized by its enclosing Android owner.
pub unsafe fn source_visible_frame(source: *const c_void) -> Option<[i32; 4]> {
    (*source.cast::<Source>()).fields.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).visible_frame
}

/// Original InsetsSource.set(other). The receiver and its temporary Rect keep
/// their identities; this is not the copy constructor or a replacement Source.
/// # Safety
/// Both handles are live, from this allocator, and serialized by the enclosing
/// Android owner. The two field borrows do not overlap.
pub unsafe fn source_set(source: *const c_void, other: *const c_void) {
    let other = (*other.cast::<Source>()).fields.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    let mut fields = (*source.cast::<Source>()).fields.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    fields.frame = other.frame;
    fields.visible_frame = other.visible_frame;
    fields.visible = other.visible;
    fields.flags = other.flags;
    fields.insets_rounded_corner_frame = other.insets_rounded_corner_frame;
}

/// Original InsetsState.scale's frame then nullable-visible-frame mutations on this
/// same Source. This does not copy the Source or normalize a null visible frame.
/// # Safety
/// `source` is live and its enclosing Android owner serializes these Rect updates.
pub unsafe fn source_scale_frames(source: *const c_void, scale: f32) {
    let source = &*source.cast::<Source>();
    let mut fields = source.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let scaled = |coordinates: &mut [i32; 4]| {
        let mut rect = crate::native_rect::Rect { left: coordinates[0], top: coordinates[1],
            right: coordinates[2], bottom: coordinates[3] };
        rect.scale(scale);
        *coordinates = [rect.left, rect.top, rect.right, rect.bottom];
    };
    scaled(&mut fields.frame);
    if let Some(frame) = fields.visible_frame.as_mut() { scaled(frame); }
}

/// Allocates the original display-cutout InsetsSource object with its two
/// separate Rect fields and default-visible state.
pub(crate) fn native_insets_source_new_display_cutout(id: i32) -> *const c_void {
    new_source(id, 1 << 7)
}

/// Allocates the original IME InsetsSource, initially not visible.
pub(crate) fn native_insets_source_new_ime(id: i32) -> *const c_void {
    new_source(id, 1 << 3)
}

/// Original InsetsSource(id, type), in the same allocator as the specialized constructors.
/// The returned reference must be adopted by this owner's stateless InsetsSource client.
pub fn source_new(id: i32, kind: i32) -> *const c_void { new_source(id, kind) }

fn new_source(id: i32, kind: i32) -> *const c_void {
    let source = Source { id, kind, fields: Mutex::new(SourceFields {
        frame: [0; 4], visible_frame: None, visible: (!(1 << 3) & kind) != 0,
        insets_rounded_corner_frame: false, tmp_frame: [0; 4], flags: 0,
    }) };
    Arc::into_raw(Arc::new(source)).cast()
}

/// InsetsSource(InsetsSource): copy the observable fields, but allocate a fresh temporary Rect.
/// # Safety
/// `source` is live and its external owner lock serializes the operation as in Java.
pub(crate) unsafe fn native_insets_source_copy(source: *const c_void) -> *const c_void {
    let source = &*source.cast::<Source>();
    let mut fields = source.fields.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    fields.tmp_frame = [0; 4];
    Arc::into_raw(Arc::new(Source {
        id: source.id, kind: source.kind, fields: Mutex::new(fields),
    })).cast()
}

/// InsetsSource.equals(other), with the default excludeInvisibleImeFrames=false.
/// # Safety
/// Both sources are live. Their external owner lock retains the Java comparison interval.
pub(crate) unsafe fn native_insets_source_equals(
    source: *const c_void, other: *const c_void,
) -> bool {
    if source == other { return true; }
    let source = &*source.cast::<Source>();
    let other = &*other.cast::<Source>();
    if source.id != other.id || source.kind != other.kind { return false; }
    // Do not nest additional Rust data locks for an operation already serialized by WMS.
    let left = source.fields.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    let right = other.fields.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    left.visible == right.visible && left.flags == right.flags
        && left.visible_frame == right.visible_frame
        && left.insets_rounded_corner_frame == right.insets_rounded_corner_frame
        && left.frame == right.frame
}

/// # Safety
/// `source` is one live InsetsSource reference returned by this owner.
#[cfg_attr(not(native_framework_libcore), no_mangle)]
pub unsafe extern "C" fn native_insets_source_retain(source: *const c_void) {
    Arc::increment_strong_count(source.cast::<Source>());
}

/// # Safety
/// Consumes one live InsetsSource reference returned by this owner.
#[cfg_attr(not(native_framework_libcore), no_mangle)]
pub unsafe extern "C" fn native_insets_source_release(source: *const c_void) {
    drop(Arc::from_raw(source.cast::<Source>()));
}

/// # Safety
/// `source` is live; this mutates its original mFrame Rect in place.
pub(crate) unsafe fn native_insets_source_set_frame(
    source: *const c_void, left: i32, top: i32, right: i32, bottom: i32,
) {
    let source = &*source.cast::<Source>();
    source.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).frame =
        [left, top, right, bottom];
}

/// # Safety
/// `source` is one live InsetsSource reference returned by this owner.
pub(crate) unsafe fn native_insets_source_type(source: *const c_void) -> i32 {
    (*source.cast::<Source>()).kind
}

/// API-34 InsetsSource.calculateInsets(relativeFrame, ignoreVisibility) on the retained source.
/// # Safety
/// `source` is live and `out` points to four writable i32 values in left/top/right/bottom order.
#[allow(clippy::too_many_arguments)]
pub(crate) unsafe fn native_insets_source_calculate_insets(
    source: *const c_void, left: i32, top: i32, right: i32, bottom: i32,
    ignore_visibility: bool, out: *mut i32,
) {
    let source = &*source.cast::<Source>();
    let mut fields = source.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let frame = fields.frame;
    let result = calculate_insets(&mut fields, source.kind, frame,
        [left, top, right, bottom], ignore_visibility);
    std::ptr::copy_nonoverlapping(result.as_ptr(), out, result.len());
}

/// Original calculateVisibleInsets selects the same nullable visible frame and
/// invokes the original private calculator with ignoreVisibility=false.
/// # Safety
/// `source` is retained from this allocator and its enclosing Android owner
/// serializes the read and same mTmpFrame write, as for calculateInsets.
pub unsafe fn source_calculate_visible_insets(source: *const c_void,
    relative: [i32; 4]) -> [i32; 4] {
    let source = &*source.cast::<Source>();
    let mut fields = source.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let frame = fields.visible_frame.unwrap_or(fields.frame);
    calculate_insets(&mut fields, source.kind, frame, relative, false)
}

fn calculate_insets(fields: &mut SourceFields, kind: i32, frame: [i32; 4],
    relative: [i32; 4], ignore_visibility: bool) -> [i32; 4] {
    let [left, top, right, bottom] = relative;
    let mut result = [0_i32; 4];
    if ignore_visibility || fields.visible {
        if kind == (1 << 2) { // WindowInsets.Type.captionBar()
            result[1] = frame[3].wrapping_sub(frame[1]);
        } else {
            let empty_relative = left >= right || top >= bottom;
            let intersects = if empty_relative {
                // InsetsSource.getIntersection includes shared edges for zero-size windows.
                frame[0] <= right && left <= frame[2] && frame[1] <= bottom && top <= frame[3]
            } else {
                // Rect.setIntersect excludes a merely shared edge for normal windows.
                frame[0] < right && left < frame[2] && frame[1] < bottom && top < frame[3]
            };
            if intersects {
                fields.tmp_frame = [frame[0].max(left), frame[1].max(top),
                    frame[2].min(right), frame[3].min(bottom)];
                let intersection = fields.tmp_frame;
                let width = intersection[2].wrapping_sub(intersection[0]);
                let height = intersection[3].wrapping_sub(intersection[1]);
                if kind == (1 << 3) { // WindowInsets.Type.ime()
                    result[3] = height;
                } else if width == right.wrapping_sub(left) {
                    if intersection[1] == top {
                        result[1] = height;
                    } else if intersection[3] == bottom {
                        result[3] = height;
                    } else if intersection[1] == 0 {
                        result[1] = height;
                    }
                } else if height == bottom.wrapping_sub(top) {
                    if intersection[0] == left {
                        result[0] = width;
                    } else if intersection[2] == right {
                        result[2] = width;
                    }
                }
            } else if empty_relative {
                // getIntersection clears mTmpFrame on miss; setIntersect leaves it untouched.
                fields.tmp_frame = [0; 4];
            }
        }
    }
    result
}

/// Original createId, with the owner's canonical identity supplied by its owner.
/// The callback preserves index validation before identity-hash evaluation, then
/// type validation. Identity hashes may collide; they are not source registries.
pub fn create_id(index: i32, kind: i32, identity_hash: impl FnOnce() -> i32)
    -> Result<i32, native_handler_runtime::CallbackFailure> {
    if !(0..2048).contains(&index) {
        return Err(native_throwable_sdk::illegal_argument_message(None));
    }
    let owner = identity_hash() % 65536;
    let type_index = match kind {
        1 => 0, 2 => 1, 4 => 2, 8 => 3, 16 => 4,
        32 => 5, 64 => 6, 128 => 7, 256 => 8, 512 => 9,
        _ => return Err(native_throwable_sdk::illegal_argument_message(Some(
            &format!("type needs to be >= FIRST and <= LAST, type={kind}")
                .encode_utf16().collect::<Vec<_>>()))),
    };
    Ok(owner.wrapping_shl(16).wrapping_add(index << 5).wrapping_add(type_index))
}

/// Original static getIndex extracts the eleven bits above the type field.
pub fn get_index(id: i32) -> i32 { ((id as u32 >> 5) & 2047) as i32 }

/// Original static getType, including Java's five-bit shift mask.
pub fn get_type(id: i32) -> i32 { 1_i32.wrapping_shl((id & 31) as u32) }

/// Evaluates `createId(null, index, WindowInsets.Type.displayCutout())`.
/// `System.identityHashCode(null)` is zero and `Type.indexOf(displayCutout())` is seven.
/// A nonzero status is the original invalid-index `IllegalArgumentException` boundary.
///
/// # Safety
/// `out` must point to a writable `i32` for a successful call.
pub(crate) unsafe fn native_insets_source_create_display_cutout_id(
    index: i32, out: *mut i32,
) -> i32 {
    match create_id(index, 128, || 0) {
        Ok(id) => { *out = id; 0 },
        Err(_) => 1,
    }
}

/// Original InsetsSource.flagsToString: only the actual suppress-scrim flag
/// contributes a name; unmatched bits are ignored rather than printed as hex.
pub fn flags_to_string(flags:i32)->String {
    if flags&1!=0{"SUPPRESS_SCRIM".to_owned()}else{String::new()}
}

/// Original Source.dump line for the concrete StringWriter save consumer.
/// Only primitive/immutable values are read from this same source; no source
/// storage loan crosses shared type formatting or the caller's writer.
/// # Safety
/// `source` is borrowed from this allocator and retained through RETURN; the
/// original enclosing Android lock serializes its mutable field reads.
pub unsafe fn source_dump_line(source:*const c_void,prefix:&[u16])->Vec<u16>{
    let source=&*source.cast::<Source>();
    let mut text=prefix.to_vec();
    text.extend(format!("InsetsSource id={:x} type={}",source.id,
        crate::native_window_insets::types_to_string(source.kind)).encode_utf16());
    let frame=source.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).frame;
    let rect=crate::native_rect::Rect{left:frame[0],top:frame[1],right:frame[2],bottom:frame[3]};
    text.extend(format!(" frame={}",rect.to_short_string_native()).encode_utf16());
    let visible_frame=source.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).visible_frame;
    if let Some(frame)=visible_frame{
        let rect=crate::native_rect::Rect{left:frame[0],top:frame[1],right:frame[2],bottom:frame[3]};
        text.extend(format!(" visibleFrame={}",rect.to_short_string_native()).encode_utf16());
    }
    let visible=source.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).visible;
    text.extend(format!(" visible={visible}").encode_utf16());
    let flags=source.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).flags;
    text.extend(format!(" flags={}",flags_to_string(flags)).encode_utf16());
    let rounded=source.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insets_rounded_corner_frame;
    text.extend(format!(" insetsRoundedCornerFrame={rounded}").encode_utf16());text
}
