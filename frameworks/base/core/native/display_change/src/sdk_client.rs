// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless original Binder/object APIs. All peer state and Parcelable fields
//! stay in their allocating Framework owners.

#[cfg(not(native_framework_libcore))]
extern crate self as native_display_change_sdk;
#[cfg(not(native_framework_libcore))]
extern crate native_task_organizer_sdk;

mod sdk_abi;
pub use sdk_abi::ControllerCallbacks;
use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit};

extern "C" {
    fn native_display_change_controller_sdk_new(callbacks: *const ControllerCallbacks,
        source: *const SourceBinding, out: *mut Reference) -> *mut c_void;
    fn native_display_change_callback_sdk_continue(object: *const Reference,
        transaction: *const Reference, remote_exception: *mut bool) -> *mut c_void;
    fn native_window_container_transaction_sdk_new(out: *mut Reference) -> *mut c_void;
}
fn completion(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else {
        Err(unsafe { CallbackFailure::from_owned_handle(failure) })
    }
}
/// Original class object; this holds no strong native peer or whole Application.
#[derive(Clone)]
pub struct Controller { object: SharedReference }
impl Controller {
    /// Original Binder superclass/attachInterface construction for this subclass.
    pub fn new(callbacks: ControllerCallbacks, source: &SourceBinding) -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        completion(unsafe { native_display_change_controller_sdk_new(&callbacks, source, output.as_mut_ptr()) })?;
        Ok(Self { object: unsafe { SharedReference::from_owned(output.assume_init()) } })
    }
    /// Same original object for IWindowManager's actual API receiver.
    pub fn as_reference(&self) -> &Reference { self.object.as_reference() }
}
/// Original nullable DisplayAreaInfo, preserving same local object identity.
#[derive(Clone)]
pub struct DisplayAreaInfo { object: SharedReference }
impl DisplayAreaInfo {
    /// # Safety
    /// Borrow issued by the current same-version Framework CREATOR/class owner.
    pub unsafe fn from_borrowed_reference(object: &Reference) -> Self { Self { object: SharedReference::from_owned(object.clone()) } }
    /// Borrows the exact original object for another actual display-change listener.
    pub fn as_reference(&self) -> &Reference { self.object.as_reference() }
}
/// Original IDisplayChangeWindowCallback view; not a second callback identity.
#[derive(Clone)]
pub struct Callback { object: SharedReference }
/// Original producer failure with its checked catch membership, never inferred
/// from a wire status, diagnostic String or a guessed class name.
pub struct CallFailure {
    /// Same retained original failure and supplying source.
    pub original: CallbackFailure,
    /// True only when the producer establishes original RemoteException membership.
    pub remote_exception: bool,
}
impl Callback {
    /// # Safety
    /// Borrow issued by Framework's same-version original asInterface owner.
    pub unsafe fn from_borrowed_reference(object: &Reference) -> Self { Self { object: SharedReference::from_owned(object.clone()) } }
    /// Same synchronous nullable WindowContainerTransaction argument.
    pub fn continue_display_change(&self, transaction: Option<&WindowContainerTransaction>)
        -> Result<(), CallFailure> {
        let mut remote_exception = false;
        completion(unsafe { native_display_change_callback_sdk_continue(self.object.as_reference(),
            transaction.map_or(std::ptr::null(), |value| value.as_reference()), &mut remote_exception) })
            .map_err(|original| CallFailure { original, remote_exception })
    }
}
/// The actual Framework constructor object, not APP copies of operation maps.
#[derive(Clone)]
pub struct WindowContainerTransaction { object: SharedReference }
impl WindowContainerTransaction {
    /// Adopts the actual Framework value returned by the original CREATOR.
    pub fn read_from_parcel(parcel: &binder::binder_impl::BorrowedParcel<'_>) -> Result<Self, CallbackFailure> {
        use binder::unstable_api::AsNative;
        extern "C" {
            fn native_window_container_transaction_sdk_read(parcel: *const c_void, output: *mut Reference) -> *mut c_void;
        }
        let mut output = std::mem::MaybeUninit::uninit();
        completion(unsafe { native_window_container_transaction_sdk_read(parcel.as_native().cast(), output.as_mut_ptr()) })?;
        Ok(Self { object: unsafe { SharedReference::from_owned(output.assume_init()) } })
    }

