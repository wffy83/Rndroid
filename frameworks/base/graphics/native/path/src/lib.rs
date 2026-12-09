// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Path.java
// Copyright (C) 2006 The Android Open Source Project

//! Path's empty construction and ownership through the original shared Skia owner.
#![deny(warnings)]
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_graphics_path;

use std::ffi::c_void;
use std::ptr::NonNull;

extern "C" {
    // ABI-INTEROP: SkPathGlue::addCircle
    fn native_hwui_path_add_circle(path:*mut c_void,x:f32,y:f32,r:f32,dir:i32);
    // ABI-INTEROP: SkPathGlue::addOval
    fn native_hwui_path_add_oval(path:*mut c_void,bounds:*const f32,dir:i32);
    // ABI-INTEROP: SkPathGlue::addRoundRectXY
    fn native_hwui_path_add_round_rect(path:*mut c_void,bounds:*const f32,rx:f32,ry:f32,dir:i32);
    // ABI-INTEROP: SkPathGlue::addRoundRect8
    fn native_hwui_path_add_round_rect_radii(path:*mut c_void,bounds:*const f32,radii:*const f32,dir:i32);
    // ABI-INTEROP: SkPathGlue::close
    fn native_hwui_path_close(path:*mut c_void);
    // ABI-INTEROP: SkPathGlue::op
    fn native_hwui_path_op(path:*mut c_void,other:*const c_void,operation:i32)->bool;
    fn native_hwui_path_is_empty(path: *const c_void) -> bool;
    // ABI-INTEROP: SkPathGlue::computeBounds
    fn native_hwui_path_compute_bounds(path: *const c_void, bounds: *mut f32);
    // ABI-INTEROP: SkPathGlue::isConvex
    fn native_hwui_path_is_convex(path: *const c_void) -> bool;
    // ABI-INTEROP: SkPathGlue::set
    fn native_hwui_path_set(path: *mut c_void, source: *const c_void);
    // ABI-INTEROP: SkPathGlue::rewind
    fn native_hwui_path_rewind(path: *mut c_void);
    fn native_hwui_path_create() -> *mut c_void;
    fn native_hwui_path_destroy(path: *mut c_void);
    // ABI-INTEROP: SkPathGlue::init_Path
    fn native_hwui_path_copy(path:*const c_void)->*mut c_void;
    // ABI-INTEROP: SkPathGlue::transform__MatrixPath
    fn native_hwui_path_transform(path:*const c_void,matrix:usize,output:*mut c_void);
    fn native_hwui_path_move_to(path: *mut c_void, x: f32, y: f32);
    // ABI-INTEROP: SkPathGlue::rMoveTo
    fn native_hwui_path_r_move_to(path:*mut c_void,x:f32,y:f32);
    // ABI-INTEROP: SkPathGlue::rLineTo
    fn native_hwui_path_r_line_to(path:*mut c_void,x:f32,y:f32);
    // ABI-INTEROP: SkPathGlue::quadTo__FFFF
    fn native_hwui_path_quad_to(path:*mut c_void,x1:f32,y1:f32,x2:f32,y2:f32);
    // ABI-INTEROP: SkPathGlue::rQuadTo
    fn native_hwui_path_r_quad_to(path:*mut c_void,x1:f32,y1:f32,x2:f32,y2:f32);
    // ABI-INTEROP: SkPathGlue::rCubicTo
    fn native_hwui_path_r_cubic_to(path:*mut c_void,x1:f32,y1:f32,x2:f32,y2:f32,x3:f32,y3:f32);
    // ABI-INTEROP: SkPathGlue::reset
    fn native_hwui_path_reset(path: *mut c_void);
    // ABI-INTEROP: SkPathGlue::getFillType
    fn native_hwui_path_get_fill_type(path: *const c_void) -> i32;
    // ABI-INTEROP: SkPathGlue::setFillType
    fn native_hwui_path_set_fill_type(path: *mut c_void, fill: i32);
    // ABI-INTEROP: SkPathGlue::lineTo__FF
    fn native_hwui_path_line_to(path: *mut c_void, x: f32, y: f32);
    // ABI-INTEROP: SkPathGlue::addRect
    fn native_hwui_path_add_rect(path: *mut c_void, bounds: *const f32, direction: i32);
    fn native_hwui_path_cubic_to(
        path: *mut c_void,
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        x3: f32,
        y3: f32,
    );
    fn native_hwui_path_approximate(
        path: *const c_void,
        acceptable_error: f32,
        context: *mut c_void,
        emit: unsafe extern "C" fn(*mut c_void, *const f32, usize),
    );
}

