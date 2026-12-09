// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Settings Provider image's borrowed ActivityThread reverse Context capability.
//!
//! The host pair is supplied by ATTACH and remains live only until component destruction. This
//! module does not parse Package snapshots, cache Context services, or own Resources cursors;
//! RESOLVE_XML_METADATA transfers the original cursor exactly once into its consumer.

use native_androidx_file_provider_client::{FileProviderContext, PathsDocument, SourceFailure};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::XmlResourceParser;
use std::error::Error;
use std::ffi::{c_void, OsString};
use std::fmt::{self, Display};
use std::mem::size_of;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;
use std::ptr;

const DOMAIN_MAX_PAYLOAD_SIZE: usize = 1024 * 1024;
const HOST_GET_CACHE_DIR: u32 = 2;
const HOST_RESOLVE_XML_METADATA: u32 = 3;
const HOST_ACTIVITY_LOW_RAM: u32 = 4;
const HOST_OK: i32 = 0;
const HOST_ERROR: i32 = 1;

#[repr(C)]
pub(crate) struct DomainRequest {
    struct_size: u32,
    operation: u32,
    payload: *const u8,
    payload_size: u64,
    handles: *const i32,
    handle_count: u32,
    reserved: u32,
    host_context: *mut c_void,
    host_dispatch: Option<DomainDispatch>,
}

#[repr(C)]
pub(crate) struct DomainResponse {
    struct_size: u32,
    reserved: u32,
    payload: *mut u8,
    payload_capacity: u64,
    payload_size: u64,
    handles: *mut i32,
    handle_capacity: u32,
    handle_count: u32,
    error_buffer: *mut u8,
    error_capacity: u32,
    error_size: u32,
}

pub(crate) type DomainDispatch =
    unsafe extern "C" fn(*mut c_void, *const DomainRequest, *mut DomainResponse) -> i32;

#[repr(C)]
struct XmlReceiver {
    struct_size: u32,
    reserved: u32,
    context: *mut c_void,
    receive: Option<unsafe extern "C" fn(*mut c_void, u32, *mut c_void)>,
    receive_failure: Option<unsafe extern "C" fn(*mut c_void, u32, *mut c_void)>,
}

#[derive(Debug)]
/// Transport or incomplete Native bridge failure, never an original Java exception claim.
pub enum HostError {
    /// Actual Context/PM/Resources producer, with its retained original failure and stage.
    Original {
        operation: u32,
        failure: CallbackFailure,
    },
    /// Existing Host ERROR carried only text; its original failure type is not yet available.
    UnknownHost { operation: u32, diagnostic: String },
    /// One of the two endpoints violated the exact Provider reverse ABI.
    Protocol(&'static str),
}

impl Display for HostError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Original { failure, .. } => Display::fmt(failure, out),
            Self::UnknownHost { diagnostic, .. } => out.write_str(diagnostic),
            Self::Protocol(message) => out.write_str(message),
        }
    }
}
impl Error for HostError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Original { failure, .. } => Some(failure),
            _ => None,
        }
    }
}

struct ReverseResult {
    xml: Option<PathsDocument>,
    failure: Option<(u32, CallbackFailure)>,
    invalid: bool,
}

// SAFETY: The host calls this synchronously at most once before dispatch returns; every incoming
// non-null parser handle is immediately adopted so even malformed/duplicate callbacks release it.
unsafe extern "C" fn receive_xml(context: *mut c_void, state: u32, raw_parser: *mut c_void) {
    if context.is_null() {
        if let Some(parser) = XmlResourceParser::adopt(raw_parser) {
            drop(parser);
        }
        return;
    }
    let sink = &mut *context.cast::<ReverseResult>();
    let parser = XmlResourceParser::adopt(raw_parser);
    let result = match (state, parser) {
        (0, None) => Some(PathsDocument::MissingProvider),
        (1, None) => Some(PathsDocument::MissingXml),
        (2, Some(parser)) => Some(PathsDocument::Parser(parser)),
        (_, parser) => {
            drop(parser);
            None
        }
    };
    if sink.xml.is_some() || sink.failure.is_some() {
        sink.invalid = true;
    }
    if let Some(result) = result {
        sink.xml = Some(result);
    } else {
        sink.invalid = true;
    }
}

