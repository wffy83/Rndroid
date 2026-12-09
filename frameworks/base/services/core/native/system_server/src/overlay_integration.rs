// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Connections from the original OMS to AMS, Package and ATMS.

use binder::{ExceptionCode, Status, StatusCode};
use crate::native_activity_manager_runtime::{
    broadcast::{BroadcastPayload, BroadcastPayloadFilter, BroadcastQueueAuthority},
    permission::ActivityManagerPermissionAuthority,
    process::ProcessListAuthority,
    user_controller::{ActivityManagerIncomingUserError, UserControllerAuthority},
};
use crate::native_activity_task_manager::ActivityTaskManagerAuthority;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerError, MessageOptions,
    TypedEventDispatcher, TypedHandler};
use native_framework::native_intent::{Intent, ParcelledIntent};
use crate::overlay_resources::{OverlayManagerResourcesAuthority, OverlayPackageReconciliation, OverlayServiceEffects};
use crate::native_package_service::PackageOverlayFactsSource;
use std::{fmt, sync::Arc};

const ACTION_OVERLAY_CHANGED: &str = "android.intent.action.OVERLAY_CHANGED";

struct OverlayEffects {
    users: Arc<UserControllerAuthority>,
    permission: Arc<ActivityManagerPermissionAuthority>,
    foreground: TypedHandler<OverlayPackageReconciliation>,
}

impl OverlayServiceEffects for OverlayEffects {
    fn resolve_user(&self, pid: i32, uid: u32, user: i32, operation: &str) -> binder::Result<u32> {
        let user = self.users.handle_incoming_user_for_activity_manager(pid, uid, user,
            false, true, Some(operation), None).map_err(|error| match error {
            ActivityManagerIncomingUserError::Security(message) =>
                Status::new_exception_str(ExceptionCode::SECURITY, Some(&message)),
            ActivityManagerIncomingUserError::IllegalArgument(message) =>
                Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT, Some(&message)),
            ActivityManagerIncomingUserError::Unavailable(message) => illegal_state(message),
        })?;
        u32::try_from(user).map_err(|_| Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT,
            Some("OverlayManager requires a concrete user")))
    }

    fn has_change_overlay_packages(&self, pid: i32, uid: u32) -> binder::Result<bool> {
        self.permission.check_permission(Some("android.permission.CHANGE_OVERLAY_PACKAGES"), pid, uid as i32)
            .map_err(illegal_state)
    }

    fn post_overlay_update(&self, update: OverlayPackageReconciliation) -> binder::Result<()> {
        match self.foreground.send(update, MessageOptions::default()) {
            Ok(()) => Ok(()),
            Err(HandlerError::CallbackFailed(error)) => Err(
                native_framework::native_binder_death::failure::callback_failure_to_status(error)),
            Err(error) => Err(illegal_state(error.to_string())),
        }
    }
}

struct UpdateDispatcher {
    package: PackageOverlayFactsSource,
    processes: ProcessListAuthority,
    broadcasts: BroadcastQueueAuthority,
    tasks: Arc<ActivityTaskManagerAuthority>,
}

struct OverlayVisibility {
    package: PackageOverlayFactsSource,
    target: String,
    user_id: u32,
}

impl fmt::Debug for OverlayVisibility {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("OverlayVisibility").field("target", &self.target).field("user_id", &self.user_id).finish()
    }
}

impl BroadcastPayloadFilter for OverlayVisibility {
    fn filter_for_receiver(&self, receiving_uid: u32, payload: &BroadcastPayload)
        -> Result<Option<BroadcastPayload>, String> {
        self.package.filter_overlay_broadcast_access(&self.target, receiving_uid as i32, self.user_id)
            .map(|filtered| (!filtered).then(|| payload.clone()))
    }
}

fn callback_status(error: Status) -> CallbackFailure {
    native_framework::native_binder_death::failure::status_to_callback_failure(error)
}

fn illegal_state(message: String) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(&message))
}

impl UpdateDispatcher {
    fn deliver_change(&self, target: String, user_id: u32) -> Result<(), CallbackFailure> {
        use binder::{binder_impl::Parcel, Parcelable};
        use native_framework::native_bundle::{Bundle, BundleWriteEntry, BundleWriteValue};
        let mut intent = Intent::with_action(ACTION_OVERLAY_CHANGED);
        intent.set_data_uri(Some(format!("package:{target}")));
        intent.flags = 0x0400_0000; // FLAG_RECEIVER_REGISTERED_ONLY_BEFORE_BOOT
        let extras = Bundle::from_original_typed_entries(&[
            BundleWriteEntry { key: "android.intent.extra.PACKAGE_NAME", value: BundleWriteValue::String(Some(&target)) },
            BundleWriteEntry { key: "android.intent.extra.USER_ID", value: BundleWriteValue::Integer(user_id as i32) },
        ])?;
        let mut parcel = Parcel::new();
        ParcelledIntent { value: intent.clone(), extras: Some(extras), ..Default::default() }
            .write_to_parcel(&mut parcel.borrowed()).map_err(|status| callback_status(status.into()))?;
        let payload = BroadcastPayload(parcel.marshal().map_err(|status| callback_status(status.into()))?);
        let visibility = Arc::new(OverlayVisibility { package: self.package.clone(), target, user_id });
        self.broadcasts.broadcast_intent_with_payload_from_local_service(intent, payload,
            Some(visibility), Vec::new(), user_id as i32, None)
            .map(|_| ()).map_err(CallbackFailure::new)
    }
}

impl TypedEventDispatcher<OverlayPackageReconciliation> for UpdateDispatcher {
    fn dispatch(&self, _: OverlayPackageReconciliation) { unreachable!("H uses fallible dispatch") }

    fn try_dispatch(&self, update: OverlayPackageReconciliation) -> Result<(), CallbackFailure> {
        let targets = update.overlay.affected_targets;
        let Some(first_target) = targets.first() else { return Ok(()); };
        let user_id = first_target.user_id;
        let client = native_framework::native_package_client::NativePackageClient::connect().map_err(callback_status)?
            .ok_or_else(|| callback_status(StatusCode::NAME_NOT_FOUND.into()))?;
        self.processes.schedule_application_resources_changed(&client, &update.package.updated_packages, user_id)?;
        if update.package.updated_packages.contains("android") {
            self.tasks.update_framework_asset_configuration().map_err(CallbackFailure::new)?;
        }
        for target in targets { self.deliver_change(target.package_name, target.user_id)?; }
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)] // Original SystemServer composition inputs.
pub(super) fn publish(authority: Arc<OverlayManagerResourcesAuthority>, package: PackageOverlayFactsSource,
    foreground: &Handler, users: Arc<UserControllerAuthority>, permission: Arc<ActivityManagerPermissionAuthority>,
    processes: ProcessListAuthority, broadcasts: BroadcastQueueAuthority, tasks: Arc<ActivityTaskManagerAuthority>)
    -> Result<(), StatusCode> {
    let dispatcher = Arc::new(UpdateDispatcher { package: package.clone(), processes, broadcasts, tasks });
    let effects = Arc::new(OverlayEffects { users, permission, foreground: foreground.clone().typed(dispatcher) });
    crate::overlay_resources::publish_overlay_service(authority, package, effects)
}
