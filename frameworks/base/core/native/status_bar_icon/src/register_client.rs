// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original registration result SDK. Fields are read from the actual Framework
//! record; returned maps, arrays, icons, Rects and Binder retain their identities.
use crate::{StatusBarIcon, arrays::{AppearanceRegions, Letterboxes}};
use binder::{binder_impl::BorrowedParcel, unstable_api::AsNative, SpIBinder};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_java_lang_string_sdk::Utf16String;
use std::{ffi::c_void, mem::MaybeUninit};
#[path = "register_abi.rs"] mod abi;

/// Same original compact map, with the canonical StatusBarIcon SDK binding.
pub type IconMap = native_array_map_sdk::ArrayMap<Utf16String, StatusBarIcon>;
/// Immutable original result allocation. Clone retains the same record.
#[derive(Clone)]
pub struct RegisterStatusBarResult(Reference);
/// One original public-field read, retaining actual mutable object references.
pub struct Fields {
    /// Same original registration-time icon table.
    pub icons: IconMap,
    /// Primary disabled flags.
    pub disabled1: i32,
    /// Appearance bits.
    pub appearance: i32,
    /// Same nullable mutable array of appearance regions.
    pub regions: Option<AppearanceRegions>,
    /// IME visibility bits.
    pub ime_vis: i32,
    /// IME back disposition.
    pub ime_back: i32,
    /// IME-switcher state.
    pub show_switcher: bool,
    /// Secondary disabled flags.
    pub disabled2: i32,
    /// Same nullable IME Binder.
    pub ime_token: Option<SpIBinder>,
    /// IME navbar-colour ownership.
    pub ime_color: bool,
    /// Bar behavior.
    pub behavior: i32,
    /// Requested visible inset types.
    pub requested: i32,
    /// Original nullable package contents, including unpaired UTF-16 units.
    pub package: Option<Vec<u16>>,
    /// Transient bar types.
    pub transient: i32,
    /// Same nullable letterbox-details array.
    pub letterboxes: Option<Letterboxes>,
}
impl RegisterStatusBarResult {
    /// Original CREATOR body after the caller-owned typed-object presence flag.
    pub fn from_parcel(source: &BorrowedParcel<'_>) -> Result<Self, CallbackFailure> {
        extern "C" { fn native_statusbar_result_read(source: *mut c_void, output: *mut Reference) -> *mut c_void; }
        let mut output = MaybeUninit::uninit();
        check(unsafe { native_statusbar_result_read(source.as_native().cast_mut().cast(), output.as_mut_ptr()) })?;
        Ok(Self(unsafe { output.assume_init() }))
    }
    /// Original Parcelable body and nested flag propagation.
    pub fn write_to_parcel(&self, destination: &mut BorrowedParcel<'_>, flags: i32) -> Result<(), CallbackFailure> {
        extern "C" { fn native_statusbar_result_write(value: *const Reference, destination: *mut c_void, flags: i32) -> *mut c_void; }
        check(unsafe { native_statusbar_result_write(&self.0, destination.as_native_mut().cast(), flags) })
    }
    /// Reads public fields without copying referenced tables/arrays or their members.
    pub fn fields(&self) -> Result<Fields, CallbackFailure> {
        extern "C" { fn native_statusbar_result_fields(value: *const Reference, context: *mut c_void,
            receive: unsafe extern "C" fn(*mut c_void, *const abi::FieldsView) -> *mut c_void) -> *mut c_void; }
        // API: F:com.android.internal.statusbar.RegisterStatusBarResult#mIcons, F:com.android.internal.statusbar.RegisterStatusBarResult#mAppearanceRegions, F:com.android.internal.statusbar.RegisterStatusBarResult#mLetterboxDetails
        unsafe extern "C" fn receive(context: *mut c_void, view: *const abi::FieldsView) -> *mut c_void {
            let view = &*view;
            let package = if view.package_present {
                let mut value = Vec::new();
                if value.try_reserve_exact(view.package_length).is_err() {
                    return native_throwable_sdk::out_of_memory_failure().into_owned_handle();
                }
                if view.package_length != 0 { value.extend_from_slice(std::slice::from_raw_parts(view.package, view.package_length)); }
                Some(value)
            } else { None };
            extern "C" { fn AIBinder_incStrong(value: *mut c_void); }
            if !view.ime_token.is_null() { AIBinder_incStrong(view.ime_token); }
            let ime_token = binder::unstable_api::new_spibinder(view.ime_token.cast());
            *context.cast::<Option<Fields>>() = Some(Fields {
                icons: IconMap::from_owned_reference((*view.icons).clone()),
                disabled1: view.disabled1, appearance: view.appearance,
                regions: view.regions.as_ref().map(|value| AppearanceRegions::from_owned_reference(value.clone())),
                ime_vis: view.ime_vis, ime_back: view.ime_back, show_switcher: view.show_switcher,
                disabled2: view.disabled2, ime_token, ime_color: view.ime_color,
                behavior: view.behavior, requested: view.requested, package, transient: view.transient,
                letterboxes: view.letterboxes.as_ref().map(|value| Letterboxes::from_owned_reference(value.clone())),
            });
            std::ptr::null_mut()
        }
        let mut output = None;
        check(unsafe { native_statusbar_result_fields(&self.0, (&mut output as *mut Option<Fields>).cast(), receive) })?;
        Ok(output.expect("synchronous registration field output"))
    }
}

