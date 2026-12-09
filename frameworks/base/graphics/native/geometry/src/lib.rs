// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original PointF/RectF allocations. Only these real public constructor
//! and field reads/writes are needed by the current Recents cold consumer.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{
    ffi::c_void,
    sync::{Arc, Mutex},
};
/// Original two public float fields, also borrowed directly by platform utilities.
/// This value has no references or resource ownership; the SDK retains its same
/// existing Geometry allocation when an object identity is needed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PointF {
    /// Horizontal coordinate.
    pub x: f32,
    /// Vertical coordinate.
    pub y: f32,
}
enum Geometry {
    PointF(PointF),
    RectF(crate::native_graphics_matrix_client::RectF),
}
// API: C:android.graphics.PointF#<init>(), C:android.graphics.RectF#<init>()
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Mutex<Geometry>>());
}
// API: C:android.graphics.PointF#<init>(), C:android.graphics.RectF#<init>()
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<Mutex<Geometry>>()));
}
/// Constructs the selected original PointF or RectF object.
/// # Safety
/// output is aligned writable uninitialized storage for one owned Reference;
/// callers read it only on success and retain the object through later calls.
// API: C:android.graphics.PointF#<init>(), C:android.graphics.RectF#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_geometry_sdk_new(kind: i32, output: *mut Reference) -> *mut c_void {
    let result = (|| {
        let geometry = match kind {
            1 => Geometry::PointF(PointF { x: 0.0, y: 0.0 }),
            2 => Geometry::RectF(crate::native_graphics_matrix_client::RectF::default()),
            _ => return Err(native_throwable_sdk::illegal_argument_message(None)),
        };
        output.write(unsafe { Reference::from_class_parts(
            Arc::into_raw(Arc::new(Mutex::new(geometry))).cast(),
            retain,
            release, REFERENCE_CLASS.identity()) });
        Ok::<_, CallbackFailure>(())
    })();
    finish(result)
}
unsafe fn receiver(input: *const Reference) -> Result<Arc<Mutex<Geometry>>, CallbackFailure> {
    let input = input
        .as_ref()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !input.has_class(REFERENCE_CLASS.identity())
    {
        return Err(native_throwable_sdk::class_cast_message(None));
    }
    Arc::increment_strong_count(input.as_ptr().cast::<Mutex<Geometry>>());
    Ok(Arc::from_raw(input.as_ptr().cast()))
}
/// Reads or writes the original PointF public x/y fields in order.
/// # Safety
/// input is a retained same-issuer object. fields addresses two writable f32
/// slots, initialized when write is true, and remains live through RETURN.
// API: F:android.graphics.PointF#x, F:android.graphics.PointF#y
#[no_mangle]
pub unsafe extern "C" fn native_geometry_sdk_pointf_fields(
    input: *const Reference,
    write: bool,
    fields: *mut f32,
) -> *mut c_void {
    finish((|| {
        let owner = receiver(input)?;
        let mut owner = owner.lock().unwrap();
        let point = match &mut *owner {
            Geometry::PointF(point) => point,
            _ => return Err(native_throwable_sdk::class_cast_message(None)),
        };
        if write {
            point.x = fields.read();
            point.y = fields.add(1).read();
        } else {
            fields.write(point.x);
            fields.add(1).write(point.y);
        }
        Ok(())
    })())
}
fn finish(result: Result<(), CallbackFailure>) -> *mut c_void {
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Constructs the original RectF with the supplied four bounds.
/// # Safety
/// output is aligned writable uninitialized storage for one owned Reference.
// API: C:android.graphics.RectF#<init>(float,float,float,float)
#[no_mangle]
pub unsafe extern "C" fn native_geometry_sdk_rectf_new(left:f32,top:f32,right:f32,bottom:f32,
    output:*mut Reference)->*mut c_void{
    output.write(unsafe { Reference::from_class_parts(Arc::into_raw(Arc::new(Mutex::new(Geometry::RectF(
        crate::native_graphics_matrix_client::RectF{left,top,right,bottom})))).cast(),retain,release, REFERENCE_CLASS.identity()) });
    std::ptr::null_mut()
}
/// Reads or writes the original four RectF public bounds in declaration order.
/// # Safety
/// input is retained through this call. fields points to writable [f32;4]
/// storage, initialized for writes and exclusively borrowed for this call.
// API: F:android.graphics.RectF#left, F:android.graphics.RectF#top, F:android.graphics.RectF#right, F:android.graphics.RectF#bottom
#[no_mangle]
pub unsafe extern "C" fn native_geometry_sdk_rectf_fields(input:*const Reference,write:bool,
    fields:*mut[f32;4])->*mut c_void{
    finish((||{
        let owner=receiver(input)?;
        let mut owner=owner.lock().unwrap();
        match &mut *owner{
            Geometry::RectF(rect)=>{if write{let [left,top,right,bottom]=fields.read();
                rect.left=left;rect.top=top;rect.right=right;rect.bottom=bottom;
            }else{fields.write([rect.left,rect.top,rect.right,rect.bottom]);}Ok(())},
            _=>{drop(owner);Err(native_throwable_sdk::class_cast_message(None))},
        }
    })())
}
/// Assigns the same original RectF fields, including the empty-bounds setter.
/// # Safety
/// input is this constructor-issued original object and stays retained until
/// the synchronous assignment and failure/foreign release boundary return.
// API: M:android.graphics.RectF#set(float,float,float,float), M:android.graphics.RectF#setEmpty()
#[no_mangle]
pub unsafe extern "C" fn native_geometry_sdk_rectf_set(input:*const Reference,left:f32,top:f32,right:f32,bottom:f32)
    ->*mut c_void{
    // Both original setters only assign these same four fields in this order.
    let mut values=[left,top,right,bottom];native_geometry_sdk_rectf_fields(input,true,&mut values)
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
