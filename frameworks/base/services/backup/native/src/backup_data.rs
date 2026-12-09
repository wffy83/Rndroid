// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Safe Rust adapters to AOSP `androidfw::BackupDataReader` and `BackupDataWriter`.

use binder::ParcelFileDescriptor;
use std::os::raw::{c_int, c_void};
use std::os::unix::io::AsRawFd;
use std::ptr;
use std::slice;
use std::sync::Mutex;

use crate::native_backup::metadata::{BackupDataEntity, BackupDataEntitySource, BackupSignatureDigest};

type EntityCallback = unsafe extern "C" fn(
    context: *mut c_void,
    key: *const u8,
    key_size: usize,
    data: *const u8,
    data_size: usize,
) -> bool;

type ProtectedKeyCallback =
    unsafe extern "C" fn(context: *mut c_void, key: *const u8, key_size: u32) -> i32;

#[repr(C)]
struct ByteSlice {
    data: *const u8,
    size: usize,
}

extern "C" {
    fn native_backup_data_writer_create(fd: i32, writer_out: *mut *mut c_void) -> i32;
    fn native_backup_data_writer_write_header(
        writer: *mut c_void,
        key: *const u8,
        key_size: u32,
        data_size: i32,
    ) -> i32;
    fn native_backup_data_writer_write_data(
        writer: *mut c_void,
        data: *const u8,
        data_size: u32,
    ) -> i32;
    fn native_backup_data_writer_finish(writer: *mut c_void) -> i32;
    fn native_backup_data_writer_destroy(writer: *mut c_void);

    fn native_backup_validate_key_value_stage(
        fd: i32,
        reject_protected_keys: i32,
        callback: ProtectedKeyCallback,
        context: *mut c_void,
    ) -> i32;

    fn native_backup_read_entities(
        fd: c_int,
        callback: EntityCallback,
        context: *mut c_void,
    ) -> i32;

    fn native_backup_sha256(data: *const u8, data_size: usize, output: *mut u8) -> i32;

    fn native_backup_filter_restore_entities(
        input_fd: c_int,
        output_fd: c_int,
        excluded_keys: *const ByteSlice,
        excluded_key_count: usize,
        widget_callback: EntityCallback,
        widget_context: *mut c_void,
    ) -> i32;
}

/// Structured RAII owner for API-34's `androidfw::BackupDataWriter`.
///
/// The passed PFD is exclusively owned for the writer's lifetime. The C++ owner duplicates it with
/// `F_DUPFD_CLOEXEC`; both descriptors intentionally share one open-file-description offset.
pub struct AndroidfwBackupDataWriter {
    output: Option<ParcelFileDescriptor>,
    native: *mut c_void,
    remaining_entity_bytes: Option<u32>,
    error: Option<String>,
}

impl AndroidfwBackupDataWriter {
    /// Takes ownership of `output`; the C++ writer duplicates it and shares its open-file-description offset.
    pub fn new(output: ParcelFileDescriptor) -> Result<Self, String> {
        let mut native: *mut c_void = ptr::null_mut();
        let status = unsafe {
            native_backup_data_writer_create(output.as_raw_fd(), &mut native as *mut *mut c_void)
        };
        if status != 0 || native.is_null() {
            return Err(format!(
                "androidfw BackupDataWriter creation failed with status {status}"
            ));
        }
        Ok(Self {
            output: Some(output),
            native,
            remaining_entity_bytes: None,
            error: None,
        })
    }

