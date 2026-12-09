// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless Settings scalar SDK over the original retained resolver/provider owner.
use native_application_abi::SharedReference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
const SYSTEM_USER_ID: i32 = 0;

#[repr(C)]
#[derive(Clone)]
/// Existing scalar Settings function table; every call uses the same retained provider holder.
pub struct NativeSettingsIntClient {
    /// Original Settings reader lease.
    pub reference: SharedReference,
    /// Integer lookup in the selected existing Settings namespace.
    pub get: unsafe extern "C" fn(
        *const c_void,
        u8,
        *const u8,
        usize,
        i32,
        i32,
        *mut i32,
    ) -> *mut c_void,
    /// Global float lookup, retaining the original provider failure.
    pub get_float: unsafe extern "C" fn(*const c_void, *const u8, usize, f32, *mut f32) -> *mut c_void,
    /// Secure integer write through the existing holder.
    pub put_secure_int: unsafe extern "C" fn(
        *const c_void, *const u8, usize, i32, i32, *mut bool,
    ) -> *mut c_void,
    /// Global string write through the existing holder.
    pub put_global_string: unsafe extern "C" fn(
        *const c_void, *const u8, usize, *const u8, usize, *mut bool,
    ) -> *mut c_void,
    /// Nullable Settings string read through the existing holder.
    pub get_string: unsafe extern "C" fn(
        *const c_void,
        u8,
        *const u8,
        usize,
        i32,
        unsafe extern "C" fn(*mut c_void, bool, *const u8, usize),
        *mut c_void,
    ) -> *mut c_void,
    /// Nullable Secure string write through the existing holder.
    pub put_secure_string: unsafe extern "C" fn(
        *const c_void, *const u8, usize, bool, *const u8, usize, i32, *mut bool,
    ) -> *mut c_void,
}


impl NativeSettingsIntClient {
    fn read(
        &self,
        table: u8,
        name: &str,
        fallback: i32,
        user: i32,
    ) -> Result<i32, CallbackFailure> {
        let mut value = 0;
        let error = unsafe {
            (self.get)(
                self.reference.as_ptr(),
                table,
                name.as_ptr(),
                name.len(),
                fallback,
                user,
                &mut value,
            )
        };
        if error.is_null() {
            Ok(value)
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(error) })
        }
    }
    /// Original Settings.System integer read for the selected user.
    pub fn system_for_user(
        &self,
        name: &str,
        fallback: i32,
        user: i32,
    ) -> Result<i32, CallbackFailure> {
        self.read(0, name, fallback, user)
    }
    /// Original Settings.Secure integer read for the selected user.
    pub fn secure_for_user(
        &self,
        name: &str,
        fallback: i32,
        user: i32,
    ) -> Result<i32, CallbackFailure> {
        self.read(1, name, fallback, user)
    }
    /// Settings.Secure.putIntForUser through this resolver's existing secure provider holder.
    /// A false write result remains distinct from an uncaught original provider failure.
    pub fn secure_put_int_for_user(&self, name: &str, value: i32, user: i32)
        -> Result<bool, CallbackFailure> {
        let mut written = false;
        let failure = unsafe {
            (self.put_secure_int)(self.reference.as_ptr(), name.as_ptr(), name.len(),
                value, user, &mut written)
        };
        if failure.is_null() { Ok(written) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Settings.Secure.putStringForUser through this resolver's original Secure holder.
    /// `None` is Bundle's null String, distinct from `Some("")`; only the provider's
    /// RemoteException branch returns false, without clearing the caller's Binder identity.
    pub fn secure_put_string_for_user(&self, name: &str, value: Option<&str>, user: i32)
        -> Result<bool, CallbackFailure> {
        let mut written = false;
        let (present, pointer, length) = match value {
            Some(value) => (true, value.as_ptr(), value.len()),
            None => (false, std::ptr::null(), 0),
        };
        let failure = unsafe {
            (self.put_secure_string)(self.reference.as_ptr(), name.as_ptr(), name.len(),
                present, pointer, length, user, &mut written)
        };
        if failure.is_null() { Ok(written) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Current admitted resolver belongs to the system Context (user 0), as before.
    pub fn global(&self, name: &str, fallback: i32) -> Result<i32, CallbackFailure> {
        self.read(2, name, fallback, SYSTEM_USER_ID)
    }

    /// Settings.Global.putString for the admitted non-null values on this same resolver.
    pub fn global_put_string(&self, name: &str, value: &str) -> Result<bool, CallbackFailure> {
        let mut written = false;
        let failure = unsafe {
            (self.put_global_string)(self.reference.as_ptr(), name.as_ptr(), name.len(),
                value.as_ptr(), value.len(), &mut written)
        };
        if failure.is_null() { Ok(written) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Settings.Global.putInt preserves Integer.toString before the same putString call.
    pub fn global_put_int(&self, name: &str, value: i32) -> Result<bool, CallbackFailure> {
        self.global_put_string(name, &value.to_string())
    }

    /// Settings.Global.getFloat(ContentResolver, name, default), using this same resolver.
    pub fn global_float(&self, name: &str, fallback: f32) -> Result<f32, CallbackFailure> {
        let mut value = 0.0;
        let error = unsafe {
            (self.get_float)(self.reference.as_ptr(), name.as_ptr(), name.len(), fallback, &mut value)
        };
        if error.is_null() {
            Ok(value)
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(error) })
        }
    }

    /// Settings.Global.getString(ContentResolver, name), preserving null versus empty String.
    pub fn global_string(&self, name: &str) -> Result<Option<String>, CallbackFailure> {
        self.read_string(2, name, SYSTEM_USER_ID)
    }

    /// Settings.Secure.getStringForUser over this same resolver and provider holder.
    /// Transfers the original provider failure without reducing it to an error string.
    pub fn secure_string_for_user(&self, name: &str, user: i32)
        -> Result<Option<String>, CallbackFailure> {
        self.read_string(1, name, user)
    }

    fn read_string(&self, table: u8, name: &str, user: i32)
        -> Result<Option<String>, CallbackFailure> {
        // API: M:android.provider.Settings.Global#getString(android.content.ContentResolver,String)
        unsafe extern "C" fn receive(
            output: *mut c_void,
            present: bool,
            data: *const u8,
            length: usize,
        ) {
            let value = if !present {
                None
            } else if length == 0 {
                Some(String::new())
            } else {
                Some(std::str::from_utf8_unchecked(std::slice::from_raw_parts(data, length)).to_owned())
            };
            *output.cast::<Option<Option<String>>>() = Some(value);
        }
        let mut value: Option<Option<String>> = None;
        let error = unsafe {
            (self.get_string)(self.reference.as_ptr(), table, name.as_ptr(), name.len(), user, receive,
                (&mut value as *mut Option<Option<String>>).cast())
        };
        if error.is_null() {
            Ok(value.expect("paired Settings string callback"))
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(error) })
        }
    }
}
