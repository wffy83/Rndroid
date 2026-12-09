// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Launcher3's immutable WindowBounds value, not a Window/Display authority.
//! Coordinate arrays are the original Rect/Point API field projections.

use std::{ops::Deref, sync::Arc};

/// Same original immutable WindowBounds object. A Java field/array copy keeps
/// this allocation, including when the bounds compare equal to another object.
#[derive(Clone, Debug)]
pub struct WindowBounds(Arc<Fields>);
#[derive(Debug)]
pub struct Fields {
    pub bounds: [i32; 4],
    pub insets: [i32; 4],
    pub available_size: [i32; 2],
    pub rotation_hint: i32,
}
impl Deref for WindowBounds {type Target=Fields;fn deref(&self)->&Fields{&self.0}}
impl WindowBounds {
    pub fn new(bounds: [i32; 4], insets: [i32; 4], rotation_hint: i32) -> Self {
        let available_size = [bounds[2].wrapping_sub(bounds[0])
            .wrapping_sub(insets[0]).wrapping_sub(insets[2]),
            bounds[3].wrapping_sub(bounds[1]).wrapping_sub(insets[1]).wrapping_sub(insets[3])];
        Self(Arc::new(Fields { bounds, insets, available_size, rotation_hint }))
    }
    pub fn from_sizes(width: i32, height: i32, available_width: i32,
        available_height: i32, rotation_hint: i32) -> Self {
        Self(Arc::new(Fields { bounds: [0, 0, width, height],
            insets: [0, 0, width.wrapping_sub(available_width), height.wrapping_sub(available_height)],
            available_size: [available_width, available_height], rotation_hint }))
    }
    /// Original DeviceProfile.toBuilder modifies the two Rects on a freshly
    /// constructed, not-yet-published WindowBounds. The same allocation is
    /// preserved; cloning/publishing this object before these writes is not
    /// part of that original call sequence.
    pub(crate) fn positioned_for_builder(mut self,x:i32,y:i32,insets:[i32;4])->Self{
        let fields=Arc::get_mut(&mut self.0).expect("fresh WindowBounds before original Builder publication");
        let width=fields.bounds[2].wrapping_sub(fields.bounds[0]);
        let height=fields.bounds[3].wrapping_sub(fields.bounds[1]);
        fields.bounds=[x,y,x.wrapping_add(width),y.wrapping_add(height)];fields.insets=insets;self
    }
    pub fn is_landscape(&self) -> bool { self.available_size[0] > self.available_size[1] }
    /// Original Objects.hash(bounds, insets); rotationHint is deliberately excluded.
    pub fn java_hash(&self) -> i32 {
        fields_hash(&self.0)
    }
    pub fn width(&self) -> i32 { self.bounds[2].wrapping_sub(self.bounds[0]) }
    pub fn height(&self) -> i32 { self.bounds[3].wrapping_sub(self.bounds[1]) }
}
impl PartialEq for WindowBounds {
    fn eq(&self, other: &Self) -> bool { self.bounds == other.bounds && self.insets == other.insets }
}
impl Eq for WindowBounds {}
impl std::fmt::Display for WindowBounds {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "WindowBounds{{bounds=Rect({}, {} - {}, {}), insets=Rect({}, {} - {}, {}), availableSize=Point({}, {}), rotationHint={}}}",
            self.bounds[0], self.bounds[1], self.bounds[2], self.bounds[3],
            self.insets[0], self.insets[1], self.insets[2], self.insets[3],
            self.available_size[0], self.available_size[1], self.rotation_hint)
    }
}
pub(crate) fn rect_hash(rect: [i32; 4]) -> i32 {
    rect[0].wrapping_mul(31).wrapping_add(rect[1]).wrapping_mul(31)
        .wrapping_add(rect[2]).wrapping_mul(31).wrapping_add(rect[3])
}
fn fields_hash(value:&Fields)->i32{31_i32.wrapping_add(rect_hash(value.bounds)).wrapping_mul(31).wrapping_add(rect_hash(value.insets))}
