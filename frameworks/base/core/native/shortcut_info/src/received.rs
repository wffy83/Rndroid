// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/pm/ShortcutInfo.java
// Copyright (C) 2016 The Android Open Source Project

//! Original ShortcutInfo objects decoded by the Framework LauncherApps read.
//! The complete received value stays in its Framework owner. APP SDKs hold only
//! its canonical API reference, not a second value or a scratch getter Parcel.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::Reference;
use crate::native_intent_sdk_owner::{ComponentReference, Utf16ComponentName};
use native_shortcut_service_aidl::aidl::com::android::server::pm::nativeshortcut::
    NativeShortcutInfo::NativeShortcutInfo;
use std::{ffi::c_void, sync::{Arc, Mutex}};

/// This actual returned Parcelable object's fields. Only disabledMessage is
/// subsequently changed by LauncherApps.maybeUpdateDisabledMessage.
pub struct ReceivedShortcutInfo {
    value: Mutex<NativeShortcutInfo>,
    activity: Option<ComponentReference>,
}
impl ReceivedShortcutInfo {
    /// Original flags for the same-platform LauncherApps icon branch.
    pub fn flags(&self)->i32{self.value.lock().unwrap_or_else(std::sync::PoisonError::into_inner).flags}
    /// Original user id at this getter's actual call position.
    pub fn user_id(&self)->i32{self.value.lock().unwrap_or_else(std::sync::PoisonError::into_inner).userId}
    /// Original package String for this same received value.
    pub fn package_name(&self)->Vec<u16>{self.value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        .packageName.to_utf16_vec()}
    /// Original null mIcon test, separate from mIconResId and its flags.
    pub fn has_pending_icon(&self)->bool{self.value.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon.is_some()}
    /// Adopts one actual Binder-decoded complete ShortcutInfo, preserving the
    /// independently transported mIconResId even when mIcon is null.
    pub fn from_parcel(value: NativeShortcutInfo) -> Arc<Self> {
        let activity = value.activity.as_ref().map(|component|
            ComponentReference::from_utf16_component(Arc::new(Utf16ComponentName::from_utf16(
                component.packageName.to_utf16_vec(), component.className.to_utf16_vec()))));
        Arc::new(Self { value: Mutex::new(value), activity })
    }
    /// Original getDisabledReason for the platform's direct same-owner call.
    pub fn disabled_reason(&self) -> i32 {
        self.value.lock().unwrap_or_else(std::sync::PoisonError::into_inner).disabledReason
    }
    /// Original setDisabledMessage on this same received object, not a copy
    /// returned independently to its APP reader.
    pub fn set_disabled_message(&self, message: String) {
        self.value.lock().unwrap_or_else(std::sync::PoisonError::into_inner).disabledMessage=Some(message);
    }
    /// Original hidden getIconResourceId for the same-platform Framework icon
    /// loader. It is not invented as a new APP/private C getter.
    pub fn icon_resource_id(&self) -> i32 {
        self.value.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iconResourceId
    }
}