/// A unique Path instance; its geometry and shared PathRef live in Native HWUI.
#[derive(Debug)]
pub struct Path(NonNull<c_void>);
// SAFETY: Owns one non-thread-affine SkPath allocation. Transfer preserves
// exclusive ownership; all mutation requires &mut self, never shared mutation.
unsafe impl Send for Path {}

/// Original Path.Direction native values, not an invented geometry mode.
#[derive(Clone, Copy)]
#[repr(i32)]
pub enum Direction {
    /// Original CW=0, matching mature SkPathDirection.
    Clockwise = 0,
    /// Original CCW=1, matching mature SkPathDirection.
    CounterClockwise = 1,
}

impl Path {
    /// Original geometry assignment to the same SkPath, retaining its identity.
    pub fn set(&mut self, source: &Self) {
        unsafe { native_hwui_path_set(self.0.as_ptr(), source.0.as_ptr()); }
    }
    /// Original rewind reuses native storage and preserves the current fill type.
    pub fn rewind(&mut self) {
        unsafe { native_hwui_path_rewind(self.0.as_ptr()); }
    }
    /// Original mature SkPath convexity query, not a polygon approximation.
    pub fn is_convex(&self) -> bool {
        unsafe { native_hwui_path_is_convex(self.0.as_ptr()) }
    }
    /// Original mature addCircle with unchanged float geometry and direction.
    pub fn add_circle(&mut self,x:f32,y:f32,r:f32,direction:Direction){unsafe{
        native_hwui_path_add_circle(self.0.as_ptr(),x,y,r,direction as i32);}}
    /// Original addOval with the same mature SkPath direction and start point.
    pub fn add_oval(&mut self,bounds:[f32;4],direction:Direction){unsafe{
        native_hwui_path_add_oval(self.0.as_ptr(),bounds.as_ptr(),direction as i32);}}
    /// Original mature addRoundRect's equal-corner radius overload.
    pub fn add_round_rect(&mut self,bounds:[f32;4],rx:f32,ry:f32,direction:Direction){unsafe{
        native_hwui_path_add_round_rect(self.0.as_ptr(),bounds.as_ptr(),rx,ry,direction as i32);}}
    /// Original mature addRoundRect with four original x/y radius pairs.
    pub fn add_round_rect_radii(&mut self,bounds:[f32;4],radii:&[f32;8],direction:Direction){unsafe{
        native_hwui_path_add_round_rect_radii(self.0.as_ptr(),bounds.as_ptr(),radii.as_ptr(),direction as i32);}}
    /// Original copy constructor makes a distinct SkPath with shared native
    /// PathRef copy-on-write storage, not another APP geometry authority.
    pub fn copy_of(source:&Self)->Result<Self,String>{
        NonNull::new(unsafe{native_hwui_path_copy(source.0.as_ptr())}).map(Self)
            .ok_or_else(||"HWUI Path allocation failed".to_owned())
    }
    /// Original matrix transform into the same nullable destination Path.
    /// # Safety
    /// matrix is the live original SkMatrix and output is either null (this
    /// Path) or another live original SkPath. All are graphics-serialized.
    pub unsafe fn transform_native(&self,matrix:usize,output:*mut c_void){
        native_hwui_path_transform(self.0.as_ptr(),matrix,output);
    }
    /// Original relative move, not an APP-computed absolute replacement.
    pub fn r_move_to(&mut self,x:f32,y:f32){unsafe{native_hwui_path_r_move_to(self.0.as_ptr(),x,y);}}
    /// Original relative line, including mature SkPath's initial contour behavior.
    pub fn r_line_to(&mut self,x:f32,y:f32){unsafe{native_hwui_path_r_line_to(self.0.as_ptr(),x,y);}}
    /// Original quadratic control point and endpoint.
    pub fn quad_to(&mut self,x1:f32,y1:f32,x2:f32,y2:f32){unsafe{native_hwui_path_quad_to(self.0.as_ptr(),x1,y1,x2,y2);}}
    /// Original relative quadratic control point and endpoint.
    pub fn r_quad_to(&mut self,x1:f32,y1:f32,x2:f32,y2:f32){unsafe{native_hwui_path_r_quad_to(self.0.as_ptr(),x1,y1,x2,y2);}}
    /// Original relative cubic control points and endpoint.
    pub fn r_cubic_to(&mut self,x1:f32,y1:f32,x2:f32,y2:f32,x3:f32,y3:f32){unsafe{
        native_hwui_path_r_cubic_to(self.0.as_ptr(),x1,y1,x2,y2,x3,y3);}}
    /// Original close on the same mature SkPath.
    pub fn close(&mut self){unsafe{native_hwui_path_close(self.0.as_ptr());}}
    /// Original in-place Path.op with the same other SkPath and original enum.
    /// # Safety
    /// other is a live original SkPath; both paths are graphics-serialized.
    pub unsafe fn op_native(&mut self,other:*const c_void,operation:i32)->bool{
        native_hwui_path_op(self.0.as_ptr(),other,operation)
    }
    /// Original reset preserves the current fill type around mature nReset;
    /// clearing geometry must NOT silently change EVEN_ODD/inverse winding.
    /// Shared empty PathRef/allocation retirement remains in original SkPath.
    pub fn reset(&mut self) {
        unsafe {
            let fill = native_hwui_path_get_fill_type(self.0.as_ptr());
            native_hwui_path_reset(self.0.as_ptr());
            native_hwui_path_set_fill_type(self.0.as_ptr(), fill);
        }
    }

