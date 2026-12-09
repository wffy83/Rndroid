// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! OverlayManagerService's original Binder and FgThread notification boundary.

use crate::overlay_resources::{OverlayIdentifier, OverlayManagerResourcesAuthority, OverlayPackageReconciliation, PersistedOverlay};
use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode, FIRST_CALL_TRANSACTION};
use binder::{ExceptionCode, Interface, Status, StatusCode};
use native_framework::native_binder_process::{BinderCallingIdentity, BinderTransactionContext};
use native_framework::native_log_output::{error_record, warning_record, SYSTEM};
use crate::native_package_service::PackageOverlayFactsSource;
use std::sync::{Arc, Once};

const GET_OVERLAY_INFOS_FOR_TARGET: TransactionCode = FIRST_CALL_TRANSACTION + 1;
const GET_OVERLAY_INFO: TransactionCode = FIRST_CALL_TRANSACTION + 2;
const SET_ENABLED_EXCLUSIVE_IN_CATEGORY: TransactionCode = FIRST_CALL_TRANSACTION + 6;

/// Original external authorities needed by the runtime OverlayManager Binder.
pub trait OverlayServiceEffects: Send + Sync + 'static {
    /// AMS's handleIncomingUser with the actual PID, UID and requireFull policy.
    fn resolve_user(&self, pid: i32, uid: u32, user: i32, operation: &str) -> binder::Result<u32>;
    /// Original legacy CHANGE_OVERLAY_PACKAGES permission check.
    fn has_change_overlay_packages(&self, pid: i32, uid: u32) -> binder::Result<bool>;
    /// Enqueues the original process resource updates and overlay-changed broadcast on FgThread.
    fn post_overlay_update(&self, update: OverlayPackageReconciliation) -> binder::Result<()>;
}

struct OverlayBinder {
    authority: Arc<OverlayManagerResourcesAuthority>,
    package: PackageOverlayFactsSource,
    effects: Arc<dyn OverlayServiceEffects>,
}

/// Publishes the real OverlayManagerService endpoint over its restored, per-user authority.
pub fn publish_overlay_service(authority: Arc<OverlayManagerResourcesAuthority>,
    package: PackageOverlayFactsSource, effects: Arc<dyn OverlayServiceEffects>) -> Result<(), StatusCode> {
    let service = Binder::new(OverlayBinder { authority, package, effects });
    binder::add_service("overlay", service.as_binder())
}

fn illegal_state(error: String) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(&error))
}

impl OverlayBinder {
    fn actor_allowed(&self, overlay: &PersistedOverlay, pid: i32, uid: u32) -> binder::Result<bool> {
        if matches!(uid, 0 | 1000) { return Ok(true); }
        let user = overlay.user_id;
        let target = &overlay.target_package_name;
        let Some((debuggable, _, apk)) = self.package.actor_package_state(target, user).map_err(illegal_state)?
            else { return Ok(false); };
        if debuggable { return Ok(true); }
        let callers = self.package.actor_calling_packages(uid as i32).map_err(illegal_state)?;
        if callers.is_empty() { return Ok(false); }
        if callers.contains(target) { return Ok(true); }
        let Some(name) = overlay.target_overlayable_name.as_deref().filter(|name| !name.is_empty()) else {
            return match self.package.target_defines_overlayable(&apk) {
                Ok(false) => self.effects.has_change_overlay_packages(pid, uid),
                Ok(true) | Err(_) => Ok(false),
            };
        };
        let Ok(Some(actor)) = self.package.target_overlayable_actor(&apk, name) else { return Ok(false); };
        if actor.is_empty() { return self.effects.has_change_overlay_packages(pid, uid); }
        let Some(actor) = crate::overlay_resources::policy::actor_package(&self.package, &actor).map_err(illegal_state)?
            else { return Ok(false); };
        Ok(self.package.actor_package_state(&actor, user).map_err(illegal_state)?
            .is_some_and(|(_, system, _)| system) && callers.contains(&actor))
    }