    /// Writes a header from canonical JNI modified UTF-8 bytes.
    ///
    /// `data_size == -1` is the API-34 deletion marker. The C++ owner validates the explicit key
    /// bytes, including C0 80 for U+0000 and three-byte surrogate code units.
    pub fn write_entity_header_mutf8(&mut self, key: &[u8], data_size: i32) -> Result<(), String> {
        self.ensure_usable()?;
        if self.remaining_entity_bytes.is_some() {
            return self.poison("Previous backup entity data is incomplete".to_owned());
        }
        let key_size = match u32::try_from(key.len()) {
            Ok(size) => size,
            Err(_) => {
                return self.poison("Backup data entity key exceeds uint32 length".to_owned())
            }
        };
        if key_size > i32::MAX as u32 {
            return self.poison("Backup data entity key exceeds API-34 int32 length".to_owned());
        }
        if data_size < -1 {
            return self.poison("Backup data entity size must be non-negative or -1".to_owned());
        }
        let status = unsafe {
            native_backup_data_writer_write_header(self.native, key.as_ptr(), key_size, data_size)
        };
        self.check_status("write entity header", status)?;
        self.remaining_entity_bytes = if data_size > 0 {
            Some(data_size as u32)
        } else {
            None
        };
        Ok(())
    }

    /// Convenience entry point for Rust strings; the canonical writer input remains MUTF-8 bytes.
    pub fn write_entity_header(&mut self, key: &str, data_size: i32) -> Result<(), String> {
        let encoded_key = encode_modified_utf8(key);
        self.write_entity_header_mutf8(&encoded_key, data_size)
    }

    /// Writes a chunk of the current entity's declared data.
    pub fn write_entity_data(&mut self, data: &[u8]) -> Result<(), String> {
        self.ensure_usable()?;
        let remaining = match self.remaining_entity_bytes {
            Some(remaining) => remaining,
            None => return self.poison("No backup data entity is awaiting data".to_owned()),
        };
        let data_size = match u32::try_from(data.len()) {
            Ok(size) => size,
            Err(_) => return self.poison("Backup data chunk exceeds uint32 length".to_owned()),
        };
        if data_size > remaining {
            return self.poison(format!(
                "Backup data entity exceeds its declared size by {} bytes",
                data_size - remaining
            ));
        }
        let status =
            unsafe { native_backup_data_writer_write_data(self.native, data.as_ptr(), data_size) };
        self.check_status("write entity data", status)?;
        let next_remaining = remaining - data_size;
        self.remaining_entity_bytes = if next_remaining == 0 {
            None
        } else {
            Some(next_remaining)
        };
        Ok(())
    }

    /// Writes one complete entity, encoding the Rust string key as JNI modified UTF-8.
    pub fn write_entity(&mut self, key: &str, data: &[u8]) -> Result<(), String> {
        let data_size = match i32::try_from(data.len()) {
            Ok(size) => size,
            Err(_) => {
                return self.poison("Backup data entity exceeds API-34 int32 length".to_owned())
            }
        };
        self.write_entity_header(key, data_size)?;
        if !data.is_empty() {
            self.write_entity_data(data)?;
        }
        Ok(())
    }

    /// Writes one complete entity from canonical JNI modified UTF-8 key bytes.
    pub fn write_entity_mutf8(&mut self, key: &[u8], data: &[u8]) -> Result<(), String> {
        let data_size = match i32::try_from(data.len()) {
            Ok(size) => size,
            Err(_) => {
                return self.poison("Backup data entity exceeds API-34 int32 length".to_owned())
            }
        };
        self.write_entity_header_mutf8(key, data_size)?;
        if !data.is_empty() {
            self.write_entity_data(data)?;
        }
        Ok(())
    }

    /// Writes the API-34 `-1` deletion marker for a Rust string key encoded as JNI modified UTF-8.
    pub fn write_deletion(&mut self, key: &str) -> Result<(), String> {
        self.write_entity_header(key, -1)
    }

    /// Writes the API-34 `-1` deletion marker for canonical JNI modified UTF-8 key bytes.
    pub fn write_deletion_mutf8(&mut self, key: &[u8]) -> Result<(), String> {
        self.write_entity_header_mutf8(key, -1)
    }

    /// Validates structured completion and closes the C++ duplicate without appending bytes.
    /// The original PFD is returned at the shared offset for the next task stage.
    pub fn finish(mut self) -> Result<ParcelFileDescriptor, String> {
        self.ensure_usable()?;
        if let Some(remaining) = self.remaining_entity_bytes {
            return self.poison(format!(
                "Backup data entity is incomplete by {remaining} bytes"
            ));
        }
        let status = unsafe { native_backup_data_writer_finish(self.native) };
        self.check_status("finish writer", status)?;
        unsafe { native_backup_data_writer_destroy(self.native) };
        self.native = ptr::null_mut();
        self.output
            .take()
            .ok_or_else(|| "Backup data writer lost its output PFD".to_owned())
    }