/// One owned API reference to this exact ShortcutInfo allocation.
pub fn reference(info: Arc<ReceivedShortcutInfo>) -> Reference {
    unsafe { Reference::from_class_parts(Arc::into_raw(info).cast(), retain, release, REFERENCE_CLASS.identity()) }
}
/// Borrows this same received object for a same-platform Framework API call.
/// # Safety
/// The canonical reference is retained through the returned synchronous loan.
pub unsafe fn original(reference:&Reference)->Result<&ReceivedShortcutInfo,native_handler_runtime::CallbackFailure>{
    if !reference.has_class(REFERENCE_CLASS.identity()){
        return Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
            "ShortcutInfo reference has another allocating issuer")));}
    Ok(&*reference.as_ptr().cast::<ReceivedShortcutInfo>())
}
// API: M:android.content.pm.LauncherApps#getShortcuts(android.content.pm.LauncherApps.ShortcutQuery,android.os.UserHandle)
unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<ReceivedShortcutInfo>()); }
// API: M:android.content.pm.LauncherApps#getShortcuts(android.content.pm.LauncherApps.ShortcutQuery,android.os.UserHandle)
unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<ReceivedShortcutInfo>())); }
unsafe fn borrow<'a>(reference: *const Reference) -> &'a ReceivedShortcutInfo {
    &*(*reference).as_ptr().cast::<ReceivedShortcutInfo>()
}
type TextReceiver=unsafe extern "C" fn(*mut c_void,*const u16,usize,bool)->*mut c_void;
fn emit(value:Option<&str>,context:*mut c_void,receive:TextReceiver)->*mut c_void {
    let value=value.map(|value|value.to_utf16_vec());
    unsafe{receive(context,value.as_ref().map_or(std::ptr::null(),Vec::as_ptr),
        value.as_ref().map_or(0,Vec::len),value.is_some())}
}
unsafe fn read_text(reference:*const Reference,which:u8,context:*mut c_void,receive:TextReceiver)->*mut c_void {
    let info=borrow(reference);
    let text={let value=info.value.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match which{0=>Some(value.packageName.clone()),1=>Some(value.r#id.clone()),
            2=>value.shortLabel.clone(),3=>value.longLabel.clone(),_=>unreachable!()}};
    emit(text.as_deref(),context,receive)
}
/// Original getPackage's nonnull String from this same object.
/// # Safety
/// Reference and receiver are synchronous retained API loans.
// API: M:android.content.pm.ShortcutInfo#getPackage()
#[no_mangle]
pub unsafe extern "C" fn native_shortcut_info_sdk_package(value:*const Reference,context:*mut c_void,receive:TextReceiver)->*mut c_void {
    read_text(value,0,context,receive)
}
/// Original getId's nonnull String from this same object.
/// # Safety
/// Reference and receiver follow getPackage's same-object loan.
// API: M:android.content.pm.ShortcutInfo#getId()
#[no_mangle]
pub unsafe extern "C" fn native_shortcut_info_sdk_id(value:*const Reference,context:*mut c_void,receive:TextReceiver)->*mut c_void {
    read_text(value,1,context,receive)
}
/// Original nullable short-label CharSequence's plain String value.
/// # Safety
/// The original received value and synchronous receiver remain live.
// API: M:android.content.pm.ShortcutInfo#getShortLabel()
#[no_mangle]
pub unsafe extern "C" fn native_shortcut_info_sdk_short_label(value:*const Reference,context:*mut c_void,receive:TextReceiver)->*mut c_void {
    read_text(value,2,context,receive)
}
/// Original nullable long-label CharSequence's plain String value.
/// # Safety
/// Same retained reference and synchronous text receiver contract.
// API: M:android.content.pm.ShortcutInfo#getLongLabel()
#[no_mangle]
pub unsafe extern "C" fn native_shortcut_info_sdk_long_label(value:*const Reference,context:*mut c_void,receive:TextReceiver)->*mut c_void {
    read_text(value,3,context,receive)
}
/// Original getUserHandle().getIdentifier on the same received value.
/// # Safety
/// value retains its original Framework allocating owner through return.
// API: M:android.content.pm.ShortcutInfo#getUserHandle()
#[no_mangle]
pub unsafe extern "C" fn native_shortcut_info_sdk_user(value:*const Reference)->i32 {
    borrow(value).value.lock().unwrap_or_else(std::sync::PoisonError::into_inner).userId
}
/// Original nullable ComponentName allocation; output is written only if present.
/// # Safety
/// All output slots are exclusive and the value remains retained through return.
// API: M:android.content.pm.ShortcutInfo#getActivity()
#[no_mangle]
pub unsafe extern "C" fn native_shortcut_info_sdk_activity(value:*const Reference,output:*mut Reference,present:*mut bool) {
    let activity=borrow(value).activity.as_ref();
    present.write(activity.is_some());
    if let Some(activity)=activity{output.write(crate::native_component_name_sdk_owner::reference(activity.clone()));}
}
/// Original last-change timestamp field.
/// # Safety
/// value is a retained canonical ShortcutInfo reference.
// API: M:android.content.pm.ShortcutInfo#getLastChangedTimestamp()
#[no_mangle]
pub unsafe extern "C" fn native_shortcut_info_sdk_last_changed(value:*const Reference)->i64 {
    borrow(value).value.lock().unwrap_or_else(std::sync::PoisonError::into_inner).lastChangedTimestamp
}
/// Original isDynamic flag test.
/// # Safety
/// value is retained through this synchronous same-owner read.
// API: M:android.content.pm.ShortcutInfo#isDynamic()
#[no_mangle]
pub unsafe extern "C" fn native_shortcut_info_sdk_dynamic(value:*const Reference)->bool {
    borrow(value).value.lock().unwrap_or_else(std::sync::PoisonError::into_inner).r#flags&1!=0
}
/// Original isDeclaredInManifest flag test.
/// # Safety
/// value is retained through this synchronous same-owner read.
// API: M:android.content.pm.ShortcutInfo#isDeclaredInManifest()
#[no_mangle]
pub unsafe extern "C" fn native_shortcut_info_sdk_manifest(value:*const Reference)->bool {
    borrow(value).value.lock().unwrap_or_else(std::sync::PoisonError::into_inner).r#flags&32!=0
}
/// Original isEnabled negates FLAG_DISABLED, not disabledReason.
/// # Safety
/// value is retained through this synchronous same-owner read.
// API: M:android.content.pm.ShortcutInfo#isEnabled()
#[no_mangle]
pub unsafe extern "C" fn native_shortcut_info_sdk_enabled(value:*const Reference)->bool {
    borrow(value).value.lock().unwrap_or_else(std::sync::PoisonError::into_inner).r#flags&64==0
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