    fn set_enabled_exclusive_in_category(&self, name: String, user: u32, pid: i32, uid: u32) -> binder::Result<bool> {
        let identifier = OverlayIdentifier::new(&name, None).map_err(|why|
            Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT, Some(&why)))?;
        let overlay = self.get_overlay(&identifier, user)?.ok_or_else(||
            Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT,
                Some(&format!("Unable to retrieve overlay information for {name}"))))?;
        if !self.actor_allowed(&overlay, pid, uid)? {
            let target = match overlay.target_overlayable_name.as_deref() {
                Some(overlayable) if !overlayable.is_empty() => format!("{overlayable} in {}", overlay.target_package_name),
                _ => overlay.target_package_name.clone(),
            };
            let message = format!("UID{uid} is not allowed to call setEnabledExclusiveInCategory for {target} for user {user}");
            warning_record(SYSTEM, "OverlayManager", &message);
            return Err(Status::new_exception_str(ExceptionCode::SECURITY, Some(&message)));
        }
        // The framework asset configuration is the reached navigation-mode branch.
        // Per-activity override dispatch must be paired before other targets can mutate live.
        if overlay.target_package_name != crate::overlay_resources::FRAMEWORK_PACKAGE {
            return Err(Status::new_exception_str(ExceptionCode::UNSUPPORTED_OPERATION,
                Some("Per-application overlay activity configuration is not paired")));
        }
        let _identity = BinderCallingIdentity::clear();
        let update = match self.authority.set_enabled_exclusive_in_category(&self.package, user, &identifier) {
            Ok(update) => update,
            Err(error) => {
                warning_record(SYSTEM, "OverlayManager", &format!(
                    "setEnabledExclusiveInCategory failed for {name} user {user}: {error}"));
                return Ok(false);
            }
        };
        if let Some(error) = &update.overlay.persistence_error {
            error_record(SYSTEM, "OverlayManager", &format!("failed to persist overlay state: {error}"));
        }
        if !update.package.updated_packages.is_empty() { self.effects.post_overlay_update(update)?; }
        Ok(true)
    }

    fn get_overlay(&self, identifier: &OverlayIdentifier, user: u32) -> binder::Result<Option<PersistedOverlay>> {
        let state = self.authority.lock().map_err(illegal_state)?;
        Ok(crate::overlay_resources::find_index_optional(&state.records, user, identifier)
            .map(|index| state.records[index].persisted.clone()))
    }

    fn transact(&self, code: TransactionCode, data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>)
        -> binder::Result<()> {
        let operation = match code {
            GET_OVERLAY_INFOS_FOR_TARGET => "getOverlayInfosForTarget",
            GET_OVERLAY_INFO => "getOverlayInfo",
            SET_ENABLED_EXCLUSIVE_IN_CATEGORY => "setEnabledExclusiveInCategory",
            _ => return Err(StatusCode::UNKNOWN_TRANSACTION.into()),
        };
        let name = data.read::<Option<String>>()?;
        let requested_user = data.read::<i32>()?;
        native_framework::native_parcel_owner::enforce_no_data_avail(data)
            .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
        let Some(name) = name else {
            reply.write(&Status::ok())?;
            reply.write(&0_i32)?; // Empty list, null Parcelable, or false.
            return Ok(());
        };
        let caller = BinderTransactionContext::capture();
        let user = self.effects.resolve_user(caller.calling_pid(), caller.calling_uid(), requested_user, operation)?;
        match code {
            GET_OVERLAY_INFOS_FOR_TARGET => {
                let state = self.authority.lock().map_err(illegal_state)?;
                let entries = crate::overlay_resources::records_for_target(&state.records, user, &name);
                reply.write(&Status::ok())?;
                reply.write(&(entries.len() as i32))?;
                for record in entries { write_overlay(reply, Some(&record.persisted))?; }
            },
            GET_OVERLAY_INFO => {
                let id = OverlayIdentifier::new(name, None).map_err(illegal_state)?;
                let result = self.get_overlay(&id, user)?;
                reply.write(&Status::ok())?;
                write_overlay(reply, result.as_ref())?;
            },
            SET_ENABLED_EXCLUSIVE_IN_CATEGORY => {
                let result = self.set_enabled_exclusive_in_category(name, user, caller.calling_pid(), caller.calling_uid())?;
                reply.write(&Status::ok())?;
                reply.write(&i32::from(result))?;
            },
            _ => unreachable!(),
        }
        Ok(())
    }
}

fn write_overlay(reply: &mut BorrowedParcel<'_>, overlay: Option<&PersistedOverlay>) -> Result<(), StatusCode> {
    reply.write(&i32::from(overlay.is_some()))?;
    let Some(overlay) = overlay else { return Ok(()); };
    reply.write(&overlay.identifier.package_name())?;
    reply.write(&overlay.identifier.overlay_name())?;
    reply.write(&overlay.target_package_name)?;
    reply.write(&overlay.target_overlayable_name)?;
    reply.write(&overlay.category)?;
    reply.write(&overlay.base_code_path)?;
    reply.write(&(overlay.state as i32))?;
    reply.write(&(overlay.user_id as i32))?;
    reply.write(&overlay.priority)?;
    reply.write(&i32::from(overlay.mutable))?;
    reply.write(&i32::from(overlay.fabricated))
}

impl Interface for OverlayBinder {}
impl Remotable for OverlayBinder {
    fn get_descriptor() -> &'static str { "android.content.om.IOverlayManager" }

    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe { CLASS = Some(InterfaceClass::new::<Binder<Self>>()); });
        // Once publishes the sole process-lifetime Binder class.
        unsafe { CLASS.expect("IOverlayManager class already initialized") }
    }

    fn on_transact(&self, code: TransactionCode, data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>)
        -> Result<(), StatusCode> {
        if !matches!(code, GET_OVERLAY_INFO | GET_OVERLAY_INFOS_FOR_TARGET | SET_ENABLED_EXCLUSIVE_IN_CATEGORY) {
            return Err(StatusCode::UNKNOWN_TRANSACTION);
        }
        match self.transact(code, data, reply) {
            Ok(()) => Ok(()),
            Err(error) if error.transaction_error() != StatusCode::OK => Err(error.transaction_error()),
            Err(error) => reply.write(&error),
        }
    }

    fn on_dump(&self, file: &std::fs::File, args: &[&std::ffi::CStr]) -> Result<(), StatusCode> {
        Interface::dump(self, file, args)
    }
}
