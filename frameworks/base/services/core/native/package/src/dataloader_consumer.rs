// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Package-owned service resolution consumed by DataLoaderManager.
//!
//! `DataLoaderManagerService` resolves its explicit `ACTION_LOAD_DATA` component through
//! PackageManager as the Binder caller, then asks the system-context ActiveServices path to bind
//! that component.  This source deliberately exposes only the first resolved component: D03
//! remains responsible for the later system-identity exported/permission check performed by
//! `bindServiceAsUser`.

use super::activity_manager_consumer::ActivityManagerPackageConsumer;
use native_framework::native_intent::{ComponentName, Intent};
use crate::native_package_state::package_list::PER_USER_RANGE;
use crate::native_platform_compat_runtime::ExplicitIntentFilterCompatSource;
use std::sync::{Arc, RwLock};

const ACTION_LOAD_DATA: &str = "android.intent.action.LOAD_DATA";

/// Exact Package-resolved component identity returned to DataLoaderManager.
///
/// This is an ephemeral result from one current Package snapshot. It contains no retained
/// service, Package snapshot, caller-visibility decision, or D03 bind authority.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageDataLoaderComponent {
    package_name: String,
    class_name: String,
}

impl PackageDataLoaderComponent {
    /// Package owning the resolved service.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    /// Fully-qualified class name of the resolved service.
    pub fn class_name(&self) -> &str {
        &self.class_name
    }
}

/// Package's live explicit-service resolver for DataLoaderManager.
///
/// The source reuses the one `ActivityManagerPackageConsumer` attached during Package/AMS
/// composition. Every call therefore obtains the current Package snapshot and the live User
/// direct-boot state; it never keeps a second component or Package-state cache.
#[derive(Clone)]
pub struct PackageDataLoaderResolver {
    services: Arc<ActivityManagerPackageConsumer>,
    explicit_intent_filter_compat: Arc<ExplicitIntentFilterCompatSlot>,
}

/// Package's write-once PlatformCompat source for component intent-filter enforcement.
///
/// The slot retains only the real live source handle. It never caches a target SDK, bypass, or
/// compat decision, so each candidate query still observes current PlatformCompat overrides.
pub(super) struct ExplicitIntentFilterCompatSlot {
    source: RwLock<Option<Arc<dyn ExplicitIntentFilterCompatSource>>>,
}

impl ExplicitIntentFilterCompatSlot {
    pub(super) fn new() -> Self {
        Self {
            source: RwLock::new(None),
        }
    }

    pub(super) fn attach(&self, source: Arc<dyn ExplicitIntentFilterCompatSource>) -> Result<(), String> {
        let mut slot = self.source.write().map_err(|_| {
            "Package explicit-intent Compat slot lock poisoned".to_owned()
        })?;
        if slot.is_some() {
            return Err(
                "Package explicit-intent Compat source was attached more than once"
                    .to_owned(),
            );
        }
        *slot = Some(source);
        Ok(())
    }

    pub(super) fn source(&self) -> Result<Arc<dyn ExplicitIntentFilterCompatSource>, String> {
        self.source
            .read()
            .map_err(|_| "Package explicit-intent Compat slot lock poisoned".to_owned())?
            .clone()
            .ok_or_else(|| {
                "Package explicit-intent resolution requires the reconciled PlatformCompat source"
                    .to_owned()
            })
    }
}

impl PackageDataLoaderResolver {
    /// Builds the resolver from Package's already attached single ActivityManager consumer.
    pub(super) fn new(services: Arc<ActivityManagerPackageConsumer>,
        explicit_intent_filter_compat: Arc<ExplicitIntentFilterCompatSlot>) -> Self {
        Self { services, explicit_intent_filter_compat }
    }

    /// Resolves one explicit `ACTION_LOAD_DATA` service as the original DataLoader Binder caller.
    ///
    /// `calling_user_id` must be the user encoded in `calling_uid`; rejecting a mismatched pair
    /// prevents a bridge from substituting a host-derived user. Package applies normal
    /// package/component enabled state, direct-boot, instant-app, and AppsFilter visibility
    /// rules. The Binder PID is deliberately absent because API-34's PackageManager query uses
    /// only the caller UID/user. Like `queryIntentServicesAsUser`, this returns the first
    /// explicit candidate and leaves the later system-context exported/permission enforcement to
    /// D03's bind path.
    pub fn resolve_data_loader_service(
        &self,
        requested_package_name: &str,
        requested_class_name: &str,
        calling_uid: i32,
        calling_user_id: i32,
    ) -> Result<Option<PackageDataLoaderComponent>, String> {
        if requested_package_name.is_empty() || requested_class_name.is_empty() {
            return Ok(None);
        }
        let (calling_uid, calling_user_id) =
            data_loader_calling_identity(calling_uid, calling_user_id)?;
        // Readiness is intentionally checked before resolution, including candidates that have
        // no manifest filters. This prevents DataLoader from becoming usable before the real
        // PlatformCompat override state is reconciled.
        let explicit_intent_filter_compat = self.explicit_intent_filter_compat.source()?;

        let mut intent = Intent::with_action(ACTION_LOAD_DATA);
        intent.component = Some(ComponentName::new(
            requested_package_name,
            requested_class_name,
        ));
        let Some((service, intent_filter_match)) = self
            .services
            .resolve_explicit_service_with_intent_filter_match(
                &intent,
                calling_user_id,
                calling_uid,
            )?
        else {
            return Ok(None);
        };
        // API-34 only reaches PlatformCompat after an explicit candidate has a manifest
        // intent-filter list. Root/system/same-app bypass remains entirely source-owned, and an
        // unavailable source is deliberately an error rather than a legacy false decision.
        if !explicit_data_loader_candidate_allowed(
            explicit_intent_filter_compat.as_ref(),
            calling_uid,
            service.package_name.as_str(),
            calling_user_id,
            intent_filter_match,
        )? {
            return Ok(None);
        }
        Ok(Some(PackageDataLoaderComponent {
            package_name: service.component.package_name().to_owned(),
            class_name: service.component.class_name().to_owned(),
        }))
    }
}

