// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! MessageDigest API-only reader; provider, SPI and EVP state are never statically linked here.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, marker::PhantomData, rc::Rc};

/// Same original MessageDigest object and borrowed monitor, kept alive by the owner reference.
#[derive(Clone)]
pub struct MessageDigest { object: Reference, monitor: *mut c_void }
unsafe impl Send for MessageDigest {}
unsafe impl Sync for MessageDigest {}
/// Same original SecureRandom object; generator state/SPI remain in CoreOj/Conscrypt.
#[derive(Clone)]
pub struct SecureRandom { _object: native_application_abi::SharedReference }
impl SecureRandom {
    /// Original new SecureRandom(), not eager seeding or an APP random implementation.
    pub fn new() -> Result<Self, CallbackFailure> {
        extern "C" { fn native_secure_random_sdk_new(output: *mut native_application_abi::SharedReference) -> *mut c_void; }
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe { native_secure_random_sdk_new(output.as_mut_ptr()) };
        if failure.is_null() { Ok(Self { _object: unsafe { output.assume_init() } }) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Inherited Random.nextInt invokes this same SecureRandom's original
    /// protected next(bits), not JavaRandom's unrelated per-instance seed.
    pub fn next_int(&self, bound: i32) -> Result<i32, CallbackFailure> {
        extern "C" { fn native_secure_random_sdk_next_int(receiver: *const Reference,
            bound: i32, output: *mut i32) -> *mut c_void; }
        let mut output = 0;
        let failure = unsafe { native_secure_random_sdk_next_int(self._object.as_reference(), bound, &mut output) };
        if failure.is_null() { Ok(output) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
}
extern "C" {
    fn native_message_digest_sdk_new(algorithm: *const u16, length: usize, present: bool,
        output: *mut Reference, monitor: *mut *mut c_void) -> *mut c_void;
    fn native_message_digest_sdk_digest(owner: *const c_void, input: *const u8, length: usize,
        present: bool, output: *mut c_void, receive: unsafe extern "C" fn(*mut c_void, *const u8, usize)) -> *mut c_void;
    fn native_monitor_enter(monitor: *mut c_void);
    fn native_monitor_exit(monitor: *mut c_void) -> i32;
}
impl MessageDigest {
    /// Original getInstance(String) through CoreOj Security and the actual provider.
    pub fn get_instance(algorithm: Option<&[u16]>) -> Result<Self, CallbackFailure> {
        let mut object = std::mem::MaybeUninit::uninit();
        let mut monitor = std::ptr::null_mut();
        let failure = unsafe { native_message_digest_sdk_new(algorithm.map_or(std::ptr::null(), <[u16]>::as_ptr),
            algorithm.map_or(0, <[u16]>::len), algorithm.is_some(), object.as_mut_ptr(), &mut monitor) };
        if failure.is_null() { Ok(Self { object: unsafe { object.assume_init() }, monitor }) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Original caller synchronized(digest) over this SAME object's monitor.
    pub fn synchronized<T>(&self, operation: impl FnOnce() -> T) -> T {
        struct Guard<'a> { digest: &'a MessageDigest, _thread: PhantomData<Rc<()>> }
        impl Drop for Guard<'_> {
            fn drop(&mut self) { assert_eq!(unsafe { native_monitor_exit(self.digest.monitor) }, 0); }
        }
        unsafe { native_monitor_enter(self.monitor); }
        let _guard = Guard { digest: self, _thread: PhantomData };
        operation()
    }
    /// Original digest(byte[]); result allocation and final/reset remain in Conscrypt.
    pub fn digest(&self, input: Option<&[u8]>) -> Result<Vec<u8>, CallbackFailure> {
        // API: M:java.security.MessageDigest#digest(byte[])
        unsafe extern "C" fn receive(output: *mut c_void, bytes: *const u8, length: usize) {
            let output = &mut *output.cast::<Result<Vec<u8>, CallbackFailure>>();
            let mut value = Vec::new();
            *output = match value.try_reserve_exact(length) {
                Ok(()) => { value.extend_from_slice(std::slice::from_raw_parts(bytes, length)); Ok(value) },
                Err(_) => Err(native_throwable_sdk::out_of_memory_failure()),
            };
        }
        let mut output = Ok(Vec::new());
        let failure = unsafe { native_message_digest_sdk_digest(self.object.as_ptr(),
            input.map_or(std::ptr::null(), <[u8]>::as_ptr), input.map_or(0, <[u8]>::len), input.is_some(),
            (&mut output as *mut Result<Vec<u8>, CallbackFailure>).cast(), receive) };
        if failure.is_null() { output }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
}
