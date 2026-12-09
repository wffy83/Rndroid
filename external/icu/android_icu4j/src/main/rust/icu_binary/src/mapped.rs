// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ICUBinary's stateless borrowed access to the original shared DirectByteBuffer owner.
use crate::{Bytes, Error};
use native_direct_buffer_abi as buffer;
use std::{ffi::c_void, marker::PhantomData};

/// Borrowed view only; the real DataFile/caller retains and releases the buffer reference.
pub struct MappedBytes<'a> { object: *const c_void, _borrow: PhantomData<&'a ()> }
impl<'a> MappedBytes<'a> {
    /// # Safety
    /// object is a live borrowed DirectByteBuffer for the entire lifetime 'a. Its mapped
    /// allocation must remain OS-accessible during reads; no Rust shared byte slice is made.
    pub unsafe fn borrow(object: *const c_void) -> Self { Self { object, _borrow: PhantomData } }
    /// Existing per-view state, not a copied memory/cache instance.
    pub fn state(&self) -> buffer::State { unsafe {
        let mut state = std::mem::MaybeUninit::uninit();
        buffer::native_direct_buffer_state(self.object, state.as_mut_ptr()); state.assume_init()
    } }
}
impl Bytes for MappedBytes<'_> {
    fn capacity(&self) -> usize { self.state().capacity as usize }
    fn read(&self, offset: usize, output: &mut [u8]) -> Result<(), Error> {
        let index = i32::try_from(offset).map_err(|_| Error::Bounds)?;
        let length = i32::try_from(output.len()).map_err(|_| Error::Bounds)?;
        let error = unsafe { buffer::native_direct_buffer_read(self.object, index, output.as_mut_ptr(), length) };
        if error == 0 { Ok(()) } else { Err(Error::Buffer(error)) }
    }
    fn order(&self, big_endian: bool) { unsafe { buffer::native_direct_buffer_order(self.object, big_endian); } }
    fn position(&self, position: usize) -> Result<(), Error> {
        let position = i32::try_from(position).map_err(|_| Error::Bounds)?;
        let error = unsafe { buffer::native_direct_buffer_position(self.object, position) };
        if error == 0 { Ok(()) } else { Err(Error::Buffer(error)) }
    }
}
