// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/slice/SliceProvider.java
// Copyright (C) 2017 The Android Open Source Project

//! Original platform SliceProvider.call, before the AndroidX subclass callbacks.
#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;

#[cfg(native_framework_libcore)]
use crate::{native_process_uid, native_user_handle};
use super::{retain_reference, SliceProvider};
use crate::native_slice_provider::abi::{self, SliceCallback, SliceCallbackRequest, SliceProviderReference};
use native_bundle_object_client::ParcelableList;
use native_content_provider_image_abi as image;
use native_content_types::{ContentArguments, ContentValue};
use native_context_sdk::{Context, Error as ContextError};
use native_handler_runtime::{CallbackFailure, CallbackToken, HandlerError, Looper, MessageOptions};
use crate::native_slice_manager::{ManagerLease, SpecArray};
use crate::native_strictmode_runtime::NativeStrictMode;
use native_throwable_sdk::{class_cast_message, has_catch_membership, null_pointer_failure,
    security_message, unsupported_operation_message, CatchMembership};
use crate::native_uri::Uri;
use std::{collections::BTreeMap, ffi::c_void, panic::{catch_unwind, AssertUnwindSafe}, ptr,
    sync::{Arc, MutexGuard}};

type Result<T> = std::result::Result<T, CallbackFailure>;
const SLICE_URI: &str = "slice_uri";
const SPECS: &str = "supported_specs";
const TIMEOUT_MS: u64 = 2000;
const SYSTEM_UID: u32 = 1000;

fn lock<T>(mutex: &std::sync::Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn boundary(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData, message))
}

fn units(value: &str) -> Vec<u16> { value.encode_utf16().collect() }

fn security(message: &str) -> CallbackFailure { security_message(Some(&units(message))) }

struct Client {
    state: *mut c_void,
    dispatch: SliceCallback,
}

impl Client {
    fn send(&self, operation: u32, uri: Option<Arc<Uri>>, specs: Option<&ParcelableList>,
        package: Option<&[u16]>) -> Result<Option<ContentArguments>> {
        struct Received {
            values: Option<Result<Option<ContentArguments>>>,
        }
        // API: M:android.content.ContentProvider#call(String,String,android.os.Bundle)
        unsafe extern "C" fn receive(out: *mut c_void, values: *const image::CallResult) {
            let received = &mut *out.cast::<Received>();
            received.values = Some(match values.as_ref() {
                None => Ok(None),
                Some(values) => image::arguments(values.values, values.values_len, values.has_values)
                    .map_err(boundary),
            });
        }
        let uri = uri.map(crate::native_uri::sdk_reference);
        let request = SliceCallbackRequest {
            operation,
            uri: uri.as_ref().map_or(ptr::null(), |uri| uri),
            specs: specs.map_or(ptr::null(), ParcelableList::as_raw),
            package: native_uri_abi::Text::new(package),
        };
        let mut reply = Received { values: None };
        let failure = unsafe { (self.dispatch)(self.state, &request,
            (&mut reply as *mut Received).cast(), receive) };
        if !failure.is_null() {
            return Err(unsafe { CallbackFailure::from_owned_handle(failure) });
        }
        reply.values.ok_or_else(|| boundary("Slice callback omitted its result"))?
    }
}

impl SliceProvider {
    fn incoming(&self, extras: &ContentArguments) -> Result<Option<Arc<Uri>>> {
        let uri = match extras.0.get(SLICE_URI) {
            Some(ContentValue::Parcelable(value)) => {
                // Bundle.getParcelable(key,Uri.class) returns null for another Parcelable.
                unsafe { crate::native_uri::retain_parcelable(value.as_reference()) }
            }
            _ => None,
        };
        let Some(uri) = uri else { return Ok(None) };
        let reference = self.superclass.incoming_uri(&crate::native_uri::sdk_reference(uri))?;
        let uri = unsafe { crate::native_uri::retain_reference(&reference) };
        if let Some(authority) = uri.authority()? {
            if let Some(separator) = authority.iter().rposition(|unit| *unit == u16::from(b'@')) {
                return Ok(Some(Arc::new(uri.with_authority(Some(&authority[separator + 1..])))));
            }
        }
        Ok(Some(uri))
    }

