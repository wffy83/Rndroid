// Copyright (C) 2016 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! The original IRemoteCallback acknowledgement retained by WallpaperConnection.
//! UserController's existing Native protocol omits the unused Bundle argument;
//! keep its same callback object, rather than allocate/reinterpret another Binder.
use binder::{SpIBinder,Strong};
use native_framework::native_activity_manager_component_aidl::aidl::android::app::nativeactivitymanager::
    INativeUserSwitchReply::INativeUserSwitchReply;
use native_handler_runtime::CallbackFailure;

#[derive(Clone)]
pub(super) enum Reply {
    Original(SpIBinder),
    UserSwitch(Strong<dyn INativeUserSwitchReply>),
}
impl Reply {
    pub fn send(&self)->Result<(),CallbackFailure> {
        let result=match self {
            Self::Original(binder)=>native_framework::native_remote_callback::from_binder(binder.clone())
                .and_then(|callback|callback.send_result(None)),
            Self::UserSwitch(reply)=>reply.acknowledge(),
        };
        result.map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)
    }
}