    fn ensure_usable(&self) -> Result<(), String> {
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        if self.native.is_null() {
            return Err("Backup data writer is already finished".to_owned());
        }
        Ok(())
    }

    fn check_status(&mut self, operation: &str, status: i32) -> Result<(), String> {
        if status == 0 {
            return Ok(());
        }
        self.poison(format!(
            "androidfw BackupDataWriter failed to {operation} with status {status}"
        ))
    }

    fn poison<T>(&mut self, error: String) -> Result<T, String> {
        self.error = Some(error.clone());
        Err(error)
    }
}

fn encode_modified_utf8(value: &str) -> Vec<u8> {
    let mut encoded = Vec::with_capacity(value.len());
    for unit in value.encode_utf16() {
        match unit {
            0 => encoded.extend_from_slice(&[0xc0, 0x80]),
            0x0001..=0x007f => encoded.push(unit as u8),
            0x0080..=0x07ff => {
                encoded.push(0xc0 | ((unit >> 6) as u8));
                encoded.push(0x80 | ((unit & 0x3f) as u8));
            }
            _ => {
                encoded.push(0xe0 | ((unit >> 12) as u8));
                encoded.push(0x80 | (((unit >> 6) & 0x3f) as u8));
                encoded.push(0x80 | ((unit & 0x3f) as u8));
            }
        }
    }
    encoded
}

impl Drop for AndroidfwBackupDataWriter {
    fn drop(&mut self) {
        if !self.native.is_null() {
            unsafe { native_backup_data_writer_destroy(self.native) };
            self.native = ptr::null_mut();
        }
    }
}

/// Result of API-34's regular-app protected-key validation.
#[derive(Debug, Eq, PartialEq)]
pub enum BackupDataKeyValidation {
    /// No protected key was found, or protected-key scanning was not requested.
    Valid,
    /// Original bytes are retained because agent streams may contain JNI modified UTF-8.
    ProtectedKey(Vec<u8>),
}

struct ProtectedKeyContext {
    key: Option<Vec<u8>>,
}

unsafe extern "C" fn collect_protected_key(
    context: *mut c_void,
    key: *const u8,
    key_size: u32,
) -> i32 {
    if context.is_null() || key.is_null() {
        return 0;
    }
    let context = unsafe { &mut *(context as *mut ProtectedKeyContext) };
    context.key = Some(unsafe { slice::from_raw_parts(key, key_size as usize) }.to_vec());
    1
}

/// Scans a regular app's staged stream with `BackupDataReader` and applies `charAt(0) >= U+FF00`.
///
/// The mutable borrow excludes concurrent offset users. C++ saves, rewinds, and restores the
/// shared open-file-description offset; any scan, restore, or close failure is returned.
pub fn validate_key_value_stage(
    input: &mut ParcelFileDescriptor,
    reject_protected_keys: bool,
) -> Result<BackupDataKeyValidation, String> {
    let mut context = ProtectedKeyContext { key: None };
    let status = unsafe {
        native_backup_validate_key_value_stage(
            input.as_raw_fd(),
            if reject_protected_keys { 1 } else { 0 },
            collect_protected_key,
            &mut context as *mut ProtectedKeyContext as *mut c_void,
        )
    };
    if status != 0 {
        return Err(format!(
            "androidfw BackupDataReader key validation failed with status {status}"
        ));
    }
    Ok(match context.key {
        Some(key) => BackupDataKeyValidation::ProtectedKey(key),
        None => BackupDataKeyValidation::Valid,
    })
}

struct ReadContext {
    entities: Vec<BackupDataEntity>,
    error: Option<String>,
}

