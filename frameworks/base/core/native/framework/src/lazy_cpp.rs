// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Process-lifetime loading for original C++ bindings used on demand by Framework.

use std::{ffi::{c_void, CStr}, sync::OnceLock};

pub(crate) struct NativeLibrary {
    name: &'static CStr,
    handle: OnceLock<usize>,
}

impl NativeLibrary {
    pub(crate) const fn new(name: &'static CStr) -> Self {
        Self { name, handle: OnceLock::new() }
    }

    pub(crate) fn symbol(&self, name: &CStr) -> *mut c_void {
        let handle = self.handle.get_or_init(|| {
            // Framework retains all such handles for the life of this process.
            let handle = unsafe { libc::dlopen(self.name.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
            if handle.is_null() {
                missing(self.name);
            }
            handle as usize
        });
        let pointer = unsafe { libc::dlsym(*handle as *mut c_void, name.as_ptr()) };
        if pointer.is_null() {
            missing(name);
        }
        pointer
    }
}

#[cold]
#[inline(never)]
fn missing(name: &CStr) -> ! {
    panic!("cannot load required Native library or entry {name:?}");
}

macro_rules! bind {
    ($library:path; $($visibility:vis fn $name:ident($($arg:ident: $kind:ty),* $(,)?) $(-> $result:ty)?;)*) => {
        $(
            $visibility unsafe fn $name($($arg: $kind),*) $(-> $result)? {
                type Entry = unsafe extern "C" fn($($kind),*) $(-> $result)?;
                static ENTRY: std::sync::OnceLock<Entry> = std::sync::OnceLock::new();
                const NAME: &std::ffi::CStr = match std::ffi::CStr::from_bytes_with_nul(
                    concat!(stringify!($name), "\0").as_bytes(),
                ) {
                    Ok(name) => name,
                    Err(_) => panic!("a Native C++ symbol name must have one trailing NUL"),
                };
                let function = ENTRY.get_or_init(|| unsafe {
                    // This declaration supplies the signature of the original C++ entry.
                    std::mem::transmute::<*mut std::ffi::c_void, Entry>($library.symbol(NAME))
                });
                unsafe { function($($arg),*) }
            }
        )*
    };
}

pub(crate) use bind;

// Debug and Process share the same kernel memory query provider.
#[cfg(native_framework_libcore)]
pub(crate) static DEBUG_MEMORY: NativeLibrary = NativeLibrary::new(c"libnative_debug_memory.so");

#[cfg(native_framework_libcore)]
pub(crate) static KEYSTORE: NativeLibrary = NativeLibrary::new(c"libnative_keystore_transport.so");
