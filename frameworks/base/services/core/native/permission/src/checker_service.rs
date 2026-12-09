// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/pm/permission/Permission.java
// Copyright (C) 2006 The Android Open Source Project

//! `permission_checker` endpoint: Permission and AppOps composition for attribution chains.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_permission_manager::manager_service::PermissionCheckDelegateState;
use crate::native_permission_manager::owner::PermissionManagerOwner;
use binder::{Interface, Strong};
use native_framework::native_attribution_source_client::StateObject as AttributionSourceState;
use native_framework::native_permission_framework_client::IPermissionChecker;
use native_framework::native_binder_process::{BinderCallingIdentity, BinderTransactionContext};
use crate::native_permission_attribution_service::PermissionAttributionRegistry;
use crate::native_permission_state::state::{PermissionStore, PERMISSION_GRANTED};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex, RwLock, Weak};
use native_framework::native_handler_runtime::CallbackFailure;

pub const PERMISSION_CHECKER_SERVICE_NAME: &str = "permission_checker";
pub const PERMISSION_SOFT_DENIED: i32 = 1;
pub const PERMISSION_HARD_DENIED: i32 = 2;
pub const OP_NONE: i32 = -1;
pub const MODE_ALLOWED: i32 = 0;
pub const MODE_IGNORED: i32 = 1;
pub const MODE_ERRORED: i32 = 2;
pub const MODE_DEFAULT: i32 = 3;
pub const MODE_FOREGROUND: i32 = 4;
pub const ATTRIBUTION_FLAGS_NONE: i32 = 0;
pub const ATTRIBUTION_FLAG_ACCESSOR: i32 = 0x1;
pub const ATTRIBUTION_FLAG_INTERMEDIARY: i32 = 0x2;
pub const ATTRIBUTION_FLAG_RECEIVER: i32 = 0x4;
pub const ATTRIBUTION_FLAG_TRUSTED: i32 = 0x8;
pub const ATTRIBUTION_CHAIN_ID_NONE: i32 = -1;
const UPDATE_APP_OPS_STATS: &str = "android.permission.UPDATE_APP_OPS_STATS";

/// Package facts needed to validate every attribution node.
pub trait PermissionCheckerPackageSource: Send + Sync {
    fn package_name_for_uid(&self, uid: u32) -> Result<Option<String>, String>;
    fn package_uid(&self, package_name: &str, user_id: u32) -> Result<Option<u32>, String>;
    fn instant_app_for_uid(&self, uid: u32) -> Result<bool, String>;
    /// AMS/VoiceInteraction identity override for the active hotword/visual-query isolated UID.
    fn hotword_isolated_uid_has_permission(
        &self,
        uid: u32,
        permission_name: &str,
    ) -> Result<bool, String>;
}

/// AppOps owner calls. PermissionChecker owns chain ordering and denial classification only.
pub trait PermissionCheckerAppOps: Send + Sync {
    fn permission_to_op(&self, permission_name: &str) -> Result<Option<i32>, CallbackFailure>;
    /// Executes the exact self/proxy check, note, or start transaction in AppOps authority.
    fn perform_op(&self, request: &PermissionCheckerAppOpRequest<'_>) -> Result<i32, CallbackFailure>;
    fn finish_op(&self, request: &PermissionCheckerFinishRequest<'_>) -> Result<(), CallbackFailure>;
}

#[derive(Clone)]
pub struct PermissionCheckerAppOpRequest<'a> {
    /// Borrowed original link, including PID/token/next/renounced fields, for this synchronous call.
    pub source: &'a AttributionSourceState,
    /// Original resolveAttributionSource result, distinct from the diagnostic receiver above.
    pub resolved_source: &'a AttributionSourceState,
    pub chain_start_token: Option<binder::SpIBinder>,
    pub op: i32,
    pub attributed_op: i32,
    pub uid: u32,
    pub package_name: String,
    pub attribution_tag: Option<String>,
    pub message: Option<String>,
    pub proxy_uid: Option<u32>,
    pub proxy_package_name: Option<String>,
    pub for_data_delivery: bool,
    pub start_data_delivery: bool,
    pub from_datasource: bool,
    pub skip_proxy_operation: bool,
    pub self_access: bool,
    pub trusted_link: bool,
    pub proxy_attribution_flags: i32,
    pub proxied_attribution_flags: i32,
    pub attribution_chain_id: i32,
}

#[derive(Clone)]
pub struct PermissionCheckerFinishRequest<'a> {
    /// Same original source link; no reconstructed two-node proxy source.
    pub source: &'a AttributionSourceState,
    pub chain_start_token: binder::SpIBinder,
    pub op: i32,
    pub uid: u32,
    pub package_name: String,
    pub attribution_tag: Option<String>,
    pub proxy_uid: Option<u32>,
    pub proxy_package_name: Option<String>,
    pub from_datasource: bool,
    pub skip_proxy_operation: bool,
    pub self_access: bool,
    pub trusted_link: bool,
}

