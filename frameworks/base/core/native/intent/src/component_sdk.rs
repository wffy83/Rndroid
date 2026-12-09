// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure public ComponentName.unflattenFromString constructor projection.
#![deny(missing_docs)]
#[allow(missing_docs)]
mod component_cold_client;
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
type TextReceiver = unsafe extern "C" fn(*mut c_void, *const u16, usize) -> *mut c_void;
extern "C" {
    fn native_component_name_sdk_new(
        package: *const u16,
        package_length: usize,
        package_present: bool,
        class: *const u16,
        class_length: usize,
        class_present: bool,
        output: *mut Reference,
    ) -> *mut c_void;
    fn native_component_name_sdk_unflatten(
        input: *const u16,
        length: usize,
        present: bool,
        output: *mut Reference,
        found: *mut bool,
    ) -> *mut c_void;
    fn native_component_name_sdk_package_name(
        reference: *const Reference,
        context: *mut c_void,
        receive: TextReceiver,
    ) -> *mut c_void;
    fn native_component_name_sdk_class_name(
        reference: *const Reference,
        context: *mut c_void,
        receive: TextReceiver,
    ) -> *mut c_void;
    fn native_component_name_sdk_flatten(
        reference: *const Reference,
        context: *mut c_void,
        receive: TextReceiver,
    ) -> *mut c_void;
    fn native_component_name_sdk_flatten_short(
        reference: *const Reference,
        context: *mut c_void,
        receive: TextReceiver,
    ) -> *mut c_void;
    fn native_component_name_sdk_to_string(
        reference: *const Reference,
        context: *mut c_void,
        receive: TextReceiver,
    ) -> *mut c_void;
    fn native_component_name_sdk_hash_code(
        reference: *const Reference,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_component_name_sdk_equals(
        reference: *const Reference,
        other: *const Reference,
        output: *mut bool,
    ) -> *mut c_void;
}
/// Same immutable ComponentName, owned by Framework rather than parsed in an APP.
#[derive(Clone)]
pub struct ComponentName(SharedReference);
impl ComponentName {
    /// Original package-then-class UTF-16 String comparison, including null's NPE.
    pub fn compare_to(&self, other: Option<&Self>) -> Result<i32, CallbackFailure> {
        extern "C" {
            fn native_component_name_sdk_compare_to(
                reference: *const Reference,
                other: *const Reference,
                output: *mut i32,
            ) -> *mut c_void;
        }
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe {
            native_component_name_sdk_compare_to(
                self.as_reference(),
                other.map_or(std::ptr::null(), |value| {
                    value.as_reference() as *const Reference
                }),
                output.as_mut_ptr(),
            )
        };
        if failure.is_null() {
            Ok(unsafe { output.assume_init() })
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }
    /// Original two-String constructor, without unflatten's relative-name expansion.
    pub fn new(package: Option<&[u16]>, class: Option<&[u16]>) -> Result<Self, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let cause = unsafe {
            native_component_name_sdk_new(
                package.map_or(std::ptr::null(), <[u16]>::as_ptr),
                package.map_or(0, <[u16]>::len),
                package.is_some(),
                class.map_or(std::ptr::null(), <[u16]>::as_ptr),
                class.map_or(0, <[u16]>::len),
                class.is_some(),
                output.as_mut_ptr(),
            )
        };
        if cause.is_null() {
            Ok(unsafe { Self::from_owned_reference(output.assume_init()) })
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(cause) })
        }
    }
    /// Adopt this original ComponentName owner's same retained allocation.
    /// # Safety
    /// value comes from the paired ComponentName/Intent API and carries this
    /// concrete immutable Native type. No foreign reference may be relabelled.
    pub unsafe fn from_owned_reference(value: Reference) -> Self { Self(SharedReference::from_owned(value)) }
    /// Retain the same concrete ComponentName under an already proven typed loan.
    /// # Safety
    /// The caller proves the actual Native type and keeps value live throughout.
    pub unsafe fn from_borrowed_reference(value: &Reference) -> Self { Self::from_owned_reference(value.clone()) }
    /// Original null throws; absent slash or trailing slash returns null.
    pub fn unflatten(input: Option<&[u16]>) -> Result<Option<Self>, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let mut found = false;
        let failure = unsafe {
            native_component_name_sdk_unflatten(
                input.map_or(std::ptr::null(), <[u16]>::as_ptr),
                input.map_or(0, <[u16]>::len),
                input.is_some(),
                output.as_mut_ptr(),
                &mut found,
            )
        };
        if !failure.is_null() {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        } else {
            Ok(if found {
                Some(unsafe { Self::from_owned_reference(output.assume_init()) })
            } else {
                None
            })
        }
    }
    /// Original allocating-object reference, retained by clones.
    pub fn as_reference(&self) -> &Reference {
        self.0.as_reference()
    }
    /// Original ComponentName.hashCode on the SAME retained object.
    pub fn hash_code(&self) -> Result<i32, CallbackFailure> {
        let mut value = 0;
        let failure =
            unsafe { native_component_name_sdk_hash_code(self.as_reference(), &mut value) };
        if failure.is_null() {
            Ok(value)
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }
    /// Original equality between the actual Native ComponentName values, including null.
    pub fn equals(&self, other: Option<&Self>) -> Result<bool, CallbackFailure> {
        let mut value = false;
        let failure = unsafe {
            native_component_name_sdk_equals(
                self.as_reference(),
                other.map_or(std::ptr::null(), |other| other.as_reference() as *const Reference),
                &mut value,
            )
        };
        if failure.is_null() {
            Ok(value)
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }
    /// Original getPackageName String units from the same retained object.
    pub fn package_name(&self) -> Result<Vec<u16>, CallbackFailure> {
        self.text(native_component_name_sdk_package_name)
    }
    /// Original getClassName String units, without repeating unflatten parsing.
    pub fn class_name(&self) -> Result<Vec<u16>, CallbackFailure> {
        self.text(native_component_name_sdk_class_name)
    }
    /// Original persistent package/class String, without APP-side formatting.
    pub fn flatten_to_string(&self) -> Result<Vec<u16>, CallbackFailure> {
        self.text(native_component_name_sdk_flatten)
    }
    /// Same original ComponentName's abbreviated package/class String.
    pub fn flatten_to_short_string(&self) -> Result<Vec<u16>, CallbackFailure> {
        self.text(native_component_name_sdk_flatten_short)
    }
    /// Original Java toString text of this same immutable ComponentName.
    pub fn diagnostic_text(&self) -> Result<Vec<u16>, CallbackFailure> {
        self.text(native_component_name_sdk_to_string)
    }
    fn text(
        &self,
        read: unsafe extern "C" fn(*const Reference, *mut c_void, TextReceiver) -> *mut c_void,
    ) -> Result<Vec<u16>, CallbackFailure> {
        let mut value = Vec::new();
        let cause = unsafe {
            read(
                self.as_reference(),
                (&mut value as *mut Vec<u16>).cast(),
                receive_text,
            )
        };
        if cause.is_null() {
            Ok(value)
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(cause) })
        }
    }
}
// API: M:android.content.ComponentName#getPackageName()
unsafe extern "C" fn receive_text(
    context: *mut c_void,
    text: *const u16,
    length: usize,
) -> *mut c_void {
    let output = &mut *context.cast::<Vec<u16>>();
    if output.try_reserve_exact(length).is_err() {
        return native_throwable_sdk::out_of_memory_failure().into_owned_handle();
    }
    if length != 0 {
        output.extend_from_slice(std::slice::from_raw_parts(text, length));
    }
    std::ptr::null_mut()
}

