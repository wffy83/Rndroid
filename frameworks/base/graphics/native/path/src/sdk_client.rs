// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Path.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless Path/PathParser SDK. All actual geometry remains in shared HWUI.
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,mem::MaybeUninit};
extern "C"{
    fn native_path_sdk_new(output:*mut Reference)->*mut c_void;
    fn native_path_sdk_move_to(path:*const Reference,x:f32,y:f32)->*mut c_void;
    fn native_path_sdk_line_to(path:*const Reference,x:f32,y:f32)->*mut c_void;
    fn native_path_sdk_close(path:*const Reference)->*mut c_void;
    fn native_path_sdk_op(path:*const Reference,other:*const Reference,operation:i32,
        present:bool,output:*mut bool)->*mut c_void;
}
fn completed(failure:*mut c_void)->Result<(),CallbackFailure>{
    if failure.is_null(){Ok(())}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
}
/// Same original mutable Path object, never copied APP-side geometry.
#[derive(Clone)]
pub struct Path(SharedReference);
/// Original Path.Op enum native values.
#[derive(Clone,Copy)]
#[repr(i32)]
pub enum Op{
    /// Subtract second from first.
    Difference=0,
    /// Retain the intersection.
    Intersect=1,
    /// Union of both paths.
    Union=2,
    /// Exclusive-or.
    Xor=3,
    /// Subtract first from second.
    ReverseDifference=4,
}
/// Original Path.Direction enum values, not an APP geometry implementation.
#[derive(Clone,Copy)]
#[repr(i32)]
pub enum Direction{
    /// Original clockwise contour.
    Clockwise=0,
    /// Original counter-clockwise contour.
    CounterClockwise=1,
}
impl Path{
    /// Framework PathParser's original String overload, using shared HWUI.
    pub fn from_path_data(text: Option<&[u16]>) -> Result<Self, CallbackFailure> {
        extern "C" {
            fn native_path_sdk_parse_data(text: *const u16, length: usize,
                present: bool, result: *mut Reference) -> *mut c_void;
        }
        let mut output = MaybeUninit::uninit();
        unsafe {
            completed(native_path_sdk_parse_data(text.map_or(std::ptr::null(), |v| v.as_ptr()),
                text.map_or(0, |v| v.len()), text.is_some(), output.as_mut_ptr()))?;
            Ok(Self(SharedReference::from_owned(output.assume_init())))
        }
    }

    /// Original computeBounds on the same SkPath, with the ignored legacy flag.
    pub fn bounds(&self) -> Result<[f32; 4], CallbackFailure> {
        extern "C" {
            fn native_path_sdk_compute_bounds(source: *const Reference, output: *mut [f32; 4]) -> *mut c_void;
        }
        let mut bounds = [0.0; 4];
        completed(unsafe { native_path_sdk_compute_bounds(self.0.as_reference(), &mut bounds) })?;
        Ok(bounds)
    }

