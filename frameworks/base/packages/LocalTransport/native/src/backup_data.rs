// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LocalTransport's narrow adapter to androidfw's canonical backup-data stream format.

use binder::ParcelFileDescriptor;
use std::os::raw::{c_int, c_void};
use std::os::unix::io::AsRawFd;
use std::slice;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct KeyValueOperation {
    pub key: String,
    pub value: Option<Vec<u8>>,
}

type ReadCallback = unsafe extern "C" fn(
    context: *mut c_void,
    key: *const u8,
    key_size: usize,
    data: *const u8,
    data_size: usize,
    deleted: bool,
) -> bool;

#[repr(C)]
struct ByteSlice {
    data: *const u8,
    size: usize,
}

#[repr(C)]
struct EntitySlice {
    key: ByteSlice,
    data: ByteSlice,
    deleted: bool,
}

extern "C" {
    fn native_local_transport_read_entities(
        fd: c_int,
        callback: ReadCallback,
        context: *mut c_void,
    ) -> i32;
    fn native_local_transport_write_entities(
        fd: c_int,
        entities: *const EntitySlice,
        entity_count: usize,
    ) -> i32;
}

struct ReadContext {
    operations: Vec<KeyValueOperation>,
    error: Option<String>,
}

unsafe extern "C" fn collect_operation(
    context: *mut c_void,
    key: *const u8,
    key_size: usize,
    data: *const u8,
    data_size: usize,
    deleted: bool,
) -> bool {
    if context.is_null()
        || key.is_null()
        || key_size == 0
        || (!deleted && data.is_null() && data_size != 0)
    {
        return false;
    }
    let context = unsafe { &mut *(context as *mut ReadContext) };
    let key = match std::str::from_utf8(unsafe { slice::from_raw_parts(key, key_size) }) {
        Ok(key) if !key.contains('\0') => key.to_owned(),
        _ => {
            context.error = Some("LocalTransport backup key is not valid UTF-8".to_owned());
            return false;
        }
    };
    let value = if deleted {
        None
    } else if data_size == 0 {
        Some(Vec::new())
    } else {
        Some(unsafe { slice::from_raw_parts(data, data_size) }.to_vec())
    };
    context.operations.push(KeyValueOperation { key, value });
    true
}

pub(crate) fn read_operations(
    input: &ParcelFileDescriptor,
) -> Result<Vec<KeyValueOperation>, String> {
    let mut context = ReadContext {
        operations: Vec::new(),
        error: None,
    };
    let status = unsafe {
        native_local_transport_read_entities(
            input.as_raw_fd(),
            collect_operation,
            &mut context as *mut ReadContext as *mut c_void,
        )
    };
    if let Some(error) = context.error {
        return Err(error);
    }
    if status != 0 {
        return Err(format!(
            "androidfw BackupDataReader failed with status {status}"
        ));
    }
    Ok(context.operations)
}

pub(crate) fn write_entities(
    output: &ParcelFileDescriptor,
    entities: &[KeyValueOperation],
) -> Result<(), String> {
    let slices = entities
        .iter()
        .map(|entity| EntitySlice {
            key: ByteSlice {
                data: entity.key.as_ptr(),
                size: entity.key.len(),
            },
            data: ByteSlice {
                data: entity
                    .value
                    .as_ref()
                    .map_or(std::ptr::null(), |data| data.as_ptr()),
                size: entity.value.as_ref().map_or(0, Vec::len),
            },
            deleted: entity.value.is_none(),
        })
        .collect::<Vec<_>>();
    let status = unsafe {
        native_local_transport_write_entities(output.as_raw_fd(), slices.as_ptr(), slices.len())
    };
    if status == 0 {
        Ok(())
    } else {
        Err(format!(
            "androidfw BackupDataWriter failed with status {status}"
        ))
    }
}