// Canonical typed entity transport; all aliases retain the same immutable Fields.
// No class row, identity-hash state, or per-entry wrapper is produced here.
unsafe impl native_array_map_sdk::MapData for ComponentName {
    fn with_input<R>(&self, receive: impl FnOnce(&native_array_map_sdk::data::Input<'_>)
        -> Result<R, CallbackFailure>) -> Result<R, CallbackFailure> {
        receive(&unsafe { native_array_map_sdk::data::Input::resident(
            self.as_reference(), std::ptr::null(), 0, 0) })
    }
    unsafe fn from_borrowed(value: &native_array_map_sdk::data::Borrowed<'_>)
        -> Result<Self, CallbackFailure> {
        Ok(Self::from_borrowed_reference(value.reference()
            .expect("typed ComponentName resident carrier")))
    }
}
// API: M:java.lang.Object#hashCode()
unsafe extern "C" fn map_hash(value: *const native_array_map_sdk::data::Borrowed<'_>,
    output: *mut i32) -> *mut c_void {
    native_component_name_sdk_hash_code((*value).reference()
        .expect("typed ComponentName resident key"), output)
}
// API: M:java.lang.Object#equals(Object)
unsafe extern "C" fn map_equals(value: *const native_array_map_sdk::data::Borrowed<'_>,
    other: *const native_array_map_sdk::data::Borrowed<'_>, instance_shortcut: bool,
    output: *mut bool) -> *mut c_void {
    let receiver = (*value).reference().expect("typed ComponentName resident receiver");
    let other = other.as_ref().map(|value|
        value.reference().expect("typed ComponentName resident argument"));
    // Collections' instance shortcut uses this actual immutable Fields allocation.
    // ArrayMap lookup requests false and still invokes original receiver equality.
    if instance_shortcut && other.is_some_and(|other| receiver.as_ptr() == other.as_ptr()) {
        output.write(true);
        return std::ptr::null_mut();
    }
    native_component_name_sdk_equals(receiver, other.map_or(std::ptr::null(), |value| value), output)
}
static COMPONENT_KEYS: native_array_map_sdk::data::KeyOps = unsafe {
    native_array_map_sdk::data::KeyOps::new(map_hash, map_equals)
};
unsafe impl native_array_map_sdk::MapKey for ComponentName {
    fn key_plan() -> native_array_map_sdk::data::KeyPlan {
        native_array_map_sdk::data::KeyPlan::Native(&COMPONENT_KEYS)
    }
}
unsafe impl native_array_map_sdk::MapCompare for ComponentName {
    fn equals_plan() -> native_array_map_sdk::data::EqualsPlan {
        native_array_map_sdk::data::EqualsPlan::Native(map_equals)
    }
}
unsafe impl native_array_map_sdk::MapHash for ComponentName {
    fn hash_plan() -> native_array_map_sdk::data::HashPlan {
        native_array_map_sdk::data::HashPlan::Native(map_hash)
    }
}