// SAFETY: The Host transfers exactly one non-null Handler CallbackFailure reference during
// this synchronous reverse call. Adopting before validation guarantees duplicate/late errors
// release their leases; operation is only location evidence, never an exception classifier.
unsafe extern "C" fn receive_failure(context: *mut c_void, operation: u32, raw: *mut c_void) {
    if raw.is_null() {
        if !context.is_null() {
            (*context.cast::<ReverseResult>()).invalid = true;
        }
        return;
    }
    let failure = CallbackFailure::from_owned_handle(raw);
    if context.is_null() {
        drop(failure);
        return;
    }
    let sink = &mut *context.cast::<ReverseResult>();
    if sink.xml.is_some() || sink.failure.is_some() || !(1..=5).contains(&operation) {
        sink.invalid = true;
    }
    if !sink.invalid {
        sink.failure = Some((operation, failure));
    }
}

/// Borrowed reverse pair retained from the same Provider ATTACH call. Its raw `context` is not a
/// Rust owner pointer and must never be dereferenced by the image.
pub(crate) struct ProviderHost {
    context: *mut c_void,
    dispatch: DomainDispatch,
}

impl ProviderHost {
    /// Retain the ATTACH host pair through this Provider's lifetime.
    /// # Safety
    /// `context`/`dispatch` came from one live ATTACH request and stay valid until component
    /// destroy; no call may escape that lifetime or cross into another Provider's pair.
    pub(crate) unsafe fn from_attach(
        context: *mut c_void,
        dispatch: Option<DomainDispatch>,
    ) -> Result<Self, HostError> {
        if context.is_null() {
            return Err(HostError::Protocol("Provider ATTACH host context is null"));
        }
        let dispatch =
            dispatch.ok_or(HostError::Protocol("Provider ATTACH host dispatch is null"))?;
        Ok(Self { context, dispatch })
    }

    fn invoke(
        &self,
        operation: u32,
        payload: &[u8],
        expect_xml: bool,
    ) -> Result<(Vec<u8>, Option<PathsDocument>), HostError> {
        if payload.len() > DOMAIN_MAX_PAYLOAD_SIZE {
            return Err(HostError::Protocol(
                "Provider reverse request exceeds domain limit",
            ));
        }
        let mut reverse = ReverseResult {
            xml: None,
            failure: None,
            invalid: false,
        };
        let receiver = XmlReceiver {
            struct_size: size_of::<XmlReceiver>() as u32,
            reserved: 0,
            context: (&mut reverse as *mut ReverseResult).cast(),
            receive: expect_xml.then_some(receive_xml),
            receive_failure: Some(receive_failure),
        };
        let request = DomainRequest {
            struct_size: size_of::<DomainRequest>() as u32,
            operation,
            payload: payload.as_ptr(),
            payload_size: payload.len() as u64,
            handles: ptr::null(),
            handle_count: 0,
            reserved: 0,
            host_context: if operation == HOST_ACTIVITY_LOW_RAM {
                ptr::null_mut()
            } else {
                (&receiver as *const XmlReceiver).cast_mut().cast()
            },
            host_dispatch: None,
        };
        let mut response_bytes = vec![0u8; DOMAIN_MAX_PAYLOAD_SIZE];
        // ActivityThread's existing reverse-response ABI allows at most 512 error bytes.
        let mut error_bytes = vec![0u8; 512];
        let mut response = DomainResponse {
            struct_size: size_of::<DomainResponse>() as u32,
            reserved: 0,
            payload: response_bytes.as_mut_ptr(),
            payload_capacity: response_bytes.len() as u64,
            payload_size: 0,
            handles: ptr::null_mut(),
            handle_capacity: 0,
            handle_count: 0,
            error_buffer: error_bytes.as_mut_ptr(),
            error_capacity: error_bytes.len() as u32,
            error_size: 0,
        };
        // SAFETY: Both request and response buffers and the optional synchronous receiver live
        // through this call. ActivityThread owns and validates the retained dispatch pair.
        let status = unsafe { (self.dispatch)(self.context, &request, &mut response) };
        if reverse.invalid {
            return Err(HostError::Protocol(
                "Provider reverse receiver was invoked invalidly",
            ));
        }
        if response.payload_size > response.payload_capacity
            || response.error_size > response.error_capacity
            || response.handle_count != 0
        {
            return Err(HostError::Protocol(
                "Provider reverse response exceeds its buffers",
            ));
        }
        if status != HOST_OK {
            if status != HOST_ERROR {
                return Err(HostError::Protocol(
                    "Provider reverse host returned an unknown status",
                ));
            }
            if reverse.xml.is_some() {
                return Err(HostError::Protocol(
                    "Provider XML receiver returned success before Host error",
                ));
            }
            if let Some((operation, failure)) = reverse.failure {
                return Err(HostError::Original { operation, failure });
            }
            let diagnostic =
                String::from_utf8_lossy(&error_bytes[..response.error_size as usize]).into_owned();
            return Err(HostError::UnknownHost {
                operation,
                diagnostic,
            });
        }
        if response.error_size != 0 || reverse.failure.is_some() {
            return Err(HostError::Protocol(
                "Provider reverse success carried an error or failure lease",
            ));
        }
        response_bytes.truncate(response.payload_size as usize);
        Ok((response_bytes, reverse.xml))
    }

