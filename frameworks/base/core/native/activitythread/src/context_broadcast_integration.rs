// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityThread.java
// Copyright (C) 2006 The Android Open Source Project

//! The ContextImpl backreference to the same ActivityThread ActivityManager connection.
//! C operations keep allocation, request assembly and exceptions in their original images.
use super::{ActivityManagerConnection, BroadcastResult, SendBroadcastOptions, SendBroadcastRequest};
use native_context_abi::{ContextOrderedBroadcastArgs, ContextOrderedBroadcastSender};
use native_application_abi::Reference;
use std::{ffi::c_void, sync::Arc};

fn broadcast_status(status: Arc<binder::Status>) -> native_handler_runtime::CallbackFailure {
    let status = Arc::try_unwrap(status).unwrap_or_else(|status| {
        let copy = binder::Status::from_ndk_fields(status.exception_code() as i32,
            status.raw_transaction_error(), status.service_specific_error(),
            Some(&status.exception_message()), status.transaction_request_size());
        match status.local_exception() {
            Some(original) => copy.with_local_exception(original.clone()),
            None => copy,
        }
    });
    // ContextImpl catches RemoteException only, then rethrows from SystemServer. The
    // exception lease/producer classification, not the Rust error variant name, is decisive.
    let status = if native_binder_death::is_remote_aidl_exception_status(&status) {
        native_binder_death::remote_exception::rethrow_from_system_server(status)
    } else { status };
    native_binder_death::failure::status_to_callback_failure(status)
}

impl super::BroadcastSendError {
    /// Original ContextImpl broadcast catch/rethrow, retaining the same Binder exception and
    /// its producer-owned CF. Resident callers use this same owner conversion as the SDK.
    pub fn into_callback_failure(self) -> native_handler_runtime::CallbackFailure {
        match self {
            Self::RemoteFromSystemServer(status) | Self::Exception(status) => broadcast_status(status),
            error => native_handler_runtime::CallbackFailure::new(error),
        }
    }
}

pub(super) fn sender(manager: &ActivityManagerConnection) -> ContextOrderedBroadcastSender {
    unsafe extern "C" fn retain(raw: *const c_void) {
        Arc::increment_strong_count(raw.cast::<ActivityManagerConnection>());
    }
    unsafe extern "C" fn release(raw: *const c_void) {
        drop(Arc::from_raw(raw.cast::<ActivityManagerConnection>()));
    }
    unsafe extern "C" fn send(raw: *const c_void, arguments: *const ContextOrderedBroadcastArgs)
        -> *mut c_void {
        let arguments = &*arguments;
        let request = SendBroadcastRequest {
            calling_package: arguments.calling_package.read().expect("Context package").to_owned(),
            calling_feature_id: arguments.attribution_tag.read().map(str::to_owned),
            intent: crate::native_intent::Intent {
                action: arguments.action.read().map(str::to_owned), flags: arguments.flags,
                package_name: arguments.package_name.read().map(str::to_owned),
                component: arguments.component_package.read().map(|package|
                    crate::native_intent::ComponentName::new(package,
                        arguments.component_class.read().expect("paired ComponentName class"))),
                extra_app_widget_id: arguments.has_app_widget_id.then_some(arguments.app_widget_id),
                extra_app_widget_ids: arguments.has_app_widget_ids.then(|| {
                    if arguments.app_widget_ids_is_null { None } else {
                        Some(Arc::new(if arguments.app_widget_ids_length == 0 { Vec::new() } else {
                            std::slice::from_raw_parts(arguments.app_widget_ids, arguments.app_widget_ids_length).to_vec()
                        }))
                    }
                }),
                extra_device_type: arguments.has_device_type.then_some(arguments.device_type),
                extra_is_active: arguments.has_is_active.then_some(arguments.is_active),
                extra_realtime_ns: arguments.has_realtime_ns.then_some(arguments.realtime_ns),
                extra_automatic_zen_rule_id: arguments.automatic_zen_rule_id.read().map(str::to_owned),
                extra_input_method_id: arguments.input_method_id.read().map(str::to_owned),
                extra_from_foreground_app: arguments.has_from_foreground_app
                    .then_some(arguments.from_foreground_app),
                extra_automatic_zen_rule_status: arguments.has_automatic_zen_rule_status
                    .then_some(arguments.automatic_zen_rule_status),
                ..Default::default()
            },
            owner_payload: Vec::new(), resolved_type: None,
            required_permissions: arguments.receiver_permission.read().map(str::to_owned)
                .into_iter().collect(),
            excluded_permissions: Vec::new(), excluded_packages: Vec::new(), app_op: None,
            options: SendBroadcastOptions {
                delivery_group_policy: if arguments.has_delivery_options {
                    arguments.delivery_group_policy
                } else { 0 },
                defer_until_active: arguments.has_delivery_options && arguments.defer_until_active,
                interactive: arguments.has_delivery_options && arguments.interactive,
                maximum_target_sdk: arguments.maximum_target_sdk,
                ..SendBroadcastOptions::default()
            }, result_to: None,
            initial_result: BroadcastResult { code: arguments.initial_code, ..Default::default() },
            ordered: arguments.ordered, sticky: false, user_id: arguments.user_id,
            broadcast_allow_list: None, timeout_exempt: false, share_identity: false,
        };
        match (*raw.cast::<ActivityManagerConnection>()).send_broadcast(request) {
            // ContextImpl ignores the returned AMS disposition; it does not imply delivery.
            Ok(_) => std::ptr::null_mut(),
            Err(error) => error.into_callback_failure().into_owned_handle(),
        }
    }
    ContextOrderedBroadcastSender { owner: unsafe { Reference::from_raw_parts(
        Arc::into_raw(Arc::new(manager.clone())).cast(), retain, release,
    ) }, send }
}
