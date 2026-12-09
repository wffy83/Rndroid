// Copyright (C) 2016 and later Unicode, Inc.
// License & terms of use: http://www.unicode.org/copyright.html
//! The original ICU TimeZone class monitor and default cache, in its one I18n owner.
//! Factory and clear operations borrow this same state; no ICU global default is substituted.
use native_icu_time_zone_abi::Reference;
use parking_lot::{Mutex, ReentrantMutex};

/// One original frozen TimeZone reference owned by this class's default cache or factory.
pub struct Owned(
    /// Original concrete TimeZone object and its resident ownership/operation callbacks.
    pub Reference,
);
// Concrete owner operations retain/release thread-safe references. Frozen
// objects are shared; mutable inputs are cloned before publication.
unsafe impl Send for Owned {}
/// Original reentrant ICU TimeZone class monitor, acquired after the libcore class monitor.
pub static CLASS_MONITOR: ReentrantMutex<()> = ReentrantMutex::new(());
/// Original nullable default reference, never a separately copied factory/consumer cache.
pub static DEFAULT_ZONE: Mutex<Option<Owned>> = Mutex::new(None);
impl Drop for Owned {
    fn drop(&mut self) {
        unsafe {
            ((*self.0.operations).release)(self.0.object);
        }
    }
}
/// Publishes the original cloned/frozen reference, or clears the same cache on null.
/// # Safety
/// Non-null zone borrows a live original Reference and resident operation callbacks for
/// this call. The original callbacks uphold their concurrent immutable/frozen contracts.
#[no_mangle]
pub unsafe extern "C" fn native_icu_timezone_set_default(zone: *const Reference) -> i32 {
    let _class = CLASS_MONITOR.lock();
    let value = if zone.is_null() {
        None
    } else {
        let mut reference = *zone;
        let operations = &*reference.operations;
        if (operations.is_frozen)(reference.object) {
            (operations.retain)(reference.object);
        } else {
            reference.object = (operations.clone_thawed)(reference.object);
            if reference.object.is_null() { return 1; }
            (operations.freeze)(reference.object);
        }
        Some(Owned(reference))
    };
    // Neither cloning nor concrete release runs under the snapshot's short lock.
    let old = std::mem::replace(&mut *DEFAULT_ZONE.lock(), value);
    drop(old);
    0
}
/// Retains the original cached reference under its short snapshot lock, or returns null.
/// # Safety
/// The caller adopts one owned original reference when object is non-null, and releases it
/// through its resident original operations. A null snapshot owns no reference.
#[no_mangle]
pub unsafe extern "C" fn native_icu_timezone_default_cached() -> Reference {
    let value = DEFAULT_ZONE.lock();
    match value.as_ref() {
        Some(value) => {
            ((*value.0.operations).retain)(value.0.object);
            value.0
        }
        None => Reference {
            object: std::ptr::null(),
            operations: std::ptr::null(),
        },
    }
}