    /// Original addRect on this Path, including nullable direction rejection.
    pub fn add_rect(&self, rect: [f32; 4], direction: Option<Direction>)
        -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_path_sdk_add_rect(source: *const Reference, bounds: *const [f32; 4],
                direction: i32, present: bool) -> *mut c_void;
        }
        completed(unsafe { native_path_sdk_add_rect(self.0.as_reference(), &rect,
            direction.map_or(0, |value| value as i32), direction.is_some()) })
    }
    /// Original native convexity query, including SkPath's own cached result.
    pub fn is_convex(&self)->Result<bool,CallbackFailure>{
        extern "C"{fn native_path_sdk_is_convex(source:*const Reference,output:*mut bool)->*mut c_void;}
        let mut output=false;completed(unsafe { native_path_sdk_is_convex(self.0.as_reference(),&mut output) })?;Ok(output)
    }
    /// Original Path(Path) copy, preserving mutable object distinction.
    pub fn copy_of(source:Option<&Self>)->Result<Self,CallbackFailure>{
        extern "C"{fn native_path_sdk_copy(source:*const Reference,output:*mut Reference)->*mut c_void;}
        let mut output=MaybeUninit::uninit();
        completed(unsafe { native_path_sdk_copy(source.map_or(std::ptr::null(),|p|p.0.as_reference()),output.as_mut_ptr()) })?;
        Ok(Self(unsafe { SharedReference::from_owned(output.assume_init()) }))
    }
    /// Original reset preserves this Path's fill type.
    pub fn reset(&self)->Result<(),CallbackFailure>{
        extern "C"{fn native_path_sdk_reset(source:*const Reference)->*mut c_void;}
        completed(unsafe { native_path_sdk_reset(self.0.as_reference()) })
    }
    /// Original circle contour on the same Path.
    pub fn add_circle(&self,x:f32,y:f32,r:f32,direction:Option<Direction>)->Result<(),CallbackFailure>{
        extern "C"{fn native_path_sdk_add_circle(source:*const Reference,x:f32,y:f32,r:f32,dir:i32,present:bool)->*mut c_void;}
        completed(unsafe { native_path_sdk_add_circle(self.0.as_reference(),x,y,r,direction.map_or(0,|d|d as i32),direction.is_some()) })
    }
    /// Original scalar-radius round rectangle on the same Path.
    pub fn add_round_rect(&self,b:[f32;4],rx:f32,ry:f32,direction:Option<Direction>)->Result<(),CallbackFailure>{
        extern "C"{fn native_path_sdk_add_round_rect(source:*const Reference,l:f32,t:f32,r:f32,b:f32,rx:f32,ry:f32,dir:i32,present:bool)->*mut c_void;}
        completed(unsafe { native_path_sdk_add_round_rect(self.0.as_reference(),b[0],b[1],b[2],b[3],rx,ry,direction.map_or(0,|d|d as i32),direction.is_some()) })
    }
    /// Original four x/y radius pairs; nullable/short arrays fail before Direction.
    pub fn add_round_rect_radii(&self,b:[f32;4],radii:Option<&[f32]>,direction:Option<Direction>)->Result<(),CallbackFailure>{
        extern "C"{fn native_path_sdk_add_round_rect_radii(source:*const Reference,l:f32,t:f32,r:f32,b:f32,
            radii:*const f32,length:usize,array_present:bool,dir:i32,present:bool)->*mut c_void;}
        completed(unsafe { native_path_sdk_add_round_rect_radii(self.0.as_reference(),b[0],b[1],b[2],b[3],
            radii.map_or(std::ptr::null(),|r|r.as_ptr()),radii.map_or(0,|r|r.len()),radii.is_some(),
            direction.map_or(0,|d|d as i32),direction.is_some()) })
    }
    /// Original transform into the same nullable destination; null means this Path.
    pub fn transform(&self,matrix:&native_graphics_matrix_sdk::Matrix,
        destination:Option<&Self>)->Result<(),CallbackFailure>{
        extern "C"{fn native_path_sdk_transform(source:*const Reference,matrix:*const Reference,
            destination:*const Reference)->*mut c_void;}
        completed(unsafe { native_path_sdk_transform(self.0.as_reference(),matrix.as_reference(),
            destination.map_or(std::ptr::null(),|path|path.as_reference())) })
    }
    /// Original Path.rMoveTo; no APP-side geometry owner is introduced.
    pub fn r_move_to(&self,x:f32,y:f32)->Result<(),CallbackFailure>{
        extern "C"{fn native_path_sdk_r_move_to(source:*const Reference,x:f32,y:f32)->*mut c_void;}
        completed(unsafe { native_path_sdk_r_move_to(self.0.as_reference(),x,y) })
    }
    /// Original Path.rLineTo; no APP-side geometry owner is introduced.
    pub fn r_line_to(&self,x:f32,y:f32)->Result<(),CallbackFailure>{
        extern "C"{fn native_path_sdk_r_line_to(source:*const Reference,x:f32,y:f32)->*mut c_void;}
        completed(unsafe { native_path_sdk_r_line_to(self.0.as_reference(),x,y) })
    }
    /// Original Path.quadTo; no APP-side geometry owner is introduced.
    pub fn quad_to(&self,x1:f32,y1:f32,x2:f32,y2:f32)->Result<(),CallbackFailure>{
        extern "C"{fn native_path_sdk_quad_to(source:*const Reference,x1:f32,y1:f32,x2:f32,y2:f32)->*mut c_void;}
        completed(unsafe { native_path_sdk_quad_to(self.0.as_reference(),x1,y1,x2,y2) })
    }
    /// Original Path.rQuadTo; no APP-side geometry owner is introduced.
    pub fn r_quad_to(&self,x1:f32,y1:f32,x2:f32,y2:f32)->Result<(),CallbackFailure>{
        extern "C"{fn native_path_sdk_r_quad_to(source:*const Reference,x1:f32,y1:f32,x2:f32,y2:f32)->*mut c_void;}
        completed(unsafe { native_path_sdk_r_quad_to(self.0.as_reference(),x1,y1,x2,y2) })
    }
    /// Original Path.cubicTo; no APP-side geometry owner is introduced.
    pub fn cubic_to(&self,x1:f32,y1:f32,x2:f32,y2:f32,x3:f32,y3:f32)->Result<(),CallbackFailure>{
        extern "C"{fn native_path_sdk_cubic_to(source:*const Reference,x1:f32,y1:f32,x2:f32,y2:f32,x3:f32,y3:f32)->*mut c_void;}
        completed(unsafe { native_path_sdk_cubic_to(self.0.as_reference(),x1,y1,x2,y2,x3,y3) })
    }
    /// Original Path.rCubicTo; no APP-side geometry owner is introduced.
    pub fn r_cubic_to(&self,x1:f32,y1:f32,x2:f32,y2:f32,x3:f32,y3:f32)->Result<(),CallbackFailure>{
        extern "C"{fn native_path_sdk_r_cubic_to(source:*const Reference,x1:f32,y1:f32,x2:f32,y2:f32,x3:f32,y3:f32)->*mut c_void;}
        completed(unsafe { native_path_sdk_r_cubic_to(self.0.as_reference(),x1,y1,x2,y2,x3,y3) })
    }
    /// Original empty Path constructor.
    pub fn new()->Result<Self,CallbackFailure>{let mut output=MaybeUninit::uninit();
        unsafe{completed(native_path_sdk_new(output.as_mut_ptr()))?;Ok(Self(SharedReference::from_owned(output.assume_init())))}}
    /// Same original API argument capability.
    pub fn as_reference(&self)->&Reference{self.0.as_reference()}
    /// Adopts the same Path returned by an actual API such as getIconMask.
    /// # Safety
    /// value is one owned canonical Path API result from this same SDK cohort.
    pub unsafe fn from_owned_reference(value:Reference)->Self{Self(SharedReference::from_owned(value))}
    /// Original moveTo; caller serializes all mutations and reads of this Path.
    /// # Safety
    /// Caller holds the original graphics serialization through this mutation.
    pub fn move_to(&self,x:f32,y:f32)->Result<(),CallbackFailure>{completed(unsafe { native_path_sdk_move_to(self.0.as_reference(),x,y) })}
    /// Original lineTo on this same path.
    /// # Safety
    /// Caller holds the original graphics serialization through this mutation.
    pub fn line_to(&self,x:f32,y:f32)->Result<(),CallbackFailure>{completed(unsafe { native_path_sdk_line_to(self.0.as_reference(),x,y) })}
    /// Original close on this same path.
    /// # Safety
    /// Caller holds the original graphics serialization through this mutation.
    pub fn close(&self)->Result<(),CallbackFailure>{completed(unsafe { native_path_sdk_close(self.0.as_reference()) })}
    /// Original in-place Path.op; nullable operands retain their original checks.
    /// # Safety
    /// Both original Path objects are graphics-serialized through native return.
    pub fn op(&self,other:Option<&Path>,operation:Option<Op>)->Result<bool,CallbackFailure>{
        let mut output=false;completed(unsafe { native_path_sdk_op(self.0.as_reference(),other.map_or(std::ptr::null(),|p|p.0.as_reference()),
            operation.map_or(0,|op|op as i32),operation.is_some(),&mut output) })?;Ok(output)}
}
