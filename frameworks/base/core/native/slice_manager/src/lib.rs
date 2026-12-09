// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/slice/SliceManager.java
// Copyright (C) 2017 The Android Open Source Project

//! Original Context-selected SliceManager. The service Binder and per-instance
//! pin token have the same lifetimes as the original manager.
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
use native_binder_failure_sdk::BinderTransactionFailure;
use crate::native_content_runtime::{ContentArguments, ContentCall, ContentError, ContentUri, ContentValue,
    NativeContentResolver};
use native_handler_runtime::CallbackFailure;
use crate::native_slice::Slice;
use crate::native_uri::Uri;
use std::sync::Arc;

/// Original Binder contract and all transaction metadata from the AOSP AIDL.
pub use crate::binder_wire::slice_manager as wire;
pub use crate::native_slice_manager_parcel::{SpecArray, UriArray, UriValue};

type Result<T> = std::result::Result<T, CallbackFailure>;

fn failure(error: BinderTransactionFailure) -> CallbackFailure {
    if error.remote_exception {
        native_binder_failure_sdk::rethrow_callback_failure_from_system_server(error.failure)
    } else {
        error.failure
    }
}

/// An outward field holding the same Context-selected manager allocation and its actual
/// Context root. Cached manager backedges remain internal; retaining this lease creates no
/// alternate manager or cached strong Context cycle.
#[derive(Clone)]
pub struct ManagerLease {
    /// Same manager Arc issued by Context's original cached service slot.
    pub manager: std::sync::Arc<SliceManager>,
    /// The actual selecting Context, retained by the outward consumer only.
    pub context: native_application_abi::SharedReference,
}

/// One original Context-cached manager, with a distinct Binder token per construction.
pub struct SliceManager {
    token: binder::SpIBinder,
    _context: native_application_abi::SharedReference,
    service: binder::SpIBinder,
}
impl SliceManager {
    /// Original field initialization and constructor order: new Binder token, Context,
    /// then getServiceOrThrow("slice"). Handler was evaluated by the fetcher but is unused.
    /// The fetcher's original ServiceNotFound catch/log/nullable retry surrounds this call.
    pub fn new(context: native_application_abi::SharedReference,
        service: impl FnOnce() -> Result<Option<binder::SpIBinder>>)
        -> Result<Option<Self>> {
        let token = native_framework_binder_client::new_binder_token().map_err(|status|
            CallbackFailure::new(binder::Status::from(status)))?;
        let Some(service) = service()? else { return Ok(None); };
        Ok(Some(Self { token, _context: context, service }))
    }

    /// Original pinSlice through the issuing Context's package and this manager's Binder token.
    pub fn pin_slice(&self, package: &[u16], uri: Arc<Uri>, specs: &SpecArray) -> Result<()> {
        wire::proxy::pinSlice(&self.service, Some(package), Some(&UriValue(Some(uri))),
            Some(specs), Some(&self.token)).map_err(failure)
    }

    /// Original unpinSlice with the same token used by pinSlice.
    pub fn unpin_slice(&self, package: &[u16], uri: Arc<Uri>) -> Result<()> {
        wire::proxy::unpinSlice(&self.service, Some(package), Some(&UriValue(Some(uri))),
            Some(&self.token)).map_err(failure)
    }

    /// Original hasSliceAccess; the service checks full access for the Binder caller.
    pub fn has_slice_access(&self, package: &[u16]) -> Result<bool> {
        wire::proxy::hasSliceAccess(&self.service, Some(package)).map_err(failure)
    }

