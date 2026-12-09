// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! android.graphics.Rect integer value operations shared by Framework consumers.#[allow(unused_imports)] // Some consumers are feature/test gated.

#[cfg(native_framework_libcore)]
use crate::native_integer;
#[cfg(not(native_framework_libcore))]
use native_integer_client as native_integer;
#[cfg(native_framework_libcore)]
use crate::native_proto_input;
#[cfg(not(native_framework_libcore))]
extern crate self as native_rect;
#[cfg(not(native_framework_libcore))]
extern crate native_proto_output;

use native_utf16::EncodeUtf16 as _;

/// Integer bounds with Android's signed coordinate and overflow semantics.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Rect {
    /// Inclusive left coordinate.
    pub left: i32,
    /// Inclusive top coordinate.
    pub top: i32,
    /// Exclusive right coordinate.
    pub right: i32,
    /// Exclusive bottom coordinate.
    pub bottom: i32,
}
impl Rect {
    /// Original Rect.toShortString over these same four signed fields.
    pub fn to_short_string_native(&self) -> String {
        format!("[{},{}][{},{}]",self.left,self.top,self.right,self.bottom)
    }

    /// Original Rect.toString over these same signed fields. Internal Rust
    /// consumers use the class's formatter, not Rust Debug's different shape.
    pub fn to_string_native(&self) -> String {
        format!("Rect({}, {} - {}, {})", self.left, self.top, self.right, self.bottom)
    }
    /// Original Rect(Parcel) reads its four signed fields, without an extent
    /// check or normalization. Typed-object presence is owned by its caller.
    pub fn read_from_parcel(parcel: &binder::binder_impl::BorrowedParcel<'_>) -> Self {
        Self { left: native_binder_death::proxy::read_int(parcel),
            top: native_binder_death::proxy::read_int(parcel),
            right: native_binder_death::proxy::read_int(parcel),
            bottom: native_binder_death::proxy::read_int(parcel) }
    }
    /// Original Rect.writeToParcel, retaining the actual write failure in
    /// left/top/right/bottom order rather than substituting transport status.
    pub fn write_to_parcel(&self, parcel: &mut binder::binder_impl::BorrowedParcel<'_>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        for value in [self.left, self.top, self.right, self.bottom] {
            native_binder_death::proxy::write_int(parcel, value)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        }
        Ok(())
    }
    /// Original Rect.scale: f32 multiply then add 0.5, followed by Java's
    /// saturating, NaN-to-zero float-to-int conversion. This is not Math.round,
    /// and negative coordinates keep the original truncation toward zero.
    pub fn scale(&mut self, scale: f32) {
        if scale != 1.0 {
            self.left = (self.left as f32 * scale + 0.5) as i32;
            self.top = (self.top as f32 * scale + 0.5) as i32;
            self.right = (self.right as f32 * scale + 0.5) as i32;
            self.bottom = (self.bottom as f32 * scale + 0.5) as i32;
        }
    }

    /// Original Rect.dumpDebug: one single message, with four signed-int32 fields in
    /// left/top/right/bottom order. An all-zero rectangle leaves no nested message.
    pub fn dump_debug(&self, output: &mut crate::native_proto_output::Output, field: u32)
        -> Result<(), crate::native_proto_output::Error> {
        output.message(field, |output| {
            output.int32(1, self.left)?;
            output.int32(2, self.top)?;
            output.int32(3, self.right)?;
            output.int32(4, self.bottom)
        })
    }

    /// Original Rect.readFromProto mutates fields in wire order and always ends the
    /// embedded message in finally, even when parsing an earlier field failed.
    pub fn read_from_proto(&mut self, input: &mut native_proto_input::Input<'_>, field: i32)
        -> Result<(), native_proto_input::Error> {
        let token = input.start(field)?;
        let parsed = (|| -> Result<(), native_proto_input::Error> {
            loop {
                match input.next_field()? {
                    -1 => return Ok(()),
                    1 => self.left = input.read_int(1)?,
                    2 => self.top = input.read_int(2)?,
                    3 => self.right = input.read_int(3)?,
                    4 => self.bottom = input.read_int(4)?,
                    _ => {}
                }
            }
        })();
        input.end(token)?;
        parsed
    }

    /// Signed width, including Java int overflow.
    pub fn width(self) -> i32 { self.right.wrapping_sub(self.left) }
    /// Signed height, including Java int overflow.
    pub fn height(self) -> i32 { self.bottom.wrapping_sub(self.top) }
    /// Empty or inverted bounds do not cover any area.
    pub fn is_empty(self) -> bool { self.left >= self.right || self.top >= self.bottom }
    /// Original isValid permits zero extent, but not inverted coordinates.
    pub fn is_valid(self) -> bool { self.left <= self.right && self.top <= self.bottom }

    /// Original Rect.intersects(Rect, Rect), without extra nonempty checks.
    pub fn intersects(first: Self, second: Self) -> bool {
        first.left < second.right && second.left < first.right
            && first.top < second.bottom && second.top < first.bottom
    }

    /// Original Rect.contains(int, int), with exclusive right and bottom edges.
    pub fn contains_point(self, x: i32, y: i32) -> bool {
        self.left < self.right && self.top < self.bottom
            && x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }

    /// Original Rect.contains(Rect) checks that the receiver is nonempty, then compares
    /// all four coordinates; it does not independently reject an empty argument.
    pub fn contains(self, other: Self) -> bool {
        self.left < self.right && self.top < self.bottom
            && self.left <= other.left && self.top <= other.top
            && self.right >= other.right && self.bottom >= other.bottom
    }

    /// Original intersectUnchecked changes every side even when the result is inverted.
    pub fn intersect_unchecked(&mut self, other: Self) {
        self.left = self.left.max(other.left);
        self.top = self.top.max(other.top);
        self.right = self.right.min(other.right);
        self.bottom = self.bottom.min(other.bottom);
    }

    /// Original checked intersection leaves the receiver unchanged when there is no
    /// strict overlap, including rectangles which merely meet at one edge.
    pub fn intersect(&mut self, other: Self) -> bool {
        if self.left < other.right && other.left < self.right
            && self.top < other.bottom && other.top < self.bottom {
            self.intersect_unchecked(other);
            true
        } else { false }
    }

    /// Original Rect.union ignores an empty argument, or assigns it when the receiver
    /// is empty; no synthetic origin is included in the union.
    pub fn union(&mut self, other: Self) {
        if other.is_empty() { return; }
        if self.is_empty() { *self = other; }
        else {
            self.left = self.left.min(other.left);
            self.top = self.top.min(other.top);
            self.right = self.right.max(other.right);
            self.bottom = self.bottom.max(other.bottom);
        }
    }

    /// Original four-side inset, including Java-int overflow and negative insets.
    pub fn inset(&mut self, insets: [i32; 4]) {
        self.left = self.left.wrapping_add(insets[0]);
        self.top = self.top.wrapping_add(insets[1]);
        self.right = self.right.wrapping_sub(insets[2]);
        self.bottom = self.bottom.wrapping_sub(insets[3]);
    }

    /// Rotate bounds within the given extent using Android surface rotation values.
    pub fn rotate_within(&mut self, width: i32, height: i32, rotation: i32) {
        let Self { left, top, right, bottom } = *self;
        *self = match rotation {
            1 => Self { left: top, top: width.wrapping_sub(right), right: bottom,
                bottom: width.wrapping_sub(left) },
            2 => Self { left: width.wrapping_sub(right), top: height.wrapping_sub(bottom),
                right: width.wrapping_sub(left), bottom: height.wrapping_sub(top) },
            3 => Self { left: height.wrapping_sub(bottom), top: left,
                right: height.wrapping_sub(top), bottom: right },
            _ => return,
        };
    }

    /// Original Rect.offset changes all four fields, retaining Java-int wrap.
    pub fn offset(&mut self, dx: i32, dy: i32) {
        self.left = self.left.wrapping_add(dx);
        self.top = self.top.wrapping_add(dy);
        self.right = self.right.wrapping_add(dx);
        self.bottom = self.bottom.wrapping_add(dy);
    }

    /// Original Rect.offsetTo retains width and height with Java-int overflow.
    pub fn offset_to(&mut self, new_left: i32, new_top: i32) {
        self.right = self.right.wrapping_add(new_left.wrapping_sub(self.left));
        self.bottom = self.bottom.wrapping_add(new_top.wrapping_sub(self.top));
        self.left = new_left;
        self.top = new_top;
    }

    /// API-34 `Rect.unflattenFromString`: the pattern is exactly four ASCII signed decimal
    /// integers separated by one space. A non-matching value returns null; a matching but
    /// overflowing integer throws NumberFormatException at `Integer.parseInt`.
    pub fn unflatten_from_string(value: Option<&str>)
        -> Result<Option<Self>, native_handler_runtime::CallbackFailure> {
        let Some(value) = value else { return Ok(None); };
        let parts: Vec<_> = value.split(' ').collect();
        if parts.len() != 4 || parts.iter().any(|part| {
            let digits = part.strip_prefix('-').unwrap_or(part);
            digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit())
        }) {
            return Ok(None);
        }
        let parse = |part: &str| native_integer::parse_int(Some(
            &part.to_utf16_vec()));
        Ok(Some(Self {
            left: parse(parts[0])?,
            top: parse(parts[1])?,
            right: parse(parts[2])?,
            bottom: parse(parts[3])?,
        }))
    }
}