    /// Original lineTo adds the exact float point, including an implicit
    /// initial moveTo(0,0) when the mature SkPath is empty.
    pub fn line_to(&mut self, x: f32, y: f32) {
        unsafe { native_hwui_path_line_to(self.0.as_ptr(), x, y); }
    }

    /// Original nonnull Direction addRect family used by Layout selection.
    /// Geometry/direction/NaN/empty bounds are passed to the same mature SkPath;
    /// this is not public nullable SDK Direction coercion or a Rect snapshot cache.
    pub fn add_rect(&mut self, bounds: [f32; 4], direction: Direction) {
        unsafe { native_hwui_path_add_rect(self.0.as_ptr(), bounds.as_ptr(), direction as i32); }
    }

    /// Tests the same SkPath's original verb count, before PathKeyframes approximation.
    pub fn is_empty(&self) -> bool {
        unsafe { native_hwui_path_is_empty(self.0.as_ptr()) }
    }
    /// Original computeBounds, including the cached bounds of empty paths.
    pub fn bounds(&self) -> [f32; 4] {
        let mut bounds = [0.0; 4];
        unsafe { native_hwui_path_compute_bounds(self.0.as_ptr(), bounds.as_mut_ptr()); }
        bounds
    }
    /// Borrows this same original SkPath for a synchronous platform owner operation.
    /// The caller must not retain, replace, or destroy it; this Path keeps its unique lease.
    pub fn as_native_handle(&mut self) -> *mut c_void { self.0.as_ptr() }

    /// Creates an empty path with SkPath's original default fill type.
    pub fn new() -> Result<Self, String> {
        // SAFETY: The owner transfers a newly allocated path, not a borrowed singleton.
        NonNull::new(unsafe { native_hwui_path_create() })
            .map(Self)
            .ok_or_else(|| "HWUI Path allocation failed".to_owned())
    }

    /// The original Path.moveTo mutates this same SkPath before cubicTo.
    pub fn move_to(&mut self, x: f32, y: f32) {
        unsafe { native_hwui_path_move_to(self.0.as_ptr(), x, y) }
    }

    /// The original Path.cubicTo preserves the six float controls verbatim.
    pub fn cubic_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x3: f32, y3: f32) {
        unsafe { native_hwui_path_cubic_to(self.0.as_ptr(), x1, y1, x2, y2, x3, y3) }
    }

    /// Uses the same SkPath subdivision algorithm as Java Path.approximate,
    /// retaining no borrowed C++ buffer after the synchronous callback.
    pub fn approximate(&self, acceptable_error: f32) -> Vec<f32> {
        unsafe extern "C" fn emit(context: *mut c_void, values: *const f32, length: usize) {
            let output = &mut *context.cast::<Vec<f32>>();
            if length != 0 {
                output.extend_from_slice(std::slice::from_raw_parts(values, length));
            }
        }
        let mut result = Vec::new();
        unsafe {
            native_hwui_path_approximate(
                self.0.as_ptr(),
                acceptable_error,
                (&mut result as *mut Vec<f32>).cast(),
                emit,
            )
        };
        result
    }
}

impl Drop for Path {
    fn drop(&mut self) {
        // SAFETY: This handle has one owner and is destroyed exactly once.
        unsafe { native_hwui_path_destroy(self.0.as_ptr()) };
    }
}
