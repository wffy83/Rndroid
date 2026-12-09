// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/AbsSavedState.java
// Copyright (C) 2006 The Android Open Source Project

//! Original android.view.AbsSavedState and the same-object Native saved-state
//! capability. Each state directly owns its superclass and saved data.
#![deny(warnings)]
#![deny(missing_docs)]

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_abs_saved_state;
#[cfg(not(native_framework_libcore))]
extern crate native_text_view_saved_state_fields;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_handler_runtime::CallbackFailure;
use std::{any::Any, ops::Deref, sync::Arc};
pub use crate::native_text_view_saved_state_fields::TextViewSavedStateFields;

/// Actual Parcelable saved state, including original superclass fields.
pub trait SavedStateObject: Send + Sync {
    /// Original Parcelable class name, used only by Parcel and diagnostics.
    fn class_name(&self) -> &'static str;
    /// Original virtual Parcelable.describeContents; each concrete state calls
    /// its actual inherited owner body, never a generic default FD assertion.
    fn describe_contents(&self) -> Result<i32, CallbackFailure>;
    /// Actual virtual toString. The supplied hash is of this complete allocation,
    /// not an inherited field, trait vtable, resident wrapper or temporary lease.
    fn object_to_string_utf16(&self, identity_hash_code: i32) -> Result<Vec<u16>, CallbackFailure>;
    /// Actual inherited AbsSavedState field, not a class-name/type-id guess.
    fn abs_saved_state(&self) -> Option<&AbsSavedState> { None }
    /// Actual inherited View.BaseSavedState field projection. Only the View
    /// data owner interprets its concrete BaseSavedState value; this is NOT a
    /// generic whole-object downcast or a substitute for instanceof metadata.
    fn view_base_saved_state(&self) -> Option<&(dyn Any + Send + Sync)> { None }
    /// Actual TextView.SavedState field facet; unrelated classes return None.
    fn text_view_saved_state(&self) -> Option<&dyn TextViewSavedStateFields> { None }
    /// Actual ProgressBar.SavedState field facet. Only its original data owner
    /// interprets this projection; unrelated Parcelable classes return None.
    fn progress_bar_saved_state(&self) -> Option<&(dyn Any + Send + Sync)> { None }
    /// Actual AbsListView.SavedState field facet, interpreted by its list owner.
    fn abs_list_view_saved_state(&self) -> Option<&(dyn Any + Send + Sync)> { None }
    /// Original AbsSpinner selection, with a popup flag only for Spinner.SavedState.
    fn spinner_saved_state(&self) -> Option<(i64, i32, Option<bool>)> { None }
    /// Actual CompoundButton or CheckedTextView state as interpreted by its widget owner.
    fn checked_widget_saved_state(&self) -> Option<&(dyn Any + Send + Sync)> { None }
    /// Actual ScrollView.SavedState field facet, interpreted by its original owner.
    fn scroll_view_saved_state(&self) -> Option<&(dyn Any + Send + Sync)> { None }
    /// Original open-submenu state, interpreted by ActionMenuPresenter.
    fn action_menu_presenter_state(&self) -> Option<i32> { None }
    /// Original IconMenuView state of the currently focused child.
    fn icon_menu_focused_position(&self) -> Option<i32> { None }
    /// Toolbar's expanded menu item ID and whether its overflow window was showing.
    fn toolbar_saved_state(&self) -> Option<(i32, bool)> { None }
    /// Original PhoneWindow panel state, interpreted by its declaring owner.
    fn panel_saved_state(&self) -> Option<&(dyn Any + Send + Sync)> { None }
    /// A presenter whose original Parcelable is a Bundle keeps that same Bundle allocation.
    #[cfg(target_os = "android")]
    fn bundle_state(self: Arc<Self>) -> Option<crate::native_bundle_object::BundleReference> { None }
    /// Original body only; write_typed below writes the nullable class header.
    /// # Safety
    /// Original serialized owner, with this object's complete lease alive for
    /// all nested Parcel/CharSequence callbacks and their failure readout.
    unsafe fn write_to_parcel(&self, destination: Option<&mut BorrowedParcel<'_>>, flags: i32)
        -> Result<(), CallbackFailure>;
}
/// Same resident actual Parcelable allocation. This is not an outward lease.
#[derive(Clone)]
pub struct SavedState(Arc<dyn SavedStateObject>);
/// One outward/temporary hold of the same state and its owned data.
#[derive(Clone)]
pub struct SavedStateLease { state: SavedState }
impl SavedState {
    /// Project the actual concrete allocation without allocating an adapter.
    pub fn new<T: SavedStateObject + 'static>(state: Arc<T>) -> Self { Self(state) }
    /// Same actual object, used for class facts/field borrows only when resident.
    pub fn object(&self) -> &(dyn SavedStateObject + 'static) { &*self.0 }
    /// Original referential identity (the allocation, not a trait vtable).
    pub fn same_instance(&self, other: &Self) -> bool {
        std::ptr::eq(Arc::as_ptr(&self.0).cast::<()>(), Arc::as_ptr(&other.0).cast::<()>())
    }
    /// Hold the same state. Its Rust fields own the superclass and all data;
    /// no duplicate superclass support chain or ancestry is constructed.
    pub fn rooted(&self) -> Result<SavedStateLease, CallbackFailure> {
        Ok(SavedStateLease { state: self.clone() })
    }
}
impl SavedStateLease {
    /// Retain the original Bundle when this Parcelable belongs to that class.
    #[cfg(target_os = "android")]
    pub(crate) fn bundle_state(&self) -> Option<crate::native_bundle_object::BundleReference> {
        self.state.0.clone().bundle_state()
    }
    /// Original Object.toString of the SAME concrete state, with its complete
    /// source lease retained through the virtual.
    pub fn object_to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        let identity = Arc::as_ptr(&self.state.0).cast::<()>() as usize as u32 as i32;
        self.object().object_to_string_utf16(identity)
    }
    /// The SAME actual object while this complete consumer remains alive.
    pub fn object(&self) -> &(dyn SavedStateObject + 'static) { self.state.object() }
    /// Bare resident object for an original Android field commit only.
    pub fn resident(&self) -> SavedState { self.state.clone() }

}
impl Deref for SavedStateLease {
    type Target = dyn SavedStateObject;
    fn deref(&self) -> &Self::Target { self.object() }
}

/// Original final superclass-state field, embedded by actual derived states.
pub struct AbsSavedState { super_state: Option<SavedState> }
impl AbsSavedState {
    /// Original derived constructor: null is illegal, the unique EMPTY becomes
    /// null. This is intentionally different from the Parcel constructor.
    pub fn new(super_state: Option<&SavedStateLease>) -> Result<Self, CallbackFailure> {
        let super_state = super_state.ok_or_else(|| native_throwable_sdk::illegal_argument_message(Some(
            &"superState must not be null".to_utf16_vec())))?;
        let value = super_state.resident();
        Ok(Self { super_state: if value.same_instance(&empty_state()) { None } else { Some(value) } })
    }
    /// Original Parcel constructor returns its same-object input lease as an
    /// admission bridge through all following subclass fields/root creation.
    pub fn from_parcel(source: Option<&BorrowedParcel<'_>>, creator: &dyn SavedStateCreator)
        -> Result<(Self, Option<SavedStateLease>), CallbackFailure> {
        let state = read_typed(source, creator)?;
        let super_state = Some(state.as_ref().map(SavedStateLease::resident).unwrap_or_else(empty_state));
        Ok((Self { super_state }, state))
    }
    /// Original nullable mSuperState. No EMPTY normalization at this getter.
    pub fn super_state(&self) -> Option<&SavedState> { self.super_state.as_ref() }
    /// Original first write in each subclass's Parcelable body.
    /// # Safety
    /// Caller holds the containing complete SavedStateLease through the call.
    pub unsafe fn write_to_parcel(&self, destination: Option<&mut BorrowedParcel<'_>>, flags: i32)
        -> Result<(), CallbackFailure> {
        let destination = destination.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let state = self.super_state.as_ref().map(SavedState::rooted).transpose()?;
        write_typed(state.as_ref(), Some(destination), flags)
    }
    /// Original no-file-descriptor declaration.
    pub fn describe_contents(&self) -> i32 { 0 }
    /// Original inherited Object default body. The algorithm remains in CoreOj;
    /// this superclass does not invent class identity or use its own field address.
    pub fn default_object_to_string(&self, class_name: &str, identity_hash_code: i32)
        -> Result<Vec<u16>, CallbackFailure> {
        native_core_oj::native_java_lang_object::default_to_string(class_name, identity_hash_code)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())
    }
}
struct EmptyState(AbsSavedState);
impl SavedStateObject for EmptyState {
    fn class_name(&self) -> &'static str { "android.view.AbsSavedState$1" }
    fn describe_contents(&self) -> Result<i32, CallbackFailure> { Ok(self.0.describe_contents()) }
    fn object_to_string_utf16(&self, identity_hash_code: i32) -> Result<Vec<u16>, CallbackFailure> {
        self.0.default_object_to_string(self.class_name(), identity_hash_code)
    }
    fn abs_saved_state(&self) -> Option<&AbsSavedState> { Some(&self.0) }
    unsafe fn write_to_parcel(&self, destination: Option<&mut BorrowedParcel<'_>>, flags: i32)
        -> Result<(), CallbackFailure> { self.0.write_to_parcel(destination, flags) }
}
/// Original one class-static anonymous EMPTY_STATE, shared by every subclass.
pub fn empty_state() -> SavedState {
    static EMPTY: once_cell::sync::Lazy<SavedState> = once_cell::sync::Lazy::new(||
        SavedState::new(Arc::new(EmptyState(AbsSavedState { super_state: None }))));
    EMPTY.clone()
}
/// Native projection of actual Parcelable creator selection, supplied by the
/// real containing state owner. No global registry, reflection or VM loader.
pub trait SavedStateCreator {
    /// Header has already been consumed; create the matching original body.
    fn create(&self, class_name: &[u16], source: &BorrowedParcel<'_>) -> Result<SavedStateLease, CallbackFailure>;
}
/// Original nullable readParcelable class-name header then its actual creator.
pub fn read_typed(source: Option<&BorrowedParcel<'_>>, creator: &dyn SavedStateCreator)
    -> Result<Option<SavedStateLease>, CallbackFailure> {
    let source = source.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    match proxy::read_string16_original(source)? {
        None => Ok(None), Some(class) => creator.create(&class, source).map(Some),
    }
}
/// Original nullable writeParcelable header followed by the same object's body.
/// # Safety
/// Same original serialized Parcelable and Parcel; no loan spans callbacks.
pub unsafe fn write_typed(state: Option<&SavedStateLease>, destination: Option<&mut BorrowedParcel<'_>>, flags: i32)
    -> Result<(), CallbackFailure> {
    let destination = destination.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let class = state.map(|state| state.class_name().to_utf16_vec());
    proxy::write_string16(destination, class.as_deref()).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
    if let Some(state) = state { state.write_to_parcel(Some(destination), flags)?; }
    Ok(())
}
/// Original AbsSavedState.CREATOR, including the inherited anonymous creator.
pub fn create_empty(source: Option<&BorrowedParcel<'_>>, creator: &dyn SavedStateCreator)
    -> Result<SavedStateLease, CallbackFailure> {
    if read_typed(source, creator)?.is_some() {
        return Err(native_throwable_sdk::illegal_state_message(Some(
            &"superState must be null".to_utf16_vec())));
    }
    empty_state().rooted()
}