    /// Writes the original hierarchy and change operations after the caller's typed marker.
    pub fn write_to_parcel(&self, parcel: &mut binder::binder_impl::BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
        use binder::unstable_api::AsNative;
        extern "C" {
            fn native_window_container_transaction_sdk_write(value: *const Reference, parcel: *mut c_void) -> *mut c_void;
        }
        completion(unsafe { native_window_container_transaction_sdk_write(self.as_reference(), parcel.as_native_mut().cast()) })
    }

    /// Reads the original typed arguments and appends the same hierarchy operation.
    pub fn send_pending_intent_from_parcel(&self,
        parcel: &binder::binder_impl::BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
        use binder::unstable_api::AsNative;
        extern "C" {
            fn native_window_container_transaction_sdk_send_pending_intent(
                object: *const Reference, parcel: *const c_void) -> *mut c_void;
        }
        completion(unsafe { native_window_container_transaction_sdk_send_pending_intent(
            self.as_reference(), parcel.as_native().cast()) })
    }

    /// Restores the original task order as part of this same finish transaction.
    pub fn restore_transient_order(&self, token: &crate::native_task_organizer_sdk::WindowContainerToken)
        -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_window_container_transaction_sdk_restore_transient_order(
                object: *const Reference, token: *const Reference) -> *mut c_void;
        }
        completion(unsafe { native_window_container_transaction_sdk_restore_transient_order(
            self.as_reference(), token.as_reference()) })
    }
    /// Original virtual string, evaluated from the same current Framework object.
    pub fn object_to_string(&self) -> Result<Vec<u16>, CallbackFailure> {
        extern "C" { fn native_window_container_transaction_sdk_to_string(object: *const Reference,
            receive: unsafe extern "C" fn(*mut c_void, *const u16, usize), output: *mut c_void) -> *mut c_void; }
        // API: M:java.lang.Object#toString()
        unsafe extern "C" fn receive(output: *mut c_void, text: *const u16, length: usize) {
            *output.cast::<Vec<u16>>() = if length == 0 { Vec::new() }
                else { std::slice::from_raw_parts(text, length).to_vec() };
        }
        let mut output = Vec::new();
        completion(unsafe { native_window_container_transaction_sdk_to_string(self.as_reference(),
            receive, (&mut output as *mut Vec<u16>).cast()) })?;
        Ok(output)
    }
    /// Original isEmpty over the same current change map and ordered operation list.
    pub fn is_empty(&self) -> Result<bool, CallbackFailure> {
        extern "C" { fn native_window_container_transaction_sdk_is_empty(object: *const Reference,
            output: *mut bool) -> *mut c_void; }
        let mut output = false;
        completion(unsafe { native_window_container_transaction_sdk_is_empty(self.as_reference(), &mut output) })?;
        Ok(output)
    }
    /// Original WindowOrganizer.applyTransaction applied to the same retained WCT.
    pub fn apply(&self) -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_window_organizer_sdk_apply_transaction(transaction: *const Reference) -> *mut c_void;
        }
        completion(unsafe { native_window_organizer_sdk_apply_transaction(self.as_reference()) })
    }

    /// Original setBounds copies the caller's current four Rect fields into the same Change.
    pub fn set_bounds(&self, token: &crate::native_task_organizer_sdk::WindowContainerToken,
        left: i32, top: i32, right: i32, bottom: i32) -> Result<&Self, CallbackFailure> {
        extern "C" { fn native_window_container_transaction_sdk_set_bounds(object: *const Reference,
            token: *const Reference, left: i32, top: i32, right: i32, bottom: i32) -> *mut c_void; }
        completion(unsafe { native_window_container_transaction_sdk_set_bounds(self.as_reference(),
            token.as_reference(), left, top, right, bottom) })?;
        Ok(self)
    }
    /// Original pending windowing-mode change on this container.
    pub fn set_windowing_mode(&self, token: &crate::native_task_organizer_sdk::WindowContainerToken,
        mode: i32) -> Result<&Self, CallbackFailure> {
        extern "C" { fn native_window_container_transaction_sdk_set_windowing_mode(
            object: *const Reference, token: *const Reference, mode: i32) -> *mut c_void; }
        completion(unsafe { native_window_container_transaction_sdk_set_windowing_mode(
            self.as_reference(), token.as_reference(), mode) })?;
        Ok(self)
    }
    /// Original force-translucent flag/mask mutation, returning this same transaction.
    pub fn set_force_translucent(&self, token: &crate::native_task_organizer_sdk::WindowContainerToken,
        force: bool) -> Result<&Self, CallbackFailure> {
        extern "C" { fn native_window_container_transaction_sdk_set_force_translucent(object: *const Reference,
            token: *const Reference, force: bool) -> *mut c_void; }
        completion(unsafe { native_window_container_transaction_sdk_set_force_translucent(
            self.as_reference(), token.as_reference(), force) })?;
        Ok(self)
    }
    /// Original ordered reparent append; a null parent remains null for the original WMS branch.
    pub fn reparent(&self, token: &crate::native_task_organizer_sdk::WindowContainerToken,
        parent: Option<&crate::native_task_organizer_sdk::WindowContainerToken>, on_top: bool)
        -> Result<&Self, CallbackFailure> {
        extern "C" { fn native_window_container_transaction_sdk_reparent(object: *const Reference,
            token: *const Reference, parent: *const Reference, on_top: bool) -> *mut c_void; }
        completion(unsafe { native_window_container_transaction_sdk_reparent(self.as_reference(),
            token.as_reference(), parent.map_or(std::ptr::null(), |value| value.as_reference()), on_top) })?;
        Ok(self)
    }
    /// Original ordered append for moving the task within its current parent.
    pub fn reorder(&self, token: &crate::native_task_organizer_sdk::WindowContainerToken,
        on_top: bool) -> Result<&Self, CallbackFailure> {
        extern "C" { fn native_window_container_transaction_sdk_reorder(object: *const Reference,
            token: *const Reference, on_top: bool) -> *mut c_void; }
        completion(unsafe { native_window_container_transaction_sdk_reorder(self.as_reference(),
            token.as_reference(), on_top) })?;
        Ok(self)
    }
    /// Original ordered adjacent-root append over the same two tokens.
    pub fn set_adjacent_roots(&self, first: &crate::native_task_organizer_sdk::WindowContainerToken,
        second: &crate::native_task_organizer_sdk::WindowContainerToken) -> Result<&Self, CallbackFailure> {
        extern "C" { fn native_window_container_transaction_sdk_set_adjacent_roots(object: *const Reference,
            first: *const Reference, second: *const Reference) -> *mut c_void; }
        completion(unsafe { native_window_container_transaction_sdk_set_adjacent_roots(self.as_reference(),
            first.as_reference(), second.as_reference()) })?;
        Ok(self)
    }
    /// Original clearRoot=false launch-adjacent hierarchy append.
    pub fn set_launch_adjacent_flag_root(&self, token: &crate::native_task_organizer_sdk::WindowContainerToken)
        -> Result<&Self, CallbackFailure> {
        extern "C" { fn native_window_container_transaction_sdk_set_launch_adjacent_flag_root(object: *const Reference,
            token: *const Reference) -> *mut c_void; }
        completion(unsafe { native_window_container_transaction_sdk_set_launch_adjacent_flag_root(
            self.as_reference(), token.as_reference()) })?;
        Ok(self)
    }
    /// Original clearRoot=true operation, retaining the same transaction/token identities.
    pub fn clear_launch_adjacent_flag_root(&self, token: &crate::native_task_organizer_sdk::WindowContainerToken)
        -> Result<&Self, CallbackFailure> {
        extern "C" { fn native_window_container_transaction_sdk_clear_launch_adjacent_flag_root(object: *const Reference,
            token: *const Reference) -> *mut c_void; }
        completion(unsafe { native_window_container_transaction_sdk_clear_launch_adjacent_flag_root(
            self.as_reference(), token.as_reference()) })?;
        Ok(self)
    }
    /// Original empty maps/list/default-token constructor at the actual Shell call.
    pub fn new() -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        completion(unsafe { native_window_container_transaction_sdk_new(output.as_mut_ptr()) })?;
        Ok(Self { object: unsafe { SharedReference::from_owned(output.assume_init()) } })
    }
    /// Same original transaction for actual listeners and continuation.
    pub fn as_reference(&self) -> &Reference { self.object.as_reference() }
}
