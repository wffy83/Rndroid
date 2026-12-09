// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Bounded Native geometry-data borrow replacing only Java Buffer carriers.
//! Position/limit/capacity, element size, order and shared backing are real values.
//! A Mesh constructor copies into its own mature HWUI storage before this borrow ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BufferError {
    /// Original invalid direct/native-order contract.
    NativeOrder,
    /// Original Buffer limit/position/capacity constraints.
    State,
    /// Original indirect BufferUtils remaining()<size failure.
    Remaining,
    /// A requested direct range lies outside the actual retained allocation.
    Bounds,
    /// This Native borrow cannot represent an element/capacity in Java int range.
    Capacity,
}
/// Same actual borrowed memory. Array offset is relative to that SAME allocation,
/// never inferred from a Vec's current start or synthesized class state.
#[derive(Clone, Copy)]
pub enum Storage<'a> {
    /// Native direct memory borrow, with its real byte-order declaration.
    Direct { bytes: &'a [u8], native_order: bool },
    /// Original primitive backing allocation plus its actual byte array offset.
    Array { bytes: &'a [u8], array_offset_bytes: usize },
}
/// Native Buffer view over retained borrowed storage. A duplicate/slice retains
/// the same memory borrow; only its original per-view state is copied.
#[derive(Clone)]
pub struct GeometryBuffer<'a> {
    storage: Storage<'a>,
    position: i32,
    limit: i32,
    capacity: i32,
    element_size_shift: u8,
}
impl<'a> GeometryBuffer<'a> {
    /// Construct a real view with caller-derived capacity/element size. The
    /// underlying allocation bound is independently checked, not guessed.
    pub fn new(storage: Storage<'a>, capacity: i32, element_size_shift: u8) -> Result<Self, BufferError> {
        if capacity < 0 || element_size_shift > 3 { return Err(BufferError::Capacity); }
        let bytes = (capacity as usize).checked_mul(1_usize << element_size_shift)
            .ok_or(BufferError::Capacity)?;
        let (allocation, offset) = match storage {
            Storage::Direct { bytes, .. } => (bytes, 0),
            Storage::Array { bytes, array_offset_bytes } => (bytes, array_offset_bytes),
        };
        if offset.checked_add(bytes).map_or(true, |end| end > allocation.len()) { return Err(BufferError::Bounds); }
        Ok(Self { storage, position: 0, limit: capacity, capacity, element_size_shift })
    }
    /// Original actual isDirect; storage choice is not a readiness substitute.
    pub fn is_direct(&self) -> bool { matches!(self.storage, Storage::Direct { .. }) }
    /// Original actual view position in elements.
    pub fn position(&self) -> i32 { self.position }
    /// Original actual view limit in elements.
    pub fn limit(&self) -> i32 { self.limit }
    /// Original actual view capacity (Mesh's indexCount), not remaining().
    pub fn capacity(&self) -> i32 { self.capacity }
    /// Original jniGetNioBufferFields element-size value.
    pub fn element_size_shift(&self) -> u8 { self.element_size_shift }
    /// Original actual remaining elements.
    pub fn remaining(&self) -> i32 { self.limit - self.position }
    /// Same original position constraints; no memory/data copy occurs.
    pub fn set_position(&mut self, position: i32) -> Result<(), BufferError> {
        if position < 0 || position > self.limit { return Err(BufferError::State); }
        self.position = position; Ok(())
    }
    /// Same original limit constraints and position clamping.
    pub fn set_limit(&mut self, limit: i32) -> Result<(), BufferError> {
        if limit < 0 || limit > self.capacity { return Err(BufferError::State); }
        self.limit = limit;
        if self.position > limit { self.position = limit; }
        Ok(())
    }
    /// Original buffer data copied by BufferUtils is borrowed only during this
    /// synchronous mature CPP callback; direct ignores limit but cannot overread
    /// the physical retained allocation. Indirect checks remaining before copy.
    pub fn with_mesh_data<R>(&self, size: usize, receiver: impl FnOnce(&[u8]) -> R) -> Result<R, BufferError> {
        let position = (self.position as usize).checked_mul(1_usize << self.element_size_shift)
            .ok_or(BufferError::Bounds)?;
        let (allocation, offset) = match self.storage {
            Storage::Direct { bytes, native_order } => {
                if !native_order { return Err(BufferError::NativeOrder); }
                (bytes, position)
            }
            Storage::Array { bytes, array_offset_bytes } => {
                let remaining = (self.remaining() as usize).checked_mul(1_usize << self.element_size_shift)
                    .ok_or(BufferError::Bounds)?;
                if remaining < size { return Err(BufferError::Remaining); }
                (bytes, array_offset_bytes.checked_add(position).ok_or(BufferError::Bounds)?)
            }
        };
        let end = offset.checked_add(size).ok_or(BufferError::Bounds)?;
        let data = allocation.get(offset..end).ok_or(BufferError::Bounds)?;
        Ok(receiver(data))
    }
}

