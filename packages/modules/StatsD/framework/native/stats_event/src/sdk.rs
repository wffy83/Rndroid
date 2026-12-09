// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure SDK leases for the generated FrameworkStatsLog pushed-event consumer.
//! No encoder, pool, statistics state or Rust owner ABI crosses the independent StatsD APEX.
use std::{ffi::c_void, marker::PhantomData, mem::ManuallyDrop, rc::Rc};
/// One owned builder reference and its producer-resident operations.
#[repr(C)]
pub struct BuilderReference {
    /// Opaque original builder; only its producer operations interpret this pointer.
    pub owner: *mut c_void,
    /// Immutable operation table, resident until the owned builder is consumed or released.
    pub operations: *const BuilderOperations
}
/// Original build result; its byte view is borrowed under this owned producer reference.
#[repr(C)]
pub struct EventReference {
    /// Opaque original event and encoder allocation, transferred by build.
    pub owner: *mut c_void,
    /// Releases the owned build result; this is a lease operation, not a separate Android API.
    pub release: unsafe extern "C" fn(*mut c_void),
    // Original build result's immutable bytes, borrowed under this same event owner lease.
    // This is a field projection for the selected parcel consumer, not a new getBytes API.
    /// Immutable encoded bytes, valid only while the same event owner remains retained.
    pub bytes: *const u8,
    /// Length in bytes of the borrowed encoded payload.
    pub length: usize,
}
/// Producer-resident projection of the selected StatsEvent.Builder operations.
#[repr(C)]
pub struct BuilderOperations {
    /// Releases newBuilder's owned result without building or publishing an event.
    pub release: unsafe extern "C" fn(*mut c_void),
    /// Applies the original signed atom ID to the same builder.
    pub set_atom_id: unsafe extern "C" fn(*mut c_void, i32),
    /// Writes the selected generated attribution operands: one UID and one null tag.
    pub write_attribution_chain: unsafe extern "C" fn(*mut c_void, i32),
    /// Writes a borrowed UTF-8 span; a null pointer denotes a null String.
    pub write_string: unsafe extern "C" fn(*mut c_void, *const u8, usize),
    /// Writes the original signed 32-bit field.
    pub write_int: unsafe extern "C" fn(*mut c_void, i32),
    /// Writes the original signed 64-bit field.
    pub write_long: unsafe extern "C" fn(*mut c_void, i64),
    /// Writes the original boolean field.
    pub write_boolean: unsafe extern "C" fn(*mut c_void, bool),
    /// Writes the original float field, preserving the producer's NaN rule.
    pub write_float: unsafe extern "C" fn(*mut c_void, f32),
    /// Adds the original byte-ID boolean annotation to the preceding field or atom.
    pub add_bool_annotation: unsafe extern "C" fn(*mut c_void, u8, bool),
    /// Selects the original pushed-event buffer policy for this builder.
    pub use_pooled_buffer: unsafe extern "C" fn(*mut c_void),
    /// Consumes the builder and transfers one owned event reference.
    pub build: unsafe extern "C" fn(*mut c_void) -> EventReference,
    /// Appends the original byte array, borrowed for the synchronous write.
    pub write_byte_array: unsafe extern "C" fn(*mut c_void, *const u8, usize),
    /// Appends a generated repeated int field, borrowing the array for the write.
    pub write_int_array: unsafe extern "C" fn(*mut c_void, *const i32, usize),
}
extern "C" {
    fn native_stats_event_new_builder() -> BuilderReference;
    fn native_stats_log_write(event: EventReference);
}
/// Mutable, non-clonable original builder. Its finite consumer uses one thread.
pub struct Builder { reference: BuilderReference, _local: PhantomData<Rc<()>> }
impl Default for Builder {
    fn default() -> Self { Self::new() }
}
impl Builder {
    /// Allocates one original StatsEvent builder without setting its atom ID.
    pub fn new() -> Self {
        let reference = unsafe { native_stats_event_new_builder() };
        assert!(!reference.owner.is_null() && !reference.operations.is_null());
        Self { reference, _local: PhantomData }
    }
    fn operations(&self) -> &BuilderOperations { unsafe { &*self.reference.operations } }
    /// Sets the signed atom ID on the same original builder.
    pub fn set_atom_id(&mut self, atom: i32) -> &mut Self {
        unsafe { (self.operations().set_atom_id)(self.reference.owner, atom); } self
    }
    /// Original generated attribution operands: [uid] and [null], not an arbitrary array API.
    pub fn write_uid_attribution(&mut self, uid: i32) -> &mut Self {
        unsafe { (self.operations().write_attribution_chain)(self.reference.owner, uid); } self
    }
    /// Writes the original nullable String; the selected consumer supplies UTF-8 text.
    pub fn write_string(&mut self, value: Option<&str>) -> &mut Self {
        unsafe { (self.operations().write_string)(self.reference.owner,
            value.map_or(std::ptr::null(), str::as_ptr), value.map_or(0, str::len)); } self
    }
    /// Appends one original signed int field.
    pub fn write_int(&mut self, value: i32) -> &mut Self {
        unsafe { (self.operations().write_int)(self.reference.owner, value); } self
    }
    /// Encodes an original repeated int field for a generated atom within its list limit.
    pub fn write_int_array(&mut self, values: &[i32]) -> &mut Self {
        unsafe { (self.operations().write_int_array)(self.reference.owner, values.as_ptr(), values.len()); } self
    }
    /// Appends one original signed long field.
    pub fn write_long(&mut self, value: i64) -> &mut Self {
        unsafe { (self.operations().write_long)(self.reference.owner, value); } self
    }
    /// Appends one original boolean field.
    pub fn write_boolean(&mut self, value: bool) -> &mut Self {
        unsafe { (self.operations().write_boolean)(self.reference.owner, value); } self
    }
    /// Appends the original byte array using the same producer-owned encoder.
    pub fn write_byte_array(&mut self, value: &[u8]) -> &mut Self {
        unsafe { (self.operations().write_byte_array)(self.reference.owner, value.as_ptr(), value.len()); } self
    }
    /// Appends one original float field, including the producer's canonical NaN handling.
    pub fn write_float(&mut self, value: f32) -> &mut Self {
        unsafe { (self.operations().write_float)(self.reference.owner, value); } self
    }
    /// Annotates the preceding original field or atom with the given byte ID and boolean.
    pub fn add_bool_annotation(&mut self, id: u8, value: bool) -> &mut Self {
        unsafe { (self.operations().add_bool_annotation)(self.reference.owner, id, value); } self
    }
    /// Selects the original pooled-buffer policy without publishing an event.
    pub fn use_pooled_buffer(&mut self) -> &mut Self {
        unsafe { (self.operations().use_pooled_buffer)(self.reference.owner); } self
    }
    /// Consumes this builder and retains the original completed event until delivery or Drop.
    pub fn build(self) -> StatsEvent {
        let builder = ManuallyDrop::new(self);
        StatsEvent { reference: unsafe { (builder.operations().build)(builder.reference.owner) }, _local: PhantomData }
    }
}
impl Drop for Builder { fn drop(&mut self) { unsafe { (self.operations().release)(self.reference.owner); } } }
/// One original completed event; Drop releases its producer-owned event and encoder lease.
pub struct StatsEvent { reference: EventReference, _local: PhantomData<Rc<()>> }
impl StatsEvent {
    /// Borrows the encoded payload while this same original event reference remains owned.
    pub fn bytes(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.reference.bytes, self.reference.length) }
    }
    /// Copy while the producing event/encoder is still strongly retained, then release it.
    pub fn into_bytes(self) -> Vec<u8> { self.bytes().to_vec() }
}
impl Drop for StatsEvent { fn drop(&mut self) { unsafe { (self.reference.release)(self.reference.owner); } } }
/// Original void StatsLog.write consumes and releases the built event, including socket failure.
pub fn write(event: StatsEvent) {
    let event = ManuallyDrop::new(event);
    unsafe { native_stats_log_write(EventReference { owner: event.reference.owner,
        release: event.reference.release, bytes: event.reference.bytes, length: event.reference.length }); }
}