/// Original IStatusBarService.registerStatusBar, using the actual service and
/// actual CommandQueue Binder. Null result stays null for the original caller.
pub fn register_status_bar(service: &SpIBinder, callbacks: Option<&SpIBinder>)
    -> Result<Option<RegisterStatusBarResult>, CallbackFailure> {
    extern "C" { fn native_statusbar_service_register(service: *mut c_void, callbacks: *mut c_void,
        output: *mut Reference, present: *mut bool) -> *mut c_void; }
    let mut output = MaybeUninit::uninit(); let mut present = false;
    check(unsafe { native_statusbar_service_register(service.as_raw().cast(),
        callbacks.map_or(std::ptr::null_mut(), |value| value.as_raw().cast()), output.as_mut_ptr(), &mut present) })?;
    Ok(if present { Some(RegisterStatusBarResult(unsafe { output.assume_init() })) } else { None })
}
fn check(error: *mut c_void) -> Result<(), CallbackFailure> {
    if error.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
}

/// Original IStatusBarService.disable. The same token is kept by the caller
/// and by the service record through its original death-recipient lifetime.
pub fn disable(service: &SpIBinder, what: i32, token: Option<&SpIBinder>,
    package: Option<&[u16]>) -> Result<(), CallbackFailure> {
    extern "C" {
        fn native_statusbar_service_disable(service: *mut c_void, what: i32,
            token: *mut c_void, package: *const u16, length: usize, present: bool) -> *mut c_void;
    }
    let units = package.unwrap_or(&[]);
    check(unsafe {
        native_statusbar_service_disable(service.as_raw().cast(), what,
            token.map_or(std::ptr::null_mut(), |token| token.as_raw().cast()),
            units.as_ptr(), units.len(), package.is_some())
    })
}

/// Original IStatusBarService.disableForUser. The caller supplies the exact
/// user and same token retained across replace, clearing and Binder death.
pub fn disable_for_user(service: &SpIBinder, what: i32, token: Option<&SpIBinder>,
    package: Option<&[u16]>, user: i32) -> Result<(), native_binder_failure_sdk::BinderTransactionFailure> {
    use binder::binder_impl::FIRST_CALL_TRANSACTION;
    use native_binder_failure_sdk::{self as wire, BinderTransactionFailure};
    let descriptor: Vec<u16> = "com.android.internal.statusbar.IStatusBarService".encode_utf16().collect();
    let reply = wire::transact_with_descriptor(service, &descriptor, FIRST_CALL_TRANSACTION + 4,
        0, true, |mut data| {
            wire::write_int(&mut data, what)?;
            wire::write_strong_binder(&mut data, token)?;
            wire::write_string(&mut data, package)?;
            wire::write_int(&mut data, user)
        })?;
    let parcel = reply.parcel.as_ref().ok_or_else(|| BinderTransactionFailure {
        remote_exception: false,
        failure: CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
            "IStatusBarService.disableForUser has no synchronous reply")),
    })?;
    wire::read_exception(parcel.borrowed_ref())
}
