// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native Framework client for ShortcutManager.

#![allow(missing_docs)]

#[allow(dead_code)]
#[path = "wire.rs"]
mod wire;

#[cfg(target_os = "android")]
use {native_intent as original_intent, native_intent_sdk_owner as original_intent_owner,
    native_uri as original_uri};

use binder::{
    BinderFeatures, ExceptionCode, Interface, Status, StatusCode, Strong,
};
use native_shortcut_service_aidl::aidl::com::android::server::pm::nativeshortcut::{
    INativePinItemRequest::INativePinItemRequest,
    INativePinResultCallback::{BnNativePinResultCallback, INativePinResultCallback},
    INativeShortcut::INativeShortcut,
};
use native_shortcut_state::{
    IntentSpec, MutationResult, PinRequest, PublisherMutation, PublisherMutationKind,
    ShareShortcut, ShortcutInfo, ShortcutQuery, UsageLimit,
};
use std::sync::Arc;

pub const SHORTCUT_SERVICE_NAME: &str = "shortcut";

/// ShortcutManager's final mService. Constructor null remains null; death does not reconnect.
#[derive(Clone)]
pub struct NativeShortcutClient {
    service: Option<Strong<dyn INativeShortcut>>,
}

impl NativeShortcutClient {
    pub fn new(service: Strong<dyn INativeShortcut>) -> Self {
        Self::from_nullable(Some(service))
    }

    pub fn from_nullable(service: Option<Strong<dyn INativeShortcut>>) -> Self {
        Self { service }
    }

    pub fn connect() -> binder::Result<Self> {
        binder::get_interface::<dyn INativeShortcut>(SHORTCUT_SERVICE_NAME)
            .map(Self::new).map_err(Status::from)
    }

    /// Borrow the same constructor field, without lookup, death reset, or replacement.
    /// The Framework API consumer produces its original null dereference at the call site.
    pub fn cached_service(&self) -> Option<&Strong<dyn INativeShortcut>> {
        self.service.as_ref()
    }