pub struct NativePermissionCheckerService {
    store: Arc<RwLock<PermissionStore>>,
    packages: Arc<dyn PermissionCheckerPackageSource>,
    appops: Arc<dyn PermissionCheckerAppOps>,
    attribution: Arc<PermissionAttributionRegistry>,
    owner: Arc<PermissionManagerOwner>,
    check_delegate: Arc<PermissionCheckDelegateState>,
    next_attribution_chain_id: AtomicI32,
    self_reference: Mutex<Weak<Self>>,
    running_attributions: Mutex<Vec<(binder::SpIBinder, Arc<RegisteredAttribution>)>>,
}

impl NativePermissionCheckerService {
    pub(in crate::native_permission_manager) fn new(
        store: Arc<RwLock<PermissionStore>>,
        packages: Arc<dyn PermissionCheckerPackageSource>,
        appops: Arc<dyn PermissionCheckerAppOps>,
        attribution: Arc<PermissionAttributionRegistry>,
        owner: Arc<PermissionManagerOwner>,
        check_delegate: Arc<PermissionCheckDelegateState>,
    ) -> Self {
        Self {
            store,
            packages,
            appops,
            attribution,
            owner,
            check_delegate,
            next_attribution_chain_id: AtomicI32::new(0),
            self_reference: Mutex::new(Weak::new()),
            running_attributions: Mutex::new(Vec::new()),
        }
    }

    pub(in crate::native_permission_manager) fn into_binder(self) -> Strong<dyn IPermissionChecker> {
        let service = Arc::new(self);
        *service.self_reference.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Arc::downgrade(&service);
        native_framework::native_permission_framework_client::create_permission_checker_binder(
            service)
    }

    #[allow(clippy::too_many_arguments)]
    fn check_permission_chain(
        &self,
        permission: &str,
        source: &AttributionSourceState,
        message: Option<&str>,
        for_data_delivery: bool,
        start_data_delivery: bool,
        from_datasource: bool,
        attributed_op: i32,
    ) -> Result<i32, CallbackFailure> {
        let (runtime_permission, app_op_permission, platform_permission) = {
            let store = self
                .store
                .read()
                .map_err(|_| environment("Permission checker state lock poisoned"))?;
            let Some(definition) = store.registry().permission(permission) else {
                return Ok(PERMISSION_HARD_DENIED);
            };
            (definition.is_runtime(), definition.is_app_op(), definition.package_name() == "android")
        };

        if app_op_permission {
            let Some(op) = self.appops.permission_to_op(permission)? else {
                return Ok(PERMISSION_HARD_DENIED);
            };
            return self.check_app_op_permission(permission, op, source, message,
                for_data_delivery, from_datasource);
        }
        if runtime_permission {
            return self.check_runtime_permission(permission, source, message,
                for_data_delivery, start_data_delivery, from_datasource, attributed_op,
                platform_permission);
        }
        if !from_datasource && !self.node_has_permission(source, permission)? {
            return Ok(PERMISSION_HARD_DENIED);
        }
        match next_source(source) {
            Some(next) => self.check_permission_chain(permission, next, message,
                for_data_delivery, start_data_delivery, false, attributed_op),
            None => Ok(PERMISSION_GRANTED),
        }
    }

