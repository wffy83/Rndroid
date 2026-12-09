// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SmsApplication's seven PackageManager component queries on one selected Computer each.
//! Role/AppOps/default-app decisions remain in the APP/Role owners, not Package.

use super::Computer;
use super::super::package_binder::MetadataSources;
use binder::{ExceptionCode, Status};
use native_framework::native_binder_process::BinderTransactionContext;
use native_framework::native_intent::{ComponentKind, Intent};
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
    NativeSmsApplicationComponent::NativeSmsApplicationComponent;
use crate::native_package_state::component_resolver::{ComponentQuery, ComponentResolver,
    MATCH_DIRECT_BOOT_AWARE, MATCH_DIRECT_BOOT_UNAWARE};

fn illegal(message: impl AsRef<str>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message.as_ref()))
}

fn expected_query(action: &str, kind: i32, data_uri: Option<&str>, mime_type: Option<&str>)
    -> binder::Result<ComponentKind> {
    let selected = match (action, kind, data_uri, mime_type) {
        ("android.provider.Telephony.SMS_DELIVER", 0, None, None)
        | ("android.provider.action.DEFAULT_SMS_PACKAGE_CHANGED", 0, None, None)
        | ("android.provider.action.EXTERNAL_PROVIDER_CHANGE", 0, None, None)
        | ("android.provider.Telephony.SIM_FULL", 0, None, None)
        | ("android.provider.Telephony.WAP_PUSH_DELIVER", 0, None,
            Some("application/vnd.wap.mms-message")) => ComponentKind::Receiver,
        ("android.intent.action.RESPOND_VIA_MESSAGE", 1, Some("smsto:"), None) =>
            ComponentKind::Service,
        ("android.intent.action.SENDTO", 2, Some("smsto:"), None) =>
            ComponentKind::Activity,
        _ => return Err(Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT,
            Some("only SmsApplication's seven exact component queries are paired"))),
    };
    Ok(selected)
}

impl Computer {
    // Mirrors one public PackageManager query's independent Intent and caller parameters;
    // bundling them here would create a second Native query contract for this sole consumer.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn sms_application_components(&self, metadata: &MetadataSources,
        action: &str, kind: i32, data_uri: Option<&str>, mime_type: Option<&str>,
        flags: i64, user_id: i32) -> binder::Result<Vec<NativeSmsApplicationComponent>> {
        let kind = expected_query(action, kind, data_uri, mime_type)?;
        let required_flags = i64::from(MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE);
        if flags != required_flags {
            return Err(Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT,
                Some("SmsApplication query requires both original direct-boot flags")));
        }
        // Public query consumes this transaction's caller, including the original APP identity
        // after SmsApplication's clearCallingIdentity; it is never system-server substitution.
        let caller = BinderTransactionContext::capture().calling_uid() as i32;
        let sources = metadata.lock().map_err(|_| illegal("Package metadata lock poisoned"))?
            .clone().ok_or_else(|| illegal("Package metadata sources missing"))?;
        let Ok(user) = u32::try_from(user_id) else { return Ok(Vec::new()); };
        if !sources.users.exists(user).map_err(illegal)? { return Ok(Vec::new()); }
        super::installed_applications::enforce_cross_user(&sources, caller, user_id, false,
            "query SMS application components")?;
        let mut intent = Intent::with_action(action);
        intent.set_data_and_mime_type(data_uri.map(str::to_owned), mime_type.map(str::to_owned));
        let query = intent.query();
        let state = &self.state;
        let restrictions = state.user_states.registry(user)
            .ok_or_else(|| illegal("Package user restrictions missing"))?;
        if kind == ComponentKind::Activity
            && restrictions.has_matching_cross_profile_filter(&query) {
            return Err(illegal("SmsApplication Activity query cross-profile forwarding is unfinished"));
        }
        let manifests = state.manifests.as_ref()
            .ok_or_else(|| illegal("Package manifests missing"))?;
        let apps_filter = state.apps_filter.as_ref()
            .ok_or_else(|| illegal("Package AppsFilter missing"))?;
        let rows = ComponentResolver::new(&state.settings, manifests, &state.user_states,
            apps_filter).query(&ComponentQuery {
                intent: query, kind, flags: required_flags as u32, user_id: user,
                calling_uid: caller,
            });
        let mut result = Vec::with_capacity(rows.len());
        for row in rows {
            let manifest = manifests.package(&row.package_name)
                .ok_or_else(|| illegal("resolved SMS component package missing"))?;
            let component = manifest.components.iter().find(|component|
                component.kind == kind && component.class_name == row.class_name)
                .ok_or_else(|| illegal("resolved SMS component missing"))?;
            if component.split_name.as_deref().map_or(false, |name|
                !manifest.split_code_paths.contains_key(name)) {
                return Err(illegal("SMS component dynamic-split installer resolution unfinished"));
            }
            let uid = i32::try_from(row.uid).map_err(|_| illegal("SMS component UID overflow"))?;
            result.push(NativeSmsApplicationComponent {
                packageName: row.package_name, className: row.class_name,
                uid, permission: row.permission,
            });
        }
        Ok(result)
    }
}