unsafe extern "C" fn collect_entity(
    context: *mut c_void,
    key: *const u8,
    key_size: usize,
    data: *const u8,
    data_size: usize,
) -> bool {
    if context.is_null() || key.is_null() || (data.is_null() && data_size != 0) {
        return false;
    }
    let context = unsafe { &mut *(context as *mut ReadContext) };
    let key_bytes = unsafe { slice::from_raw_parts(key, key_size) };
    let key = match std::str::from_utf8(key_bytes) {
        Ok(key) => key,
        Err(_) => {
            context.error = Some("Backup data entity key is not UTF-8".to_owned());
            return false;
        }
    };
    let bytes = if data_size == 0 {
        Vec::new()
    } else {
        unsafe { slice::from_raw_parts(data, data_size) }.to_vec()
    };
    context.entities.push(BackupDataEntity {
        key: key.to_owned(),
        data: bytes,
    });
    true
}

/// One PM metadata staging descriptor read through `BackupDataReader`. The mutex prevents two
/// consumers from racing the shared file offset; normal unified restore reads it exactly once.
pub struct AndroidfwBackupDataEntitySource {
    input: Mutex<ParcelFileDescriptor>,
}

impl AndroidfwBackupDataEntitySource {
    /// Takes ownership of the staged descriptor whose shared offset is consumed exactly once.
    pub fn new(input: ParcelFileDescriptor) -> Self {
        Self {
            input: Mutex::new(input),
        }
    }
}

impl BackupDataEntitySource for AndroidfwBackupDataEntitySource {
    fn read_entities(&self) -> Result<Vec<BackupDataEntity>, String> {
        let input = self
            .input
            .lock()
            .map_err(|_| "Backup metadata input lock poisoned".to_owned())?;
        let mut context = ReadContext {
            entities: Vec::new(),
            error: None,
        };
        let status = unsafe {
            native_backup_read_entities(
                input.as_raw_fd(),
                collect_entity,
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
        Ok(context.entities)
    }
}

/// Platform BoringSSL SHA-256 implementation used for legacy PMBA signing certificates.
pub struct BoringSslBackupSignatureDigest;

impl BackupSignatureDigest for BoringSslBackupSignatureDigest {
    fn sha256(&self, signature: &[u8]) -> Result<Vec<u8>, String> {
        let mut output = vec![0_u8; 32];
        let status = unsafe {
            native_backup_sha256(signature.as_ptr(), signature.len(), output.as_mut_ptr())
        };
        if status != 0 {
            return Err(format!("BoringSSL SHA-256 failed with status {status}"));
        }
        Ok(output)
    }
}

struct WidgetContext {
    widget_data: Option<Vec<u8>>,
}

unsafe extern "C" fn collect_widget(
    context: *mut c_void,
    _key: *const u8,
    _key_size: usize,
    data: *const u8,
    data_size: usize,
) -> bool {
    if context.is_null() || (data.is_null() && data_size != 0) {
        return false;
    }
    let context = unsafe { &mut *(context as *mut WidgetContext) };
    context.widget_data = Some(if data_size == 0 {
        Vec::new()
    } else {
        unsafe { slice::from_raw_parts(data, data_size) }.to_vec()
    });
    true
}

/// Applies API-34's excluded-key and widget-entity split before a key/value agent sees data.
pub(in crate::native_backup) fn filter_restore_entities(
    input: &ParcelFileDescriptor,
    output: &ParcelFileDescriptor,
    excluded_keys: &[String],
) -> Result<Option<Vec<u8>>, String> {
    let slices = excluded_keys
        .iter()
        .map(|key| ByteSlice {
            data: key.as_ptr(),
            size: key.len(),
        })
        .collect::<Vec<_>>();
    let mut widget = WidgetContext { widget_data: None };
    let status = unsafe {
        native_backup_filter_restore_entities(
            input.as_raw_fd(),
            output.as_raw_fd(),
            slices.as_ptr(),
            slices.len(),
            collect_widget,
            &mut widget as *mut WidgetContext as *mut c_void,
        )
    };
    if status != 0 {
        return Err(format!(
            "androidfw BackupDataReader/Writer restore filtering failed with status {status}"
        ));
    }
    Ok(widget.widget_data)
}