/// Validates the Binder-derived caller identity before Package performs any resolution.
///
/// The user is not an independently caller-selectable query parameter in
/// `DataLoaderManagerService`: it is `UserHandle.getCallingUserId()`. Keeping the conversion in
/// this small Package helper makes a host adapter unable to substitute another user's visibility
/// context.
fn data_loader_calling_identity(
    calling_uid: i32,
    calling_user_id: i32,
) -> Result<(u32, u32), String> {
    let calling_uid = u32::try_from(calling_uid)
        .map_err(|_| "DataLoaderManager received a negative Binder caller UID".to_owned())?;
    let calling_user_id = u32::try_from(calling_user_id).map_err(|_| {
        format!("DataLoaderManager received negative Android user ID {calling_user_id}")
    })?;
    if calling_uid / PER_USER_RANGE != calling_user_id {
        return Err(format!(
            "DataLoaderManager caller UID {calling_uid} does not belong to supplied user {calling_user_id}"
        ));
    }
    Ok((calling_uid, calling_user_id))
}

/// Applies PackageManagerServiceUtils' explicit-component filter rule to one resolved service.
///
/// A candidate with no declared filter remains eligible without consulting PlatformCompat, as in
/// API 34. For a component with filters, the frozen source owns every bypass and target-SDK/
/// override decision. Source failures propagate so callers cannot silently recover legacy access.
fn explicit_data_loader_candidate_allowed(
    compat: &dyn ExplicitIntentFilterCompatSource,
    caller_uid: u32,
    target_package_name: &str,
    target_user_id: u32,
    intent_filter_match: Option<bool>,
) -> Result<bool, String> {
    let Some(intent_filter_match) = intent_filter_match else {
        return Ok(true);
    };
    let target_user_id = i32::try_from(target_user_id).map_err(|_| {
        format!("DataLoader target Android user {target_user_id} exceeds PlatformCompat transport")
    })?;
    let enforce = compat
        .should_enforce_explicit_intent_filter(caller_uid, target_package_name, target_user_id)
        .map_err(|error| {
            format!(
                "PlatformCompat explicit-intent decision failed for DataLoader target {target_package_name:?}: {error}"
            )
        })?;
    Ok(!enforce || intent_filter_match)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    struct TestCompat {
        answer: Result<bool, String>,
        calls: Mutex<Vec<(u32, String, i32)>>,
    }

    impl ExplicitIntentFilterCompatSource for TestCompat {
        fn should_enforce_for_application(&self, _: &crate::native_platform_compat_runtime::CompatApplication)
            -> Result<bool, String> {
            self.answer.clone()
        }
        fn should_enforce_explicit_intent_filter(
            &self,
            caller_uid: u32,
            target_package_name: &str,
            target_user_id: i32,
        ) -> Result<bool, String> {
            self.calls
                .lock()
                .expect("lock explicit-intent compat calls")
                .push((caller_uid, target_package_name.to_owned(), target_user_id));
            self.answer.clone()
        }
    }

    #[test]
    fn data_loader_resolution_keeps_binder_uid_and_user_together() {
        assert_eq!(
            data_loader_calling_identity(1_010_042, 10),
            Ok((1_010_042, 10))
        );
        assert!(data_loader_calling_identity(1_010_042, 0).is_err());
        assert!(data_loader_calling_identity(-1, 0).is_err());
        assert!(data_loader_calling_identity(1_000, -1).is_err());
    }

    #[test]
    fn explicit_intent_filter_gate_is_source_owned_and_fail_closed() {
        let compat = TestCompat {
            answer: Ok(true),
            calls: Mutex::new(Vec::new()),
        };
        assert!(explicit_data_loader_candidate_allowed(
            &compat,
            1_010_043,
            "com.example.loader",
            10,
            None,
        )
        .unwrap());
        assert!(compat.calls.lock().unwrap().is_empty());
        assert!(explicit_data_loader_candidate_allowed(
            &compat,
            1_010_043,
            "com.example.loader",
            10,
            Some(true),
        )
        .unwrap());
        assert!(!explicit_data_loader_candidate_allowed(
            &compat,
            1_010_043,
            "com.example.loader",
            10,
            Some(false),
        )
        .unwrap());
        assert_eq!(
            compat.calls.lock().unwrap().as_slice(),
            &[
                (1_010_043, "com.example.loader".to_owned(), 10),
                (1_010_043, "com.example.loader".to_owned(), 10),
            ]
        );

        let failed = TestCompat {
            answer: Err("not reconciled".to_owned()),
            calls: Mutex::new(Vec::new()),
        };
        assert!(explicit_data_loader_candidate_allowed(
            &failed,
            1_010_043,
            "com.example.loader",
            10,
            Some(false),
        )
        .is_err());
    }

    #[test]
    fn explicit_intent_filter_source_is_write_once_and_missing_is_not_ready() {
        let slot = ExplicitIntentFilterCompatSlot::new();
        assert!(slot.source().is_err());
        let compat: Arc<dyn ExplicitIntentFilterCompatSource> = Arc::new(TestCompat {
            answer: Ok(false),
            calls: Mutex::new(Vec::new()),
        });
        slot.attach(Arc::clone(&compat)).unwrap();
        assert!(!slot
            .source()
            .unwrap()
            .should_enforce_explicit_intent_filter(1_010_043, "com.example.loader", 10)
            .unwrap());
        assert!(slot.attach(compat).is_err());
    }
}
