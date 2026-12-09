// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless DisplayAreaOrganizer API and same-owner DisplayAreaInfo loans.
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_display_area_organizer_sdk;
#[cfg(not(native_framework_libcore))]
extern crate native_task_organizer_sdk;

use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_configuration_client::Configuration;
use native_handler_runtime::CallbackFailure;
use native_surface_control_sdk::SurfaceControl;
use std::{ffi::c_void, mem::MaybeUninit};
/// Actual original anonymous Stub overrides, with the original Executor in the APP.
#[repr(C)]
#[derive(Clone)]
pub struct Callbacks {
    /// Weak/inward enclosing subclass, not a permanent whole-APP root.
    pub object: SharedReference,
    /// Produces a strong same whole-object lease at each outward escape.
    pub root: unsafe extern "C" fn(*const c_void, *mut Reference) -> *mut c_void,
    /// Original executor submission of onDisplayAreaAppeared.
    pub appeared: unsafe extern "C" fn(*const c_void, *const InfoLoan, *const Reference) -> *mut c_void,
    /// Original executor submission of onDisplayAreaVanished.
    pub vanished: unsafe extern "C" fn(*const c_void, *const InfoLoan) -> *mut c_void,
    /// Original executor submission of onDisplayAreaInfoChanged.
    pub changed: unsafe extern "C" fn(*const c_void, *const InfoLoan) -> *mut c_void,
}
/// Same actual DisplayAreaInfo, not APP interpreted owner layout.
#[repr(C)]
#[derive(Clone)]
pub struct InfoLoan {
    /// Original allocating object.
    pub object: SharedReference,
    /// Actual immutable displayId.
    pub display_id: unsafe extern "C" fn(*const c_void) -> i32,
    /// Actual immutable featureId.
    pub feature_id: unsafe extern "C" fn(*const c_void) -> i32,
    /// Same final Configuration field, retaining it at this read.
    pub configuration: unsafe extern "C" fn(*const c_void, *mut Configuration),
    /// Original DisplayAreaInfo.toString at an actual error-message evaluation.
    pub object_string: unsafe extern "C" fn(*const c_void,
        unsafe extern "C" fn(*mut c_void, *const u16, usize), *mut c_void) -> *mut c_void,
    /// Same original final WindowContainerToken field, retained at this read.
    pub token: unsafe extern "C" fn(*const c_void, *mut Reference),
}
/// Original retained DisplayAreaInfo.
#[derive(Clone)]
pub struct Info(InfoLoan);
impl Info {
    /// Original same token wrapper, including its actual Binder identity.
    pub fn token(&self) -> crate::native_task_organizer_sdk::WindowContainerToken {
        let mut output = MaybeUninit::uninit();
        unsafe { (self.0.token)(self.0.object.as_ptr(), output.as_mut_ptr()); }
        unsafe { crate::native_task_organizer_sdk::WindowContainerToken::from_owned_reference(output.assume_init()) }
    }
    /// Original virtual toString; no APP reconstruction from copied fields.
    pub fn object_to_string(&self) -> Result<Vec<u16>, CallbackFailure> {
        // API: M:java.lang.Object#toString()
        unsafe extern "C" fn receive(output: *mut c_void, units: *const u16, length: usize) {
            output.cast::<Vec<u16>>().write(if length == 0 { Vec::new() } else {
                std::slice::from_raw_parts(units, length).to_vec()
            });
        }
        let mut result = Vec::new();
        complete(unsafe { (self.0.object_string)(self.0.object.as_ptr(), receive, (&mut result as *mut Vec<u16>).cast()) })?;
        Ok(result)
    }
    /// Retains an issuer's synchronous loan.
    /// # Safety
    /// All loan operations belong to this same version and remain resident.
    pub unsafe fn from_borrowed(value: &InfoLoan) -> Self { Self(value.clone()) }
    /// Actual displayId field at this read.
    pub fn display_id(&self) -> i32 { unsafe { (self.0.display_id)(self.0.object.as_ptr()) } }
    /// Actual featureId field at this read.
    pub fn feature_id(&self) -> i32 { unsafe { (self.0.feature_id)(self.0.object.as_ptr()) } }
    /// Same original Configuration object, not a field snapshot.
    pub fn configuration(&self) -> Configuration {
        let mut output = MaybeUninit::uninit();
        unsafe { (self.0.configuration)(self.0.object.as_ptr(), output.as_mut_ptr()); output.assume_init() }
    }
}
/// Original DisplayAreaAppearedInfo getter results; both are nullable until dereference.
#[repr(C)]
#[derive(Clone)]
pub struct AppearedLoan {
    /// Same actual DisplayAreaAppearedInfo object.
    pub object: Reference,
    /// Original nullable getDisplayAreaInfo at this read.
    pub info: unsafe extern "C" fn(*const c_void, *mut InfoLoan, *mut bool),
    /// Original nullable getLeash at this read.
    pub leash: unsafe extern "C" fn(*const c_void, *mut Reference, *mut bool),
}
/// Same returned list with synchronous live element reads, not executor delivery.
#[repr(C)]
pub struct ListLoan {
    /// Original list owner.
    pub object: Reference,
    /// Same list size.
    pub length: unsafe extern "C" fn(*const c_void) -> usize,
    /// Same list element and nullable final fields.
    pub element: unsafe extern "C" fn(*const c_void, usize, *mut AppearedLoan) -> *mut c_void,
}
/// Original resident DisplayAreaOrganizer subclass/Stub holder.
#[derive(Clone)]
pub struct DisplayAreaOrganizer(SharedReference);
/// Same returned ArrayList, synchronously read by the original constructor.
pub struct DisplayAreaList(ListLoan);
impl DisplayAreaList {
    /// Original list size at this read.
    pub fn len(&self) -> usize { unsafe { (self.0.length)(self.0.object.as_ptr()) } }
    /// Original empty predicate.
    pub fn is_empty(&self) -> bool { self.len() == 0 }
    /// Original same element at this index.
    pub fn get(&self, index: usize) -> Result<DisplayAreaAppearedInfo, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        complete(unsafe { (self.0.element)(self.0.object.as_ptr(), index, output.as_mut_ptr()) })?;
        Ok(DisplayAreaAppearedInfo(unsafe { output.assume_init() }))
    }
}
/// Same original DisplayAreaAppearedInfo with nullable fields until the actual consumer.
pub struct DisplayAreaAppearedInfo(AppearedLoan);
impl DisplayAreaAppearedInfo {
    /// Original getter retains the same DisplayAreaInfo.
    pub fn info(&self) -> Option<Info> {
        let mut output = MaybeUninit::uninit(); let mut present = false;
        unsafe { (self.0.info)(self.0.object.as_ptr(), output.as_mut_ptr(), &mut present); }
        if present { Some(Info(unsafe { output.assume_init() })) } else { None }
    }
    /// Original getter retains the same SurfaceControl wrapper.
    pub fn leash(&self) -> Option<SurfaceControl> {
        let mut output = MaybeUninit::uninit(); let mut present = false;
        unsafe { (self.0.leash)(self.0.object.as_ptr(), output.as_mut_ptr(), &mut present); }
        if present { Some(unsafe { SurfaceControl::from_owned_reference(output.assume_init()) }) } else { None }
    }
}
impl DisplayAreaOrganizer {
    /// Original DisplayAreaOrganizer(Executor); executor is bound by the supplied callbacks.
    pub fn new(callbacks: Callbacks, source: &SourceBinding) -> Result<Self, CallbackFailure> {
        extern "C" { fn native_display_area_organizer_sdk_new(callbacks: *const Callbacks,
            source: *const SourceBinding, output: *mut SharedReference) -> *mut c_void; }
        let mut output = MaybeUninit::uninit();
        complete(unsafe { native_display_area_organizer_sdk_new(&callbacks, source, output.as_mut_ptr()) })?;
        Ok(Self(unsafe { output.assume_init() }))
    }
    /// Original registerOrganizer and synchronous returned list.
    pub fn register(&self, feature: i32) -> Result<DisplayAreaList, CallbackFailure> {
        extern "C" { fn native_display_area_organizer_sdk_register(object: *const Reference,
            feature: i32, output: *mut ListLoan) -> *mut c_void; }
        let mut output = MaybeUninit::uninit();
        complete(unsafe { native_display_area_organizer_sdk_register(self.0.as_reference(), feature, output.as_mut_ptr()) })?;
        Ok(DisplayAreaList(unsafe { output.assume_init() }))
    }
    /// Original unregisterOrganizer, with the same Stub identity.
    pub fn unregister(&self) -> Result<(), CallbackFailure> {
        extern "C" { fn native_display_area_organizer_sdk_unregister(object: *const Reference) -> *mut c_void; }
        complete(unsafe { native_display_area_organizer_sdk_unregister(self.0.as_reference()) })
    }
}
fn complete(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
