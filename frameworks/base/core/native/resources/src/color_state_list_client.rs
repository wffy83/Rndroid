// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Retained ColorStateList values; no local cache, color-state policy, or copied owner instance.
#![deny(warnings)]

mod color_state_list_abi;
mod color_state_list_inflate_client;
use color_state_list_abi::{NativeColorEntry, NativeColorFacts};
pub use color_state_list_inflate_client::ColorStateListLoader;
use std::ffi::c_void;
use std::ptr::NonNull;

extern "C" {
    fn native_color_state_list_value_of(color: u32) -> *mut c_void;
    fn native_color_state_list_create(
        entries: *const NativeColorEntry,
        count: usize,
    ) -> *mut c_void;
    fn native_color_state_list_clone(value: *const c_void) -> *mut c_void;
    fn native_color_state_list_release(value: *mut c_void);
    fn native_color_state_list_facts(value: *const c_void) -> NativeColorFacts;
    fn native_color_state_list_set_base_configurations(value: *const c_void, configurations: u32);
    fn native_color_state_list_downgrade(value: *const c_void) -> *mut c_void;
    fn native_color_state_list_upgrade(weak: *const c_void) -> *mut c_void;
    fn native_color_state_list_weak_release(weak: *mut c_void);
    fn native_color_state_list_for_state(
        value: *const c_void,
        states: *const u32,
        count: usize,
        fallback: u32,
        output: *mut u32,
    ) -> *mut c_void;
    fn native_color_state_list_is_stateful(value: *const c_void, output: *mut bool) -> *mut c_void;
}

/// Independently retained reference to a list in the original shared Resources color owner.
#[derive(Debug)]
pub struct ColorStateList(NonNull<c_void>);
// SAFETY: These constructor-created lists are immutable; refcounts belong to their owner.
unsafe impl Send for ColorStateList {}
// SAFETY: All queries are reads; concurrent queries and retention cannot mutate a list.
unsafe impl Sync for ColorStateList {}

/// Weak ConstantState reference: no strong cycle between a color and its factory.
#[derive(Debug)]
pub struct WeakColorStateList(NonNull<c_void>);
// SAFETY: The owner stores a standard immutable Weak; upgrade/refcount operations are atomic.
unsafe impl Send for WeakColorStateList {}
// SAFETY: Queries cannot mutate the weak handle allocation or retained color state.
unsafe impl Sync for WeakColorStateList {}

impl WeakColorStateList {
    /// Returns the same list instance if a live color or preloaded factory still retains it.
    pub fn upgrade(&self) -> Option<ColorStateList> {
        // SAFETY: This wrapper retains the owner's weak handle during the synchronous upgrade.
        NonNull::new(unsafe { native_color_state_list_upgrade(self.0.as_ptr()) })
            .map(ColorStateList)
    }
}

impl Drop for WeakColorStateList {
    fn drop(&mut self) {
        // SAFETY: This wrapper owns exactly this weak retention handle.
        unsafe { native_color_state_list_weak_release(self.0.as_ptr()) };
    }
}

impl ColorStateList {
    /// Retains the same original immutable list returned as a borrowed callback argument.
    /// # Safety
    /// Handle was issued by this owner and its original retention stays live through clone.
    pub unsafe fn from_borrowed_handle(handle:NonNull<c_void>)->Self{
        Self(NonNull::new(native_color_state_list_clone(handle.as_ptr())).expect("retained ColorStateList"))
    }
    /// Borrows this exact owner retention handle for synchronous platform operations.
    /// This is not an APP layout, transfer, or pointer to the owner's private Rust value.
    pub fn as_native_handle(&self) -> *const c_void { self.0.as_ptr() }

    /// Weak factory used by ResourcesImpl's configuration-bound cache.
    pub fn downgrade(&self) -> WeakColorStateList {
        // SAFETY: The source is retained; the owner returns one separately owned weak handle.
        WeakColorStateList(
            NonNull::new(unsafe { native_color_state_list_downgrade(self.0.as_ptr()) })
                .expect("weak color handle"),
        )
    }
    /// Adopts a retention handle returned by the original ColorStateList owner.
    ///
    /// # Safety
    /// Handle must be independently owned, live, and allocated by libnative_color_state_list.
    pub unsafe fn from_native_handle(handle: NonNull<c_void>) -> Self {
        Self(handle)
    }