    pub fn mutate(&self, mutation: &PublisherMutation) -> binder::Result<MutationResult> {
        let kind = match mutation.kind {
            PublisherMutationKind::SetDynamic => wire::MUTATION_SET_DYNAMIC,
            PublisherMutationKind::AddDynamic => wire::MUTATION_ADD_DYNAMIC,
            PublisherMutationKind::Update => wire::MUTATION_UPDATE,
            PublisherMutationKind::PushDynamic => wire::MUTATION_PUSH_DYNAMIC,
            PublisherMutationKind::RemoveDynamic => wire::MUTATION_REMOVE_DYNAMIC,
            PublisherMutationKind::RemoveAllDynamic => wire::MUTATION_REMOVE_ALL_DYNAMIC,
            PublisherMutationKind::Disable => wire::MUTATION_DISABLE,
            PublisherMutationKind::Enable => wire::MUTATION_ENABLE,
            PublisherMutationKind::RemoveLongLived => wire::MUTATION_REMOVE_LONG_LIVED,
        };
        let mutation = wire::mutation_to_aidl(mutation, kind).map_err(wire_status)?;
        let result = self.call(|service| service.r#mutate(&mutation))?;
        wire::mutation_result_from_aidl(&result).map_err(wire_status)
    }

    pub fn query_publisher(
        &self,
        query: &ShortcutQuery,
        kind: i32,
    ) -> binder::Result<Vec<ShortcutInfo>> {
        let query = wire::query_to_aidl(query, kind).map_err(illegal_argument)?;
        self.call(|service| service.r#query(&query))?
            .iter()
            .map(wire::shortcut_from_aidl)
            .collect::<Result<_, _>>()
            .map_err(wire_status)
    }

    pub fn get_share_targets(
        &self,
        calling_package: &str,
        filter: &IntentSpec,
        user_id: u32,
    ) -> binder::Result<Vec<ShareShortcut>> {
        let filter = wire::intent_to_aidl(filter);
        let user_id = wire::signed(user_id, "userId").map_err(illegal_argument)?;
        self.call(|service| service.r#getShareTargets(calling_package, &filter, user_id))?
            .iter()
            .map(|value| {
                Ok(ShareShortcut {
                    shortcut: wire::shortcut_from_aidl(&value.r#shortcut)?,
                    target_component: wire::component_from_aidl(&value.r#targetComponent)?,
                })
            })
            .collect::<Result<_, native_shortcut_state::ShortcutError>>()
            .map_err(wire_status)
    }

    pub fn is_sharing_shortcut(
        &self,
        calling_package: &str,
        package_name: &str,
        shortcut_id: &str,
        filter: &IntentSpec,
        user_id: u32,
    ) -> binder::Result<bool> {
        let filter = wire::intent_to_aidl(filter);
        let user_id = wire::signed(user_id, "userId").map_err(illegal_argument)?;
        self.call(|service| {
            service.r#isSharingShortcut(
                user_id,
                calling_package,
                package_name,
                shortcut_id,
                &filter,
            )
        })
    }

    pub fn has_share_targets(
        &self,
        calling_package: &str,
        package_to_check: &str,
        user_id: u32,
    ) -> binder::Result<bool> {
        let user_id = wire::signed(user_id, "userId").map_err(illegal_argument)?;
        self.call(|service| service.r#hasShareTargets(calling_package, package_to_check, user_id))
    }

    pub fn report_shortcut_used(
        &self,
        package_name: &str,
        shortcut_id: &str,
        user_id: u32,
    ) -> binder::Result<()> {
        let user_id = wire::signed(user_id, "userId").map_err(illegal_argument)?;
        self.call(|service| service.r#reportShortcutUsed(package_name, shortcut_id, user_id))
    }

    pub fn usage_limit(&self, package_name: &str, user_id: u32) -> binder::Result<UsageLimit> {
        let user_id = wire::signed(user_id, "userId").map_err(illegal_argument)?;
        let value = self.call(|service| service.r#getUsageLimit(package_name, user_id))?;
        Ok(UsageLimit {
            max_shortcuts_per_activity: wire::optional_unsigned(
                value.r#maxShortcutCountPerActivity,
                "max shortcuts per activity",
            )
            .map_err(illegal_state)?,
            max_shortcuts_per_app: wire::optional_unsigned(
                value.r#maxShortcutCountPerApp,
                "max shortcuts per app",
            )
            .map_err(illegal_state)?,
            max_updates_per_interval: wire::optional_unsigned(
                value.r#maxUpdatesPerInterval,
                "max updates",
            )
            .map_err(illegal_state)?,
            remaining_call_count: wire::optional_unsigned(
                value.r#remainingCallCount,
                "remaining calls",
            )
            .map_err(illegal_state)?,
            reset_time_millis: value.r#rateLimitResetTimeMillis,
            icon_max_width: wire::optional_unsigned(value.r#iconMaxWidth, "icon width")
                .map_err(illegal_state)?,
            icon_max_height: wire::optional_unsigned(value.r#iconMaxHeight, "icon height")
                .map_err(illegal_state)?,
        })
    }

    pub fn request_pin(
        &self,
        request: &PinRequest,
        callback: Option<Arc<dyn ClientPinResultCallback>>,
    ) -> binder::Result<bool> {
        let request = wire::pin_to_aidl(request).map_err(wire_status)?;
        let callback = callback.map(|callback| {
            BnNativePinResultCallback::new_binder(
                ClientPinResult { callback },
                BinderFeatures::default(),
            )
        });
        self.call(|service| service.r#requestPinShortcut(&request, callback.as_ref()))
    }

    pub fn create_pin_result_request(
        &self,
        request: &PinRequest,
    ) -> binder::Result<Option<NativePinItemRequest>> {
        let request = wire::pin_to_aidl(request).map_err(wire_status)?;
        Ok(self
            .call(|service| service.r#createShortcutResultIntent(&request))?
            .map(|remote| NativePinItemRequest { remote }))
    }

    pub fn is_request_pin_item_supported(
        &self,
        user_id: u32,
        request_type: i32,
    ) -> binder::Result<bool> {
        let user_id = wire::signed(user_id, "userId").map_err(illegal_argument)?;
        self.call(|service| service.r#isRequestPinItemSupported(user_id, request_type))
    }

    fn call<T>(
        &self,
        call: impl FnOnce(&Strong<dyn INativeShortcut>) -> binder::Result<T>,
    ) -> binder::Result<T> {
        // Unconsumed raw Rust APIs cannot pretend a null mService is a dead remote endpoint.
        let service = self.service.as_ref().ok_or(StatusCode::UNEXPECTED_NULL)?;
        call(service)
    }
}

pub trait ClientPinResultCallback: Send + Sync {
    fn on_pin_result(&self, accepted: bool);
}

struct ClientPinResult {
    callback: Arc<dyn ClientPinResultCallback>,
}

impl Interface for ClientPinResult {}

impl INativePinResultCallback for ClientPinResult {
    fn r#onPinResult(&self, accepted: bool) -> binder::Result<()> {
        self.callback.on_pin_result(accepted);
        Ok(())
    }
}

pub struct NativePinItemRequest {
    remote: Strong<dyn INativePinItemRequest>,
}

impl NativePinItemRequest {
    pub fn is_valid(&self) -> binder::Result<bool> {
        self.remote.r#isValid()
    }

    pub fn accept(&self, options: Option<&IntentSpec>) -> binder::Result<bool> {
        let options = options.map(wire::intent_to_aidl);
        self.remote.r#accept(options.as_ref())
    }
}

fn illegal_argument(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT, Some(message.into()))
}

fn illegal_state(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message.into()))
}

fn wire_status(error: native_shortcut_state::ShortcutError) -> Status {
    match error {
        native_shortcut_state::ShortcutError::InvalidArgument(message) => illegal_argument(message),
        other => native_binder_death::failure::callback_failure_to_status(other.into_callback_failure()),
    }
}