    fn check_op_chain(
        &self,
        op: i32,
        source: &AttributionSourceState,
        message: Option<&str>,
        for_data_delivery: bool,
        start_data_delivery: bool,
    ) -> Result<i32, CallbackFailure> {
        if op < 0 || source.package_name.is_none() {
            return Ok(PERMISSION_HARD_DENIED);
        }
        if for_data_delivery && !start_data_delivery {
            return self.note_op_chain(op, source, message);
        }
        let chain_id = self.attribution_chain_id(start_data_delivery, source);
        let has_chain = chain_id != ATTRIBUTION_CHAIN_ID_NONE;
        let chain_start_trusted = !has_chain || self.node_has_permission(source, UPDATE_APP_OPS_STATS)?;
        let mut current = source;
        let mut skip_current = false;
        loop {
            let next = next_source(current);
            if next.is_some() && !self.op_source_is_trusted(current)? {
                return Ok(PERMISSION_HARD_DENIED);
            }
            let self_access = next.is_none();
            let trusted = chain_start_trusted
                && (self.op_source_is_trusted(current)? || sources_equal(current, source))
                && match next { Some(next) => self.op_source_is_trusted(next)?, None => true };
            let proxy_flags = if !skip_current && has_chain {
                attribution_flags(source, Some(current), false, start_data_delivery,
                    self_access, trusted, true)
            } else { ATTRIBUTION_FLAGS_NONE };
            let proxied_flags = if has_chain {
                attribution_flags(source, next, false, start_data_delivery,
                    self_access, trusted, false)
            } else { ATTRIBUTION_FLAGS_NONE };
            let mode = self.perform_link(op, current, current.token.clone(), message,
                for_data_delivery, start_data_delivery, false, skip_current, self_access,
                false, OP_NONE, trusted, proxy_flags, proxied_flags, chain_id)?;
            match mode {
                MODE_ERRORED => return Ok(PERMISSION_HARD_DENIED),
                MODE_IGNORED => return Ok(PERMISSION_SOFT_DENIED),
                _ => {},
            }
            let Some(next) = next.filter(|next| next_source(next).is_some()) else {
                return Ok(PERMISSION_GRANTED);
            };
            current = next;
            skip_current = true;
        }
    }

    // PermissionManagerService.checkOp's note-only path. Unlike permission
    // checking, it neither resolves/revalidates all packages ahead of the first
    // operation nor requires a token for an unchained note. AppOps owns the
    // actual package/UID checks and the SecurityException proxy fallback.
    fn note_op_chain(
        &self,
        op: i32,
        source: &AttributionSourceState,
        message: Option<&str>,
    ) -> Result<i32, CallbackFailure> {
        let mut current = source;
        let mut skip_current_checks = false;
        loop {
            // Original AttributionSource.getNext selects only the first array
            // element; do not add a full-chain preflight or an extra size gate.
            let next = current.next.first().map(Arc::as_ref);
            if next.is_some() && !self.op_source_is_trusted(current)? {
                return Ok(PERMISSION_HARD_DENIED);
            }
            let self_access = next.is_none();
            // hasChain is false for note-only checks. The original still
            // evaluates isLinkTrusted, but makes no UPDATE_APP_OPS_STATS check.
            let trusted_link = (self.op_source_is_trusted(current)?
                || std::ptr::eq(current, source))
                && match next {
                    Some(next) => self.op_source_is_trusted(next)?,
                    None => true,
                };
            // The head's package was checked at entry; every later current
            // with a next link passed actual registration, whose owner rejects
            // null packages. No new package lookup is needed before noting.
            let package_name = current.package_name.clone().ok_or_else(|| {
                environment("registered attribution source lost its package")
            })?;
            let mode = self.appops.perform_op(&PermissionCheckerAppOpRequest {
                source: current,
                resolved_source: current,
                chain_start_token: current.token.clone(),
                op,
                attributed_op: OP_NONE,
                uid: current.uid as u32,
                proxy_uid: next.map(|_| current.uid as u32),
                proxy_package_name: next.map(|_| package_name.clone()),
                package_name,
                attribution_tag: current.attribution_tag.clone(),
                message: message.map(str::to_owned),
                for_data_delivery: true,
                start_data_delivery: false,
                from_datasource: false,
                skip_proxy_operation: skip_current_checks,
                self_access,
                trusted_link,
                proxy_attribution_flags: ATTRIBUTION_FLAGS_NONE,
                proxied_attribution_flags: ATTRIBUTION_FLAGS_NONE,
                attribution_chain_id: ATTRIBUTION_CHAIN_ID_NONE,
            })?;
            match mode {
                MODE_ERRORED => return Ok(PERMISSION_HARD_DENIED),
                MODE_IGNORED => return Ok(PERMISSION_SOFT_DENIED),
                _ => {}
            }
            let Some(next) = next.filter(|next| !next.next.is_empty()) else {
                return Ok(PERMISSION_GRANTED);
            };
            current = next;
            skip_current_checks = true;
        }
    }

