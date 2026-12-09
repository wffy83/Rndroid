// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Launcher CachedDisplayInfo normalized display-value key.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use native_application_abi::Reference;
use std::{ffi::c_void,ops::Deref,sync::Arc};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CachedDisplayInfo(Arc<Fields>);
#[derive(Debug)]
#[repr(C)]
pub struct Fields {
    pub size: [i32; 2],
    pub rotation: i32,
    pub cutout: [i32; 4],
}
impl PartialEq for Fields{fn eq(&self,other:&Self)->bool{self.size==other.size&&self.rotation==other.rotation&&self.cutout==other.cutout}}
impl Eq for Fields{}
impl Deref for CachedDisplayInfo{type Target=Fields;fn deref(&self)->&Fields{&self.0}}
impl std::fmt::Display for CachedDisplayInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "CachedDisplayInfo{{size=Point({}, {}), cutout=Rect({}, {} - {}, {}), rotation={}}}",
            self.size[0], self.size[1], self.cutout[0], self.cutout[1],
            self.cutout[2], self.cutout[3], self.rotation)
    }
}
impl CachedDisplayInfo {
    pub fn new(size: [i32; 2], rotation: i32, cutout: [i32; 4]) -> Self {
        Self(Arc::new(Fields { size, rotation, cutout }))
    }
    pub fn normalize(&self) -> Result<Self, CallbackFailure> {
        if self.rotation == 0 { return Ok(self.clone()); }
        let mut delta = 0_i32.wrapping_sub(self.rotation);
        if delta < 0 { delta = delta.wrapping_add(4); }
        let mut size = self.size;
        let cutout = match delta {
            0 => self.cutout,
            1 => { size.swap(0, 1); [self.cutout[1], self.cutout[2], self.cutout[3], self.cutout[0]] },
            2 => [self.cutout[2], self.cutout[3], self.cutout[0], self.cutout[1]],
            3 => { size.swap(0, 1); [self.cutout[3], self.cutout[0], self.cutout[1], self.cutout[2]] },
            _ => return Err(native_throwable_sdk::illegal_argument_message(Some(
                &format!("unknown rotation: {delta}").to_utf16_vec()))),
        };
        Ok(Self::new(size,0,cutout))
    }
    pub fn as_reference(&self)->Reference{unsafe { Reference::from_raw_parts(Arc::into_raw(self.0.clone()).cast(),retain,release) }}
    pub(crate) fn hash_map_key(&self)->native_hash_map_sdk::ObjectKey{
        native_hash_map_sdk::ObjectKey{object:self.as_reference(),hash:self.java_hash(),equals:hash_map_equals}
    }
    /// Same Objects.hash(Point, rotation, Rect), including signed overflow.
    pub fn java_hash(&self) -> i32 {
        fields_hash(&self.0)
    }
}
// API: M:java.lang.Object#equals(Object)
unsafe extern "C" fn hash_map_equals(first:*const c_void,other:*const Reference,out:*mut bool)->*mut c_void{
    // This private orientation-region HashMap is issued only with actual
    // CachedDisplayInfo keys; its caller supplies the typed same-key loan.
    let equal=unsafe { other.as_ref() }.is_some_and(|other|!first.is_null()&&!other.as_ptr().is_null()
        &&unsafe { &*first.cast::<Fields>() }==unsafe { &*other.as_ptr().cast::<Fields>() });
    unsafe { out.write(equal) };std::ptr::null_mut()
}
// API: M:android.util.ArrayMap#put(K,V)
unsafe extern "C" fn retain(data:*const c_void){unsafe { Arc::increment_strong_count(data.cast::<Fields>()) };}
// API: M:android.util.ArrayMap#put(K,V)
unsafe extern "C" fn release(data:*const c_void){drop(unsafe { Arc::from_raw(data.cast::<Fields>()) });}
fn fields_hash(value:&Fields)->i32{
    let point=value.size[0].wrapping_mul(31).wrapping_add(value.size[1]);
    31_i32.wrapping_add(point).wrapping_mul(31).wrapping_add(value.rotation).wrapping_mul(31)
        .wrapping_add(super::super::window_bounds::rect_hash(value.cutout))
}