    /// Original getPinnedSpecs wire reply after the service merges its listener specs.
    pub fn pinned_specs(&self, package: &[u16], uri: Arc<Uri>) -> Result<SpecArray> {
        wire::proxy::getPinnedSpecs(&self.service, Some(&UriValue(Some(uri))), Some(package))
            .map_err(failure)?.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    /// Original getPinnedSlices from the provider package and Binder user.
    pub fn pinned_slices(&self, package: &[u16]) -> Result<UriArray> {
        wire::proxy::getPinnedSlices(&self.service, Some(package))
            .map_err(failure)?.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    /// Original checkSlicePermission, including the provider's optional auto-grant array.
    pub fn check_slice_permission(&self, package: &[u16], uri: Option<Arc<Uri>>, pid: i32, uid: i32,
        permissions: Option<&[Option<Vec<u16>>]>) -> Result<i32> {
        let uri = uri.map(|uri| UriValue(Some(uri)));
        wire::proxy::checkSlicePermission(&self.service, uri.as_ref(), Some(package), pid, uid,
            permissions).map_err(failure)
    }

    /// Original provider-owner grant operation.
    pub fn grant_slice_permission(&self, package: &[u16], target: &[u16], uri: Arc<Uri>) -> Result<()> {
        wire::proxy::grantSlicePermission(&self.service, Some(package), Some(target),
            Some(&UriValue(Some(uri)))).map_err(failure)
    }

    /// Original provider-owner revoke operation.
    pub fn revoke_slice_permission(&self, package: &[u16], target: &[u16], uri: Arc<Uri>) -> Result<()> {
        wire::proxy::revokeSlicePermission(&self.service, Some(package), Some(target),
            Some(&UriValue(Some(uri)))).map_err(failure)
    }

    /// Original user approval operation, with permission checks owned by the service.
    pub fn grant_permission_from_user(&self, package: &[u16], target: &[u16], uri: Arc<Uri>,
        all_slices: bool) -> Result<()> {
        wire::proxy::grantPermissionFromUser(&self.service, Some(&UriValue(Some(uri))),
            Some(target), Some(package), all_slices).map_err(failure)
    }

    /// Original bindSlice(Uri, supportedSpecs). ContentResolver acquires the
    /// unstable Provider and supplies its actual calling attribution.
    pub fn bind_slice(&self, resolver: &NativeContentResolver, uri: Arc<Uri>,
        specs: &SpecArray) -> Result<Option<Arc<Slice>>> {
        let requested = uri.spelling();
        let authority = uri.authority()?;
        let acquisition = if uri.scheme().is_some_and(|scheme| scheme.iter().copied()
            .eq("content".encode_utf16())) && authority.as_ref().is_some_and(|value| !value.is_empty()) {
            let spelling = String::from_utf16(&requested).map_err(CallbackFailure::new)?;
            let address = ContentUri::parse(spelling).map_err(content_failure)?;
            resolver.acquire_unstable_client(&address, resolver.context_user_id())
        } else {
            Ok(None)
        };
        let provider = match acquisition {
            Ok(Some(provider)) => provider,
            Ok(None) => {
                crate::native_log_output::warning_record(crate::native_log_output::MAIN, "SliceManager",
                    &format!("Unknown URI: {}", String::from_utf16_lossy(&requested)));
                return Ok(None);
            }
            Err(error) if error.is_provider_remote_exception() => return Ok(None),
            Err(error) => return Err(content_failure(error)),
        };
        let result = (|| {
            let authority = authority.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let authority = String::from_utf16(&authority).map_err(CallbackFailure::new)?;
            let list = specs.to_list()?;
            let uri = unsafe {
                native_bundle_object_client::Parcelable::from_owned(crate::native_uri::parcelable_reference(uri))
            };
            let extras = ContentArguments(std::collections::BTreeMap::from([
                ("slice_uri".to_owned(), ContentValue::Parcelable(uri)),
                ("supported_specs".to_owned(), ContentValue::ParcelableList(list)),
            ]));
            let result = provider.call(&ContentCall {
                authority,
                method: "bind_slice".to_owned(),
                argument: None,
                extras: Some(extras),
            });
            let values = match result {
                Ok(Some(value)) => value.values,
                Ok(None) => None,
                Err(error) if error.is_provider_remote_exception() => None,
                Err(error) => return Err(content_failure(error)),
            };
            Ok(match values.as_ref().and_then(|values| values.0.get("slice")) {
                Some(ContentValue::Parcelable(slice)) => Slice::retain_parcelable(slice.as_reference()),
                _ => None,
            })
        })();
        let closing = provider.release().map_err(content_failure);
        result.and_then(|slice| closing.map(|_| slice))
    }
}

fn content_failure(error: ContentError) -> CallbackFailure {
    match error {
        ContentError::Original(failure) => failure,
        error => CallbackFailure::new(error),
    }
}
