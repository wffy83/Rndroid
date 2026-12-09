// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Field projection for CommandQueue's original MSG_SYSTEM_BAR_CHANGED SomeArgs.
use crate::arrays::{AppearanceRegions, Letterboxes};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_some_args_sdk::SomeArgs;
use native_java_lang_string_sdk::Utf16String;
use std::ffi::c_void;
#[path = "attributes_abi.rs"] mod abi;

/// Original callback arguments. Arrays retain their actual mutable allocation.
pub struct SystemBarAttributes<'a> {
    /// Display ID.
    pub display: i32,
    /// Appearance bits.
    pub appearance: i32,
    /// Nullable appearance-region array.
    pub regions: Option<&'a AppearanceRegions>,
    /// IME navbar-colour ownership.
    pub ime_color: bool,
    /// Bar behavior.
    pub behavior: i32,
    /// Requested visible inset types.
    pub requested: i32,
    /// Nullable package contents.
    pub package: Option<&'a [u16]>,
    /// Nullable letterbox-details array.
    pub letterboxes: Option<&'a Letterboxes>,
}
extern "C" {
    fn native_statusbar_attributes_args(value: *const Reference, input: *const abi::FieldsView,
        context: *mut c_void, receive: Option<unsafe extern "C" fn(*mut c_void, *const abi::FieldsView) -> *mut c_void>) -> *mut c_void;
}
/// Writes the original argi1..argi5, arg1/arg3/arg4 positions on the actual SomeArgs.
pub fn write(args: &SomeArgs, value: &SystemBarAttributes<'_>) -> Result<(), CallbackFailure> {
    let input = abi::FieldsView { display: value.display, appearance: value.appearance,
        regions: value.regions.map_or(std::ptr::null(), |value| value.reference()), ime_color: value.ime_color,
        behavior: value.behavior, requested: value.requested,
        package: value.package.map_or(std::ptr::null(), <[u16]>::as_ptr),
        package_length: value.package.map_or(0, <[u16]>::len), package_present: value.package.is_some(), package_owner: std::ptr::null(),
        letterboxes: value.letterboxes.map_or(std::ptr::null(), |value| value.reference()) };
    check(unsafe { native_statusbar_attributes_args(args.as_reference(), &input, std::ptr::null_mut(), None) })
}
/// Owned field loan; mutable arrays and the immutable package retain their
/// actual Frame allocations through the later callback outside the SDK boundary.
pub struct Attributes {
    display: i32, appearance: i32, regions: Option<AppearanceRegions>, ime_color: bool,
    behavior: i32, requested: i32, package: Option<Utf16String>, letterboxes: Option<Letterboxes>,
}
impl Attributes {
    /// Borrows the original ordered callback values while this loan is live.
    pub fn as_borrowed(&self) -> SystemBarAttributes<'_> {
        SystemBarAttributes { display: self.display, appearance: self.appearance,
            regions: self.regions.as_ref(), ime_color: self.ime_color, behavior: self.behavior,
            requested: self.requested, package: self.package.as_ref().map(Utf16String::units),
            letterboxes: self.letterboxes.as_ref() }
    }
}
/// Reads fields at each original callback point. The actual callback runs after
/// RETURN, so neither a Frame storage loan nor an extern-C frame spans user code.
pub fn read(args: &SomeArgs) -> Result<Attributes, CallbackFailure> {
    // API: F:com.android.internal.os.SomeArgs#arg1, F:com.android.internal.os.SomeArgs#arg3, F:com.android.internal.os.SomeArgs#arg4
    unsafe extern "C" fn receive(context: *mut c_void, value: *const abi::FieldsView) -> *mut c_void {
        let value = &*value;
        let regions = value.regions.as_ref().map(|value| AppearanceRegions::from_owned_reference(value.clone()));
        let letterboxes = value.letterboxes.as_ref().map(|value| Letterboxes::from_owned_reference(value.clone()));
        let package = value.package_owner.as_ref().map(|owner|
            Utf16String::from_owned_parts(owner.clone(), value.package, value.package_length));
        *context.cast::<Option<Attributes>>() = Some(Attributes { display: value.display,
            appearance: value.appearance, regions, ime_color: value.ime_color,
            behavior: value.behavior, requested: value.requested, package, letterboxes });
        std::ptr::null_mut()
    }
    let mut output = None;
    check(unsafe { native_statusbar_attributes_args(args.as_reference(), std::ptr::null(),
        (&mut output as *mut Option<Attributes>).cast(), Some(receive)) })?;
    Ok(output.expect("synchronous original SomeArgs field loan"))
}
fn check(error: *mut c_void) -> Result<(), CallbackFailure> {
    if error.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
}