    /// Execute original `Context.getCacheDir()` only at the XML `<cache-path>` read point.
    pub(crate) fn get_cache_dir(&self) -> Result<PathBuf, HostError> {
        let (payload, xml) = self.invoke(HOST_GET_CACHE_DIR, &0u32.to_le_bytes(), false)?;
        if xml.is_some() {
            return Err(HostError::Protocol("cache-dir operation returned XML"));
        }
        let length = payload.get(..4).ok_or(HostError::Protocol(
            "Provider cache-dir result has no byte length",
        ))?;
        let length =
            u32::from_le_bytes(length.try_into().expect("four-byte Provider path length")) as usize;
        let rest = &payload[4..];
        if rest.len() != length {
            return Err(HostError::Protocol(
                "Provider cache-dir path length mismatch",
            ));
        }
        Ok(PathBuf::from(OsString::from_vec(rest.to_vec())))
    }

    /// Room `JournalMode.AUTOMATIC.resolve(context)`: same Provider Context cached
    /// ActivityManager getter, then `isLowRamDevice`, with a null manager selecting TRUNCATE.
    pub(crate) fn activity_low_ram(&self) -> Result<Option<bool>, HostError> {
        let (payload, xml) = self.invoke(HOST_ACTIVITY_LOW_RAM, &[], false)?;
        if xml.is_some() {
            return Err(HostError::Protocol("low-RAM operation returned XML"));
        }
        match payload.as_slice() {
            [0] => Ok(None),
            [1, 0] => Ok(Some(false)),
            [1, 1] => Ok(Some(true)),
            _ => Err(HostError::Protocol(
                "Provider ActivityManager bool result is malformed",
            )),
        }
    }

    /// Same-Context cached PM resolve, repeated getter, metadata read and XML parser transfer.
    /// The real parser is owned by the returned variant and dropped on all failure branches.
    pub(crate) fn resolve_paths_xml(
        &self,
        authority: &str,
        key: &str,
    ) -> Result<PathsDocument, HostError> {
        let mut payload = Vec::with_capacity(8 + authority.len() + key.len());
        for value in [authority, key] {
            let len = u32::try_from(value.len())
                .map_err(|_| HostError::Protocol("Provider XML request string exceeds u32"))?;
            payload.extend_from_slice(&len.to_le_bytes());
            payload.extend_from_slice(value.as_bytes());
        }
        let (payload, xml) = self.invoke(HOST_RESOLVE_XML_METADATA, &payload, true)?;
        if !payload.is_empty() {
            return Err(HostError::Protocol(
                "Provider XML reverse success carried bytes",
            ));
        }
        xml.ok_or(HostError::Protocol("Provider XML receiver was not invoked"))
    }
}

impl FileProviderContext for ProviderHost {
    fn resolve_paths_xml(
        &mut self,
        authority: &str,
        key: &str,
    ) -> Result<PathsDocument, SourceFailure> {
        ProviderHost::resolve_paths_xml(self, authority, key).map_err(source_failure)
    }

    fn get_cache_dir(&mut self) -> Result<PathBuf, SourceFailure> {
        ProviderHost::get_cache_dir(self).map_err(source_failure)
    }
}

fn source_failure(error: HostError) -> SourceFailure {
    match error {
        HostError::Original { operation, failure } => {
            SourceFailure::Original { operation, failure }
        }
        HostError::UnknownHost {
            operation,
            diagnostic,
        } => SourceFailure::UnpairedHost {
            operation,
            diagnostic,
        },
        HostError::Protocol(diagnostic) => SourceFailure::Bridge(diagnostic),
    }
}
