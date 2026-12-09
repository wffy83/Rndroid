// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! The fixed scalar exception variants in Parcel.createExceptionOrNull.
//!
//! Wire tags select these actual declaring producers, never a Class or diagnostic-name lookup.
//! Existing constructor completions remain checked while the shared error adapters are being
//! retired: a capture/message failure escapes as its own error before a reply error is issued.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use native_handler_runtime::CallbackFailure;
use native_throwable_print_abi::{BorrowedException, Cause};
use std::{ffi::c_void, sync::Arc};

pub(super) fn create_scalar(
    code: i32,
    message: Option<&[u16]>,
    service: i32,
) -> Result<CallbackFailure, CallbackFailure> {
    use native_core_oj::native_throwable_sdk_owner as core;
    use crate::native_os_exceptions::{
        bad_parcelable_exception, network_on_main_thread_exception, service_specific_exception,
    };
    let (units, length) = message.map_or((std::ptr::null(), 0), |v| (v.as_ptr(), v.len()));
    let result = unsafe {
        match code {
            -1 => core::native_security_exception_sdk_new_message(units, length),
            -2 => {
                return bad_parcelable_exception::BadParcelableException::with_message(message)
                    .map(|value| value.into_failure())
            }
            -3 => core::native_illegal_argument_exception_sdk_new_message(units, length),
            -4 => core::native_null_pointer_exception_sdk_new_message(units, length),
            -5 => core::native_illegal_state_exception_sdk_new_message(units, length),
            -6 => {
                return network_on_main_thread_exception::NetworkOnMainThreadException::new()
                    .map(|value| value.into_failure())
            }
            -7 => core::native_unsupported_operation_exception_sdk_new_message(units, length),
            -8 => {
                return service_specific_exception::ServiceSpecificException::with_message(
                    service, message,
                )
                .map(|value| value.into_failure())
            }
            _ => {
                let prefix = format!("Unknown exception code: {code} msg ");
                let suffix = message.unwrap_or(&[110, 117, 108, 108]);
                let mut text = Vec::new();
                text.try_reserve_exact(prefix.len().saturating_add(suffix.len()))
                    .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                text.extend(prefix.encode_utf16());
                text.extend_from_slice(suffix);
                core::native_runtime_exception_sdk_new_message(text.as_ptr(), text.len())
            }
        }
    };
    unsafe { native_throwable_sdk::from_constructor(result) }
        .map(|value| value.into_callback_failure())
}

// Holding table: original / member / same newly decoded primary and complete native
// cause chain / final envelope drop; remote / member / original immutable diagnostic /
// final envelope drop; nodes / private borrowed forwarding views / original getCause
// order / envelope drop. Every original is retained once by `original`; the forwarding
// nodes never own ancestors or rebuild a support graph. None have escaped before append.
struct WithRemoteStack {
    _original: CallbackFailure,
    remote: Cause,
    nodes: Box<[ForwardedCause]>,
}
struct ForwardedCause {
    original: BorrowedException,
    next: BorrowedException,
}
// The original selected Core/Framework producers and their immutable views are Send+Sync.
unsafe impl Send for WithRemoteStack {}
unsafe impl Sync for WithRemoteStack {}
impl Drop for WithRemoteStack {
    fn drop(&mut self) {
        if let Some(release) = self.remote.release { unsafe { release(self.remote.context); } }
    }
}

pub(super) fn append_remote_stack(original: CallbackFailure, remote_stack: &[u16])
    -> Result<CallbackFailure, CallbackFailure> {
    let mut text = Vec::new();
    text.try_reserve_exact(20usize.saturating_add(remote_stack.len()))
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    text.extend("Remote stack trace:\n".encode_utf16());
    text.extend_from_slice(remote_stack);
    let remote = crate::native_os_exceptions::remote_exception::RemoteException::with_options(
        Some(&text), None, false, false)?.into_failure();

    let root = native_throwable_sdk::borrowed_readout(&original).ok_or_else(|| original.clone())?;
    let mut views = Vec::new();
    let mut current = Some(root);
    while let Some(view) = current {
        views.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        views.push(ForwardedCause { original: view, next: BorrowedException::UNAVAILABLE });
        current = unsafe { view.cause() }.map_err(|_| original.clone())?;
    }
    let remote = native_throwable_sdk::retained_cause(&remote).ok_or_else(|| remote.clone())?;
    let mut nodes = views.into_boxed_slice();
    for index in 0..nodes.len() {
        nodes[index].next = if index + 1 == nodes.len() { remote.readout }
            else { node_readout(&nodes[index + 1]) };
    }
    let value = Arc::new(WithRemoteStack { _original: original, remote, nodes });
    let readout = node_readout(&value.nodes[0]);
    let data = Arc::into_raw(value).cast_mut().cast();
    Ok(unsafe { native_throwable_sdk::constructor_failure(native_throwable_sdk::ConstructorResult {
        reference: native_throwable_sdk::ThrowableReference { data, retain, release, readout },
        failure: std::ptr::null_mut(),
    }) })
}

fn node_readout(node: &ForwardedCause) -> BorrowedException {
    // These fresh decoded producers have no custom describe/noarg-print override.
    // Preserve each real category; only the original immutable getCause chain is extended.
    let mut operations = node.original.operations;
    operations.describe = None;
    operations.print_no_args = None;
    operations.print_stack = Some(print);
    operations.leaf_view = None;
    operations.root_view = Some(view);
    operations.get_cause = Some(cause);
    BorrowedException { context: (node as *const ForwardedCause).cast(), operations }
}
// API: M:android.os.Parcel#readException()
unsafe extern "C" fn retain(data: *mut c_void) {
    Arc::increment_strong_count(data.cast::<WithRemoteStack>());
}
// API: M:android.os.Parcel#readException()
unsafe extern "C" fn release(data: *mut c_void) {
    drop(Arc::from_raw(data.cast::<WithRemoteStack>()));
}
// API: M:android.os.Parcel#readException()
unsafe extern "C" fn view(data: *const c_void) -> native_throwable_print_abi::leaf::View {
    (*data.cast::<ForwardedCause>()).original.root().expect("fresh decoded producer fields")
}
// API: M:android.os.Parcel#readException()
unsafe extern "C" fn cause(data: *const c_void) -> Cause {
    let next = (*data.cast::<ForwardedCause>()).next;
    // Borrow only: get_cause_failure independently retains the containing primary.
    Cause { context: next.context.cast_mut(), release: None, describe: None,
        print_stack: next.operations.print_stack, readout: next }
}
// API: M:android.os.Parcel#readException()
unsafe extern "C" fn print(data: *const c_void,
    target: *const native_throwable_print_abi::PrintStreamOrWriter)
    -> native_throwable_print_abi::CallResult {
    native_throwable_print_abi::native_throwable_print_exception(
        node_readout(&*data.cast::<ForwardedCause>()), target)
}