    fn permissions(&self) -> Option<Vec<Option<Vec<u16>>>> {
        let permissions = self.auto_grant_permissions.as_ref()?;
        if permissions.length == 0 { return Some(Vec::new()) }
        let entries = unsafe { std::slice::from_raw_parts(permissions.values, permissions.length) };
        Some(entries.iter().map(|text| unsafe { text.borrowed() }.map(<[u16]>::to_vec)).collect())
    }

    fn call(self: &Arc<Self>, method: &str, extras: Option<&ContentArguments>,
        client: &Client) -> Result<Option<ContentArguments>> {
        match method {
            "bind_slice" => self.bind(extras.ok_or_else(null_pointer_failure)?, client),
            "pin" | "unpin" => {
                let uri = self.incoming(extras.ok_or_else(null_pointer_failure)?)?;
                if native_binder_process::calling_uid() != SYSTEM_UID {
                    return Err(security("Only the system can pin/unpin slices"));
                }
                let (name, operation) = if method == "pin" {
                    ("onSlicePinned", abi::ON_PINNED)
                } else {
                    ("onSliceUnpinned", abi::ON_UNPINNED)
                };
                self.timed(name, || client.send(operation, uri, None, None))?;
                Ok(None)
            }
            "get_descendants" => {
                let uri = self.incoming(extras.ok_or_else(null_pointer_failure)?)?;
                *lock(&self.callback) = Some("onGetSliceDescendants");
                client.send(abi::ON_DESCENDANTS, uri, None, None)
            }
            "get_permissions" => {
                if native_binder_process::calling_uid() != SYSTEM_UID {
                    return Err(security("Only the system can get permissions"));
                }
                let permissions = self.permissions().map_or(ContentValue::Null, ContentValue::StringArray);
                Ok(Some(ContentArguments(BTreeMap::from([("result".to_owned(), permissions)]))))
            }
            // The selected Keyguard provider inherits the original unsupported Intent mapper.
            "map_slice" | "map_only" => {
                let extras = extras.ok_or_else(null_pointer_failure)?;
                if matches!(extras.0.get("slice_intent"), Some(ContentValue::Parcelable(_))) {
                    return Err(unsupported_operation_message(Some(
                        &units("This provider has not implemented intent to uri mapping"))));
                }
                Ok(None)
            }
            _ => Ok(None),
        }
    }

    fn bind(self: &Arc<Self>, extras: &ContentArguments, client: &Client)
        -> Result<Option<ContentArguments>> {
        let uri = self.incoming(extras)?;
        let specs = match extras.0.get(SPECS) {
            Some(ContentValue::ParcelableList(specs)) => Some(specs),
            _ => None,
        };
        let package = self.superclass.calling_package()?;
        let pid = native_binder_process::calling_pid();
        let uid = native_binder_process::calling_uid() as i32;
        let sdk = self.superclass.context()?.sdk_context();
        let context = Context::from_borrowed(&sdk);
        let package = match package {
            Some(package) => Some(package),
            None => context.package_manager().map_err(ContextError::into_callback_failure)?
                .ok_or_else(null_pointer_failure)?.name_for_uid(uid)
                .map_err(ContextError::into_callback_failure)?.as_deref().map(units),
        };
        let issuer = lock(&self.manager).clone().ok_or_else(null_pointer_failure)?;
        let selection = self.enforce_permission(&issuer, &context, uri.as_ref(), pid, uid);
        match selection {
            Err(error) if has_catch_membership(&error, CatchMembership::Security) => {
                self.timed("onCreatePermissionRequest", || client.send(
                    abi::ON_PERMISSION, uri, None, package.as_deref()))
            }
            Err(error) => Err(error),
            Ok(()) => {
                self.timed("onBindSlice", || {
                    let target = context.application_target_sdk().map_err(ContextError::into_callback_failure)?;
                    let _policy = NativeStrictMode::slice_provider_thread_policy(target);
                    let specs = specs.map(SpecArray::from_list).transpose()?.unwrap_or(SpecArray(Vec::new()));
                    let specs = set_specs(specs).to_list()?;
                    client.send(abi::ON_BIND, uri, Some(&specs), None)
                })
            }
        }
    }