    /// Transfers this handle to the internal C boundary; the receiver must adopt or release it.
    pub fn into_native_handle(self) -> *mut c_void {
        std::mem::ManuallyDrop::new(self).0.as_ptr()
    }

    /// Uses the original process-wide weak cache and shared empty state specification.
    pub fn value_of(color: u32) -> Self {
        // SAFETY: No borrowed arguments; the owner always returns a new retention handle.
        Self(
            NonNull::new(unsafe { native_color_state_list_value_of(color) }).expect("color handle"),
        )
    }

    /// Constructs ordered state/color pairs. The owner derives the default and opacity.
    pub fn from_entries(entries: &[(Vec<i32>, u32)]) -> Self {
        let raw: Vec<_> = entries
            .iter()
            .map(|(states, color)| NativeColorEntry {
                states: states.as_ptr(),
                state_count: states.len(),
                color: *color,
            })
            .collect();
        // SAFETY: Every state buffer and entry stays live until the owner finishes copying it.
        Self(
            NonNull::new(unsafe { native_color_state_list_create(raw.as_ptr(), raw.len()) })
                .expect("color handle"),
        )
    }

    fn facts(&self) -> NativeColorFacts {
        // SAFETY: This wrapper retains the immutable list throughout the read.
        unsafe { native_color_state_list_facts(self.0.as_ptr()) }
    }

    /// First color, last empty-spec color if any, or RED for an empty list.
    pub fn default_color(&self) -> u32 {
        self.facts().default_color
    }

    /// Whether the first state specification exists and is nonempty.
    pub fn is_stateful(&self) -> Result<bool, native_handler_runtime::CallbackFailure> {
        let mut output = false;
        let failure = unsafe { native_color_state_list_is_stateful(self.0.as_ptr(), &mut output) };
        if failure.is_null() { Ok(output) }
        else { Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Whether every color has alpha 255 (also true for an empty list).
    pub fn is_opaque(&self) -> bool {
        self.facts().is_opaque
    }

    /// Whether the owner retained unresolved theme attributes during inflation.
    pub fn can_apply_theme(&self) -> bool {
        self.facts().can_apply_theme
    }

    /// Combined ComplexColor base and ColorStateList Android configuration masks.
    pub fn changing_configurations(&self) -> u32 {
        self.facts().changing_configurations
    }

    /// ConstantState.getChangingConfigurations excludes ComplexColor's base mask.
    pub fn factory_changing_configurations(&self) -> u32 {
        self.facts().factory_changing_configurations
    }

    /// ResourcesImpl assigns the XML value's Android configuration mask after loading it.
    pub fn set_base_changing_configurations(&self, configurations: u32) {
        // SAFETY: This handle retains the same instance; the owner synchronizes its base mask.
        unsafe { native_color_state_list_set_base_configurations(self.0.as_ptr(), configurations) };
    }

    /// Queries state with an explicit fallback, preserving null sets and zero terminators.
    pub fn get_color_for_state(&self, states: Option<&[u32]>, fallback: u32)
        -> Result<u32, native_handler_runtime::CallbackFailure> {
        let (pointer, count) = states.map_or((std::ptr::null(), 0), |s| (s.as_ptr(), s.len()));
        // SAFETY: List and optional state slice remain live for the synchronous query.
        let mut output = 0;
        let failure = unsafe { native_color_state_list_for_state(self.0.as_ptr(), pointer, count, fallback, &mut output) };
        if failure.is_null() { Ok(output) }
        else { Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Drawable color/tint query using this list's default color as the fallback.
    pub fn color_for_state(&self, states: &[u32]) -> Result<u32, native_handler_runtime::CallbackFailure> {
        self.get_color_for_state(Some(states), self.default_color())
    }
}

impl Clone for ColorStateList {
    fn clone(&self) -> Self {
        // SAFETY: The source remains retained; the new handle retains the same owner instance.
        Self(
            NonNull::new(unsafe { native_color_state_list_clone(self.0.as_ptr()) })
                .expect("color handle"),
        )
    }
}

impl Drop for ColorStateList {
    fn drop(&mut self) {
        // SAFETY: This wrapper owns exactly this retention handle, not another clone's handle.
        unsafe { native_color_state_list_release(self.0.as_ptr()) };
    }
}