    fn op_source_is_trusted(
        &self,
        source: &AttributionSourceState,
    ) -> Result<bool, CallbackFailure> {
        // AttributionSource.isTrusted short-circuits a null token before the
        // original PermissionManager registry lookup.
        if source.token.is_none() {
            return Ok(false);
        }
        self.attribution.is_registered(&source.to_wire()).map_err(attribution_failure)
    }

    fn check_app_op_permission(&self, permission: &str, op: i32,
        source: &AttributionSourceState, message: Option<&str>, delivery: bool,
        datasource: bool) -> Result<i32, CallbackFailure> {
        let mut current = source;
        let mut skip_current = datasource;
        loop {
            let next = next_source(current);
            let at_start = sources_equal(current, source);
            if !(datasource && at_start) && next.is_some()
                && !self.op_source_is_trusted(current)? {
                return Ok(PERMISSION_HARD_DENIED);
            }
            let single_receiver = datasource && at_start
                && next.map_or(false, |next| next_source(next).is_none());
            let mode = self.perform_link(op, current, source.token.clone(), message,
                delivery, false, datasource, skip_current, single_receiver || next.is_none(),
                single_receiver, OP_NONE, false, ATTRIBUTION_FLAGS_NONE, ATTRIBUTION_FLAGS_NONE,
                ATTRIBUTION_CHAIN_ID_NONE)?;
            match mode {
                MODE_IGNORED | MODE_ERRORED => return Ok(PERMISSION_HARD_DENIED),
                MODE_DEFAULT => {
                    // The original fallback deliberately reads the HEAD permission here.
                    if !skip_current && !self.node_has_permission(source, permission)? {
                        return Ok(PERMISSION_HARD_DENIED);
                    }
                    if let Some(next) = next {
                        if !self.node_has_permission(next, permission)? {
                            return Ok(PERMISSION_HARD_DENIED);
                        }
                    }
                },
                _ => {},
            }
            let Some(next) = next.filter(|next| next_source(next).is_some()) else {
                return Ok(PERMISSION_GRANTED);
            };
            current = next;
            skip_current = true;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn check_runtime_permission(&self, permission: &str, source: &AttributionSourceState,
        message: Option<&str>, delivery: bool, start: bool, datasource: bool,
        attributed_op: i32, platform_permission: bool) -> Result<i32, CallbackFailure> {
        let op = self.appops.permission_to_op(permission)?;
        let chain_id = self.attribution_chain_id(start, source);
        let has_chain = chain_id != ATTRIBUTION_CHAIN_ID_NONE;
        let chain_start_trusted = !has_chain || self.node_has_permission(source, UPDATE_APP_OPS_STATS)?;
        let mut current = source;
        let mut skip_current = datasource;
        loop {
            let next = next_source(current);
            let at_start = sources_equal(current, source);
            if !(datasource && at_start) && next.is_some()
                && !self.op_source_is_trusted(current)? {
                return Ok(PERMISSION_HARD_DENIED);
            }
            if !skip_current && !self.node_has_permission(current, permission)? {
                return Ok(PERMISSION_HARD_DENIED);
            }
            if let Some(next) = next {
                if !self.node_has_permission(next, permission)? {
                    return Ok(PERMISSION_HARD_DENIED);
                }
            }
            let Some(op) = op else {
                // The original platform definition is cached before runtime dispatch.
                if platform_permission && !matches!(permission,
                    "android.permission.ACCESS_BACKGROUND_LOCATION"
                    | "android.permission.BODY_SENSORS_BACKGROUND") {
                    let message = format!("Platform runtime permission {permission} with no app op defined!");
                    native_framework::native_log_wtf::wtf_message(
                        native_framework::native_log_wtf::SYSTEM, "PermissionManagerService", &message)
                        .map_err(native_framework::native_log_wtf::LogPrintFailure::into_callback_failure)?;
                }
                // A modifier permission without an op still checks EVERY next permission.
                let Some(next) = next else { return Ok(PERMISSION_GRANTED); };
                current = next;
                skip_current = true;
                continue;
            };
            let single_receiver = datasource && at_start
                && next.map_or(false, |next| next_source(next).is_none());
            let self_access = single_receiver || next.is_none();
            let trusted = chain_start_trusted
                && (self.op_source_is_trusted(current)? || at_start)
                && match next { Some(next) => self.op_source_is_trusted(next)?, None => true };
            let proxy_flags = if !skip_current && has_chain {
                attribution_flags(source, Some(current), datasource, start, self_access, trusted, true)
            } else { ATTRIBUTION_FLAGS_NONE };
            let proxied_flags = if has_chain {
                attribution_flags(source, next, datasource, start, self_access, trusted, false)
            } else { ATTRIBUTION_FLAGS_NONE };
            let mode = self.perform_link(op, current, source.token.clone(), message, delivery,
                start, datasource, skip_current, self_access, single_receiver, attributed_op, trusted,
                proxy_flags, proxied_flags, chain_id)?;
            match mode {
                MODE_ERRORED => return Ok(PERMISSION_HARD_DENIED),
                MODE_IGNORED => return Ok(PERMISSION_SOFT_DENIED),
                _ => {},
            }
            if start { self.register_running(op, current, datasource)?; }
            let Some(next) = next.filter(|next| next_source(next).is_some()) else {
                return Ok(PERMISSION_GRANTED);
            };
            current = next;
            skip_current = true;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn perform_link(&self, op: i32, current: &AttributionSourceState,
        chain_token: Option<binder::SpIBinder>, message: Option<&str>, delivery: bool,
        start: bool, datasource: bool, skip_proxy: bool, self_access: bool,
        single_receiver: bool, attributed_op: i32, trusted_link: bool, proxy_flags: i32, proxied_flags: i32,
        chain_id: i32) -> Result<i32, CallbackFailure> {
        let accessor = if single_receiver {
            next_source(current).ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?
        } else { current };
        let Some(package) = self.resolve_package_name(accessor)? else { return Ok(MODE_ERRORED); };
        let resolved = if delivery && accessor.package_name.is_none() {
            Some(AttributionSourceState::for_context(accessor, accessor.pid, accessor.uid,
                Some(package.clone()), accessor.attribution_tag.clone()))
        } else { None };
        let request = PermissionCheckerAppOpRequest {
            source: current, resolved_source: resolved.as_deref().unwrap_or(accessor),
            chain_start_token: chain_token, op, attributed_op,
            uid: parse_uid(accessor.uid)?, package_name: package.clone(),
            attribution_tag: accessor.attribution_tag.clone(), message: message.map(str::to_owned),
            proxy_uid: (!self_access).then_some(parse_uid(accessor.uid)?),
            proxy_package_name: (!self_access).then_some(package),
            for_data_delivery: delivery, start_data_delivery: start, from_datasource: datasource,
            skip_proxy_operation: skip_proxy, self_access, trusted_link,
            proxy_attribution_flags: proxy_flags, proxied_attribution_flags: proxied_flags,
            attribution_chain_id: chain_id,
        };
        if delivery { return self.appops.perform_op(&request); }
        // Original preflight is two lazy unsafeCheckOpRawNoThrow calls, not an
        // eagerly validated proxy request. Resolve next ONLY after an ALLOWED first check.
        let mode = self.appops.perform_op(&PermissionCheckerAppOpRequest {
            self_access: true, ..request.clone()
        })?;
        if !self_access && mode == MODE_ALLOWED {
            if let Some(next) = next_source(accessor) {
                let Some(package) = self.resolve_package_name(next)? else { return Ok(MODE_ERRORED); };
                return self.appops.perform_op(&PermissionCheckerAppOpRequest {
                    resolved_source: next, uid: parse_uid(next.uid)?, package_name: package,
                    attribution_tag: next.attribution_tag.clone(), self_access: true, ..request
                });
            }
        }
        Ok(mode)
    }

    fn attribution_chain_id(&self, start: bool, source: &AttributionSourceState) -> i32 {
        if start && next_source(source).is_some() { self.allocate_attribution_chain_id() }
        else { ATTRIBUTION_CHAIN_ID_NONE }
    }

    fn allocate_attribution_chain_id(&self) -> i32 {
        loop {
            let current = self.next_attribution_chain_id.load(Ordering::Relaxed);
            let incremented = current.wrapping_add(1);
            let next = if incremented < 0 { 0 } else { incremented };
            if self
                .next_attribution_chain_id
                .compare_exchange(current, next, Ordering::Relaxed, Ordering::Relaxed)
                .is_ok()
            {
                return next;
            }
        }
    }

    fn node_has_permission(
        &self,
        node: &AttributionSourceState,
        permission: &str,
    ) -> Result<bool, CallbackFailure> {
        let Ok(uid) = u32::try_from(node.uid) else { return Ok(false); };
        let (permission_uid, permission_delegated) = self
            .check_delegate
            .delegated_uid_with_identity_clear(uid, permission);
        let permission_granted = {
            let _identity = permission_delegated.then(BinderCallingIdentity::clear);
            self.owner
                .check_uid_permission(permission_uid, permission)
                .map_err(owner_failure)?
                == PERMISSION_GRANTED
        };
        let permission_granted = permission_granted || (is_isolated_uid(uid)
            && matches!(permission, "android.permission.RECORD_AUDIO"
                | "android.permission.CAPTURE_AUDIO_HOTWORD"
                | "android.permission.CAPTURE_AUDIO_OUTPUT" | "android.permission.CAMERA")
            && self.packages.hotword_isolated_uid_has_permission(uid, permission)
                .map_err(environment)?);
        let renounced = permission_granted
            && node
                .renounced_permissions
                .as_deref()
                .unwrap_or_default()
                .iter()
                .flatten()
                .any(|renounced| renounced == permission)
            && {
                let permission = "android.permission.RENOUNCE_PERMISSIONS";
                let (renounce_uid, renounce_delegated) = self
                    .check_delegate
                    .delegated_uid_with_identity_clear(uid, permission);
                let _identity = renounce_delegated.then(BinderCallingIdentity::clear);
                self.owner
                    .check_uid_permission(renounce_uid, permission)
                    .map_err(owner_failure)?
                    == PERMISSION_GRANTED
            };
        Ok(permission_granted && !renounced)
    }

    fn register_running(&self, op: i32, source: &AttributionSourceState, datasource: bool)
        -> Result<(), CallbackFailure> {
        let source = source.retained().ok_or_else(|| environment(
            "PermissionChecker requires the actual constructor-held attribution State"))?;
        let owner = self.self_reference.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let registered = Arc::new_cyclic(|this: &Weak<RegisteredAttribution>| {
            let weak = this.clone();
            RegisteredAttribution {
                owner, source: source.clone(), op, datasource,
                finished: AtomicBool::new(false),
                recipient: native_framework::native_binder_death::BinderDeathRecipient::new_fallible(
                    move |_| match weak.upgrade() {
                        Some(registered) => registered.on_death(),
                        None => Ok(()),
                    }),
            }
        });
        if let Some(token) = &source.token {
            if let Err(error) = registered.recipient.link_rooted(token, &registered) {
                if error.is_remote_failure() { registered.on_death()?; }
                else { return Err(native_framework::native_binder_death::failure::
                    status_to_callback_failure(error.original_link_exception_status())); }
            }
        }
        // ConcurrentHashMap.put rejects null AFTER the original constructor/link.
        let token = source.token.as_ref().ok_or_else(
            native_framework::native_throwable_sdk::null_pointer_failure)?;
        let retired = {
            let mut running = self.running_attributions.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            match running.iter_mut().find(|(key, _)| key == token) {
                Some((_, previous)) => Some(std::mem::replace(previous, registered)),
                None => { running.push((token.clone(), registered)); None },
            }
        };
        // A replacement does not implicitly unregister the old remote recipient.
        // Its original Binder registration independently holds it until obituary/unlink.
        drop(retired);
        Ok(())
    }

    fn unregister_running(&self, token: Option<&binder::SpIBinder>) -> Result<(), CallbackFailure> {
        let token = token.ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        let retired = {
            let mut running = self.running_attributions.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            running.iter().position(|(key, _)| key == token).map(|index| running.remove(index).1)
        };
        if let Some(registered) = retired { registered.unregister(); }
        Ok(())
    }

    fn finish_chain(&self, op: i32, source: &AttributionSourceState, datasource: bool)
        -> Result<(), CallbackFailure> {
        if op == OP_NONE { return Ok(()); }
        let mut current = source;
        let mut skip_current = datasource;
        loop {
            let next = next_source(current);
            // finishDataDelivery compares the original State by IDENTITY, not equals().
            let at_start = std::ptr::eq(current, source);
            if !(datasource && at_start) && next.is_some()
                && !self.op_source_is_trusted(current)? {
                return Ok(());
            }
            let single_receiver = datasource && at_start
                && next.map_or(false, |next| next_source(next).is_none());
            let self_access = single_receiver || next.is_none();
            let accessor = if single_receiver { next.expect("single receiver") } else { current };
            let Some(package) = self.resolve_package_name(accessor)? else { return Ok(()); };
            let resolved = if !self_access && accessor.package_name.is_none() {
                Some(AttributionSourceState::for_context(accessor, accessor.pid, accessor.uid,
                    Some(package.clone()), accessor.attribution_tag.clone()))
            } else { None };
            let token = source.token.as_ref().ok_or_else(
                native_framework::native_throwable_sdk::null_pointer_failure)?;
            self.appops.finish_op(&PermissionCheckerFinishRequest {
                source: resolved.as_deref().unwrap_or(accessor),
                chain_start_token: token.clone(), op, uid: parse_uid(accessor.uid)?,
                package_name: package.clone(), attribution_tag: accessor.attribution_tag.clone(),
                proxy_uid: (!self_access).then_some(parse_uid(accessor.uid)?),
                proxy_package_name: (!self_access).then_some(package),
                from_datasource: datasource, skip_proxy_operation: skip_current,
                self_access, trusted_link: false,
            })?;
            self.unregister_running(current.token.as_ref())?;
            let Some(next) = next.filter(|next| next_source(next).is_some()) else {
                if let Some(next) = next { self.unregister_running(next.token.as_ref())?; }
                return Ok(());
            };
            current = next;
            skip_current = true;
        }
    }

    fn resolve_package_name(&self, source: &AttributionSourceState)
        -> Result<Option<String>, CallbackFailure> {
        if let Some(package) = &source.package_name { return Ok(Some(package.clone())); }
        // PackageManager has no package for a negative UID; its nullable lookup does
        // not throw the Native UID conversion failure before AppOps' null fallback.
        let Ok(uid) = u32::try_from(source.uid) else { return Ok(None); };
        if let Some(package) = self.packages.package_name_for_uid(uid).map_err(environment)? {
            return Ok(Some(package));
        }
        // Original AppOpsManager.resolvePackageName last resort, not a UID/package
        // verification. The real AppOps authority performs that verification at its call.
        Ok(match uid {
            0 => Some("root".into()), 2000 => Some("com.android.shell".into()),
            1013 => Some("media".into()), 1041 => Some("audioserver".into()),
            1047 => Some("cameraserver".into()), 1000 => Some("android".into()),
            _ => None,
        })
    }
}

impl Interface for NativePermissionCheckerService {}

impl IPermissionChecker for NativePermissionCheckerService {
    fn check_permission(
        &self,
        permission: &str,
        attribution_source: &AttributionSourceState,
        message: Option<&str>,
        for_data_delivery: bool,
        start_data_delivery: bool,
        from_datasource: bool,
        attributed_op: i32,
    ) -> binder::Result<i32> {
        let _transaction = BinderTransactionContext::capture();
        let result = self
            .check_permission_chain(
                permission,
                attribution_source,
                message,
                for_data_delivery,
                start_data_delivery,
                from_datasource,
                attributed_op,
            )
            .map_err(checker_status)?;
        if start_data_delivery && result == PERMISSION_HARD_DENIED {
            let op = if attributed_op != OP_NONE {
                attributed_op
            } else {
                self.appops
                    .permission_to_op(permission)
                    .map_err(checker_status)?
                    .unwrap_or(OP_NONE)
            };
            self.finish_chain(op, attribution_source, from_datasource)
                .map_err(checker_status)?;
        }
        Ok(result)
    }

    fn finish_data_delivery(
        &self,
        op: i32,
        attribution_source: &AttributionSourceState,
        from_datasource: bool,
    ) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        self.finish_chain(op, attribution_source, from_datasource)
            .map_err(checker_status)
    }

    fn check_op(
        &self,
        op: i32,
        attribution_source: &AttributionSourceState,
        message: Option<&str>,
        for_data_delivery: bool,
        start_data_delivery: bool,
    ) -> binder::Result<i32> {
        let _transaction = BinderTransactionContext::capture();
        let result = self
            .check_op_chain(
                op,
                attribution_source,
                message,
                for_data_delivery,
                start_data_delivery,
            )
            .map_err(checker_status)?;
        if start_data_delivery && result != PERMISSION_GRANTED {
            self.finish_chain(op, attribution_source, false)
                .map_err(checker_status)?;
        }
        Ok(result)
    }
}

struct RegisteredAttribution {
    owner: Weak<NativePermissionCheckerService>,
    source: Arc<AttributionSourceState>,
    op: i32,
    datasource: bool,
    finished: AtomicBool,
    recipient: native_framework::native_binder_death::BinderDeathRecipient,
}
impl RegisteredAttribution {
    fn unregister(&self) -> bool {
        if self.finished.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_err() {
            return false;
        }
        if let Some(token) = &self.source.token {
            // Original catch is NoSuchElementException; this existing unlink
            // bridge maps every failed nonnull unlink to exactly that exception.
            let _ = self.recipient.unlink(token);
        }
        true
    }
    fn on_death(&self) -> Result<(), CallbackFailure> {
        if self.unregister() {
            if let Some(owner) = self.owner.upgrade() {
                owner.finish_chain(self.op, &self.source, self.datasource)?;
            }
        }
        Ok(())
    }
}

fn next_source(source: &AttributionSourceState) -> Option<&AttributionSourceState> {
    source.next.first().map(Arc::as_ref)
}

// AttributionSource.equals excludes PID/State identity and follows only getNext().
fn sources_equal(mut left: &AttributionSourceState, mut right: &AttributionSourceState) -> bool {
    loop {
        if std::ptr::eq(left, right) { return true; }
        if left.uid != right.uid || left.package_name != right.package_name
            || left.attribution_tag != right.attribution_tag || left.token != right.token
            || left.renounced_permissions != right.renounced_permissions { return false; }
        match (next_source(left), next_source(right)) {
            (None, None) => return true,
            (Some(a), Some(b)) => { left = a; right = b; },
            _ => return false,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn attribution_flags(head: &AttributionSourceState, current: Option<&AttributionSourceState>,
    datasource: bool, start: bool, self_access: bool, trusted: bool, proxy: bool) -> i32 {
    let Some(current) = current.filter(|_| start) else { return ATTRIBUTION_FLAGS_NONE; };
    let trusted = if trusted { ATTRIBUTION_FLAG_TRUSTED } else { ATTRIBUTION_FLAGS_NONE };
    if proxy {
        if self_access || (!datasource && sources_equal(current, head)) {
            return trusted | ATTRIBUTION_FLAG_ACCESSOR;
        }
    } else {
        if self_access { return trusted | ATTRIBUTION_FLAG_RECEIVER; }
        if datasource && next_source(head).map_or(false, |next| sources_equal(current, next)) {
            return trusted | ATTRIBUTION_FLAG_ACCESSOR;
        }
        if next_source(current).is_none() { return trusted | ATTRIBUTION_FLAG_RECEIVER; }
    }
    if datasource && sources_equal(current, head) { return ATTRIBUTION_FLAGS_NONE; }
    trusted | ATTRIBUTION_FLAG_INTERMEDIARY
}

fn is_isolated_uid(uid: u32) -> bool {
    (90_000..=99_999).contains(&(uid % 100_000))
}

fn parse_uid(uid: i32) -> Result<u32, CallbackFailure> {
    u32::try_from(uid).map_err(|_| environment(format!("negative Android UID {uid}")))
}

fn checker_status(error: CallbackFailure) -> binder::Status {
    native_framework::native_binder_death::failure::callback_failure_to_status(error)
}
fn owner_failure(error: crate::native_permission_manager::owner::PermissionOwnerError) -> CallbackFailure {
    match error {
        crate::native_permission_manager::owner::PermissionOwnerError::Callback(error) => error,
        error @ crate::native_permission_manager::owner::PermissionOwnerError::External(_) => CallbackFailure::new(error),
        error => native_framework::native_binder_death::failure::status_to_callback_failure(
            crate::native_permission_manager::manager_service::owner_status(error)),
    }
}
fn attribution_failure(error: crate::native_permission_attribution_service::PermissionAttributionError)
    -> CallbackFailure {
    match error {
        error @ crate::native_permission_attribution_service::PermissionAttributionError::Security(_) =>
            native_framework::native_throwable_sdk::security_message(Some(
                &error.to_string().to_utf16_vec())),
        error => CallbackFailure::new(error),
    }
}
/// A still-native supplier diagnostic has no Android catch membership. It is
/// not a ServiceSpecificException inferred from a message or a failed lookup.
pub(in crate::native_permission_manager) fn environment(message: impl Into<String>) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message.into()))
}