    fn enforce_permission(&self, lease: &ManagerLease, context: &Context, uri: Option<&Arc<Uri>>,
        pid: i32, uid: i32) -> Result<()> {
        if native_user_handle::is_same_app(uid, native_process_uid::my_uid()) {
            return Ok(());
        }
        let package = units(&context.package_name());
        let permissions = self.permissions();
        let decision = lease.manager.check_slice_permission(
            &package, uri.cloned(), pid, uid, permissions.as_deref())?;
        if decision != -1 { return Ok(()) }
        let address = uri.map_or_else(|| "null".to_owned(), |uri| String::from_utf16_lossy(&uri.spelling()));
        Err(security(&format!("User {uid} does not have slice permission for {address}.")))
    }

    fn timed<T>(self: &Arc<Self>, name: &'static str, invoke: impl FnOnce() -> Result<T>) -> Result<T> {
        *lock(&self.callback) = Some(name);
        let (handler, callback) = match self.anr.get() {
            Some(registration) => registration,
            None => {
                let main = Looper::main_handler().ok_or_else(null_pointer_failure)?;
                let provider = Arc::downgrade(self);
                let handler = main.typed(Arc::new(move |(): ()| {
                    let Some(provider) = provider.upgrade() else { return };
                    let callback = lock(&provider.callback).unwrap_or("null");
                    crate::native_process_signal_client::send_signal(std::process::id() as i32, 3);
                    crate::native_log_wtf::wtf(crate::native_log_output::MAIN, "SliceProvider",
                        &format!("Timed out while handling slice callback {callback}"), None);
                }));
                let _ = self.anr.set((handler, CallbackToken::new()));
                self.anr.get().expect("same SliceProvider main Handler")
            }
        };
        match handler.send_delayed((), TIMEOUT_MS,
            MessageOptions { callback_token: Some(*callback), ..Default::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => {}
            Err(error) => return Err(CallbackFailure::new(error)),
        }
        struct Remove<'a>(&'a native_handler_runtime::Handler, CallbackToken);
        impl Drop for Remove<'_> {
            fn drop(&mut self) { self.0.remove_callbacks(self.1, None); }
        }
        let _remove = Remove(handler.handler(), *callback);
        invoke()
    }
}

fn set_specs(specs: SpecArray) -> SpecArray {
    // SliceSpec declares equals but inherits Object.hashCode. Distinct instances
    // retain separate slots; an alias and a repeated null each retain only one slot.
    let mut set = Vec::new();
    for spec in specs.0 {
        let seen = match spec.as_ref() {
            Some(spec) => set.iter().flatten().any(|other| Arc::ptr_eq(spec, other)),
            None => set.iter().any(Option::is_none),
        };
        if !seen {
            set.push(spec);
        }
    }
    SpecArray(set)
}

/// Original inherited SliceProvider.call. The acquired instance belongs to the
/// same attached ContentProvider, so it reads real Binder identity and Context.
/// # Safety
/// All views are borrowed for the call. The subclass and caller receive callbacks
/// are synchronous, and the output Bundle retains values before those owners retire.
// API: M:android.content.ContentProvider#call(String,String,android.os.Bundle)
#[no_mangle]
pub unsafe extern "C" fn native_slice_provider_sdk_call(reference: *const SliceProviderReference,
    call: *const image::Call, state: *mut c_void, dispatch: SliceCallback,
    output: *mut c_void, receive: image::CallReceiver) -> *mut c_void {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let provider = retain_reference(reference.as_ref().ok_or_else(null_pointer_failure)?)?;
        let call = call.as_ref().ok_or_else(null_pointer_failure)?;
        let method = image::string(call.method).map_err(boundary)?;
        let extras = image::arguments(call.extras, call.extras_len, call.has_extras)
            .map_err(boundary)?;
        let result = provider.call(&method, extras.as_ref(), &Client { state, dispatch })?;
        match result {
            None => receive(output, ptr::null()),
            Some(result) => {
                if let Some(ContentValue::Parcelable(slice)) = result.0.get("slice") {
                    crate::native_slice::Slice::retain_parcelable(slice.as_reference())
                        .ok_or_else(|| class_cast_message(None))?;
                }
                let views = image::BundleView::new(Some(&result));
                let (values, values_len, has_values) = views.entries();
                receive(output, &image::CallResult { values, values_len, has_values, generation: 0 });
            }
        }
        Ok(())
    })).unwrap_or_else(|_| Err(boundary("SliceProvider call panicked")));
    result.err().map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}
