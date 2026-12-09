// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The one process-wide `BpfMap.sFdCache`, linked exactly once into the APEX-owned C++ DSO.
//! Cache entries hold their original adopted FD until process teardown; BpfMap.close() is a no-op.

use native_monitor_client::Monitor;
use once_cell::sync::Lazy;
use std::collections::HashMap;
use std::ffi::{c_char, CString};
use std::sync::RwLock;

const EINVAL: i32 = 22;
const EFAULT: i32 = 14;

extern "C" {
    fn native_bpf_map_sys_fd_get(
        path: *const c_char,
        mode: i32,
        key_size: i32,
        value_size: i32,
        output: *mut i32,
        failed_operation: *mut i32,
    ) -> i32;
}

struct Cache {
    // Original synchronized(BpfMap.class) covers the miss recheck and native open/validation.
    class_monitor: Monitor,
    // ConcurrentHashMap allows an unlocked-with-respect-to-class-monitor successful fast read.
    entries: RwLock<HashMap<(String, i32), i32>>,
}
static CACHE: Lazy<Cache> = Lazy::new(|| Cache {
    class_monitor: Monitor::new(),
    entries: RwLock::new(HashMap::new()),
});

fn cached(path: &str, mode: i32) -> Option<i32> {
    CACHE
        .entries
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&(path.to_owned(), mode))
        .copied()
}

/// Original cachedBpfFdGet(path, mode, keySize, valueSize). `output` receives the same FD on
/// every cache hit; key/value sizes are checked only on a miss, exactly as the Java class does.
/// A newly opened FD is retained by this process-global table and closed by process teardown.
/// # Safety
/// `path` is readable for `length` UTF-8 bytes, and `output` points to writable i32 storage.
/// `failed_operation` points to writable i32 storage (0=open, 1=key size, 2=value size).
/// All remain live until this synchronous call returns. A zero length path is allowed.
#[no_mangle]
pub unsafe extern "C" fn native_bpf_map_cached_fd_get(
    path: *const u8,
    length: usize,
    mode: i32,
    key_size: i32,
    value_size: i32,
    output: *mut i32,
    failed_operation: *mut i32,
) -> i32 {
    if output.is_null() || failed_operation.is_null() || (length != 0 && path.is_null()) {
        return EFAULT;
    }
    *failed_operation = 0;
    let bytes = if length == 0 {
        &[][..]
    } else {
        std::slice::from_raw_parts(path, length)
    };
    let Ok(path) = std::str::from_utf8(bytes) else {
        return EINVAL;
    };
    if let Some(fd) = cached(path, mode) {
        *output = fd;
        return 0;
    }
    let _monitor = CACHE.class_monitor.enter();
    if let Some(fd) = cached(path, mode) {
        *output = fd;
        return 0;
    }
    let Ok(c_path) = CString::new(path) else {
        return EINVAL;
    };
    let mut fd = -1;
    let result = native_bpf_map_sys_fd_get(
        c_path.as_ptr(),
        mode,
        key_size,
        value_size,
        &mut fd,
        failed_operation,
    );
    if result != 0 {
        return result;
    }
    // The original ParcelFileDescriptor.adoptFd is inserted only after successful validation.
    CACHE
        .entries
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert((path.to_owned(), mode), fd);
    *output = fd;
    0
}
