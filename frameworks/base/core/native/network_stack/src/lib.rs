// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original android.net.NetworkStack permission helper; no network authority is stored here.
use crate::native_context_impl::NativeApplicationContext;
use native_handler_runtime::CallbackFailure;

/// Original checkNetworkStackPermission delegates to the shared module utility.
/// Queries use the actual Context's Binder calling-or-self identity and PM authority.
pub fn check_network_stack_permission(context:&NativeApplicationContext)->Result<(),CallbackFailure>{
    crate::native_network_permission_utils::enforce_network_stack_permission(&mut |permission|{
        // These are the original two immutable ASCII permission String constants
        // emitted by PermissionUtils, not arbitrary external text or a class-name probe.
        let name=String::from_utf16(permission.as_slice()).expect("original ASCII NetworkStack permission");
        context.check_calling_or_self_permission(&name)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    })
}
