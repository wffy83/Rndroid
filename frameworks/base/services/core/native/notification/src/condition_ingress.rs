// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NMS BinderService.notifyConditions: parcel validation, provider token, caller identity,
//! then one post to the existing WorkerHandler.  The condition registry remains owned by
//! ConditionProviders; this module neither stores conditions nor creates another queue.

#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

use crate::notification_manager_service::condition_providers::{ServiceInfo, ServiceState};
use binder::{ExceptionCode, SpIBinder, Status};
use native_framework::native_handler_runtime::{
    CallbackFailure, Handler, HandlerError, MessageOptions, TypedEventDispatcher, TypedHandler,
};
use native_framework::native_notification_condition::Condition;
use native_notification_manager_aidl::aidl::android::app::nativenotification::NativeCondition::NativeCondition;
use native_package_manager_internal_client::PackageManagerInternal;
use native_framework::native_uri::StringUri;
use std::sync::Arc;

struct PostedConditions {
    providers: Arc<ServiceState>,
    package: Option<String>,
    info: Arc<ServiceInfo>,
    conditions: Option<Vec<Option<Condition>>>,
}

struct ConditionDispatch;
impl TypedEventDispatcher<PostedConditions> for ConditionDispatch {
    fn dispatch(&self, event: PostedConditions) {
        self.try_dispatch(event)
            .expect("NMS notifyConditions WorkerHandler callback failed");
    }

    fn try_dispatch(&self, event: PostedConditions) -> Result<(), CallbackFailure> {
        event
            .providers
            .notify_conditions(event.package.as_deref(), event.info, event.conditions)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
    }
}

fn wire_string(value: &[i32]) -> binder::Result<Vec<u16>> {
    value
        .iter()
        .map(|unit| {
            u16::try_from(*unit).map_err(|_| {
                Status::new_exception_str(
                    ExceptionCode::BAD_PARCELABLE,
                    Some("Condition UTF-16 unit is outside char range"),
                )
            })
        })
        .collect()
}

fn read_condition(value: &NativeCondition) -> binder::Result<Condition> {
    // Java Condition.CREATOR constructs/validates each non-null element while reading the
    // Binder parcel, before BinderService's token and permission checks.  Preserve that cut.
    let id = StringUri::parse_utf16(wire_string(&value.idUtf16)?);
    let summary = wire_string(&value.summaryUtf16)?;
    let line1 = value.line1Utf16.as_deref().map(wire_string).transpose()?;
    let line2 = value.line2Utf16.as_deref().map(wire_string).transpose()?;
    Condition::new(
        Some(id),
        Some(summary),
        line1,
        line2,
        value.icon,
        value.state,
        value.flags,
    )
    .map_err(|message| Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT, Some(&message)))
}

/// Paired NMS Binder ingress. `worker` is the same NMS WorkerHandler created on the SystemServer
/// main Looper; `package_manager` is its original LocalServices field, not a new PM query owner.
pub(in crate::notification_manager_service) struct ConditionIngress {
    providers: Arc<ServiceState>,
    package_manager: Option<PackageManagerInternal>,
    worker: TypedHandler<PostedConditions>,
}

impl ConditionIngress {
    pub(in crate::notification_manager_service) fn new(
        providers: Arc<ServiceState>,
        package_manager: Option<PackageManagerInternal>,
        worker: &Handler,
    ) -> Self {
        Self {
            providers,
            package_manager,
            worker: worker.typed(Arc::new(ConditionDispatch)),
        }
    }

    /// Runs under the Binder caller identity.  A null token fails before a null/foreign
    /// package; system/phone/root bypass only the package check, not the token check.
    pub(in crate::notification_manager_service) fn notify_conditions(
        &self,
        package: Option<&str>,
        provider: Option<&SpIBinder>,
        input: Option<&[Option<NativeCondition>]>,
    ) -> binder::Result<()> {
        let conditions = input
            .map(|values| {
                values
                    .iter()
                    .map(|value| value.as_ref().map(read_condition).transpose())
                    .collect::<binder::Result<Vec<_>>>()
            })
            .transpose()?;
        let info = self.providers.check_service_token_binder(provider)?;
        let calling_uid = native_framework::native_binder_process::calling_uid() as i32;
        let app_id = native_framework::native_user_handle::get_app_id(calling_uid);
        if calling_uid != 0 && app_id != 1000 && app_id != 1001 {
            let package_manager = self.package_manager.as_ref().ok_or_else(|| {
                Status::new_exception_str(
                    ExceptionCode::NULL_POINTER,
                    Some("NotificationManagerService PackageManagerInternal is null"),
                )
            })?;
            if !package_manager.is_same_app(
                package,
                calling_uid,
                native_framework::native_user_handle::get_user_id(calling_uid),
            )? {
                return Err(Status::new_exception_str(
                    ExceptionCode::SECURITY,
                    Some(&format!(
                        "Package {} is not owned by uid {calling_uid}",
                        package.unwrap_or("null")
                    )),
                ));
            }
        }
        let event = PostedConditions {
            providers: self.providers.clone(),
            package: package.map(str::to_owned),
            info,
            conditions,
        };
        match self.worker.send(event, MessageOptions::default()) {
            // Handler.post's boolean is ignored by the original Binder method.
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(error)) => Err(
                native_framework::native_binder_death::failure::callback_failure_to_status(error),
            ),
            Err(error) => Err(Status::new_exception_str(
                ExceptionCode::ILLEGAL_STATE,
                Some(&error.to_string()),
            )),
        }
    }
}
