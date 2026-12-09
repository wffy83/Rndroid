// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 `CheckOpsDelegateDispatcher` composition without moving policy state into AppOps.

#[cfg(target_os = "android")]
use native_framework::framework_permission_aidl;
use super::{AidlResult, AidlTarget};
use binder::{SpIBinder, Status, ThreadState};
use framework_permission_aidl::aidl::android::content::AttributionSourceState::AttributionSourceState;
use crate::native_appops_runtime::AppOpsBinderCaller;
use native_framework::native_binder_process::BinderCallingIdentity;
use std::ops::Deref;
use std::sync::{Arc, Mutex, MutexGuard};

/// Immutable owner-native target snapshot used by one delegate dispatch.
///
/// AIDL-generated parcelables intentionally do not implement `Clone`. The Binder entry point
/// copies their scalar/string data once into this process-local value before selecting the
/// immutable policy/delegate snapshot.
#[derive(Clone)]
pub struct AppOpsDelegateTarget {
    /// Android UID supplied for the operation.
    pub uid: i32,
    /// Package name, including the API-34 nullable form.
    pub package_name: Option<String>,
    /// Attribution tag, including the API-34 nullable form.
    pub attribution_tag: Option<String>,
}

impl From<&AidlTarget> for AppOpsDelegateTarget {
    fn from(target: &AidlTarget) -> Self {
        Self {
            uid: target.r#uid,
            package_name: target.r#packageName.clone(),
            attribution_tag: target.r#attributionTag.clone(),
        }
    }
}

/// Immutable owner-native AttributionSource snapshot used by one delegate dispatch.
#[derive(Clone)]
pub struct AppOpsDelegateAttributionSource {
    /// PID asserted by this attribution-source node.
    pub pid: i32,
    /// UID asserted by this attribution-source node.
    pub uid: i32,
    /// Package asserted by this attribution-source node.
    pub package_name: Option<String>,
    /// Attribution tag asserted by this attribution-source node.
    pub attribution_tag: Option<String>,
    /// Binder identity token carried by this node.
    pub token: Option<SpIBinder>,
    /// Permissions explicitly renounced by this node.
    pub renounced_permissions: Option<Vec<Option<String>>>,
    /// Remaining recursive attribution-source chain.
    pub next: Vec<AppOpsDelegateAttributionSource>,
}

impl AppOpsDelegateAttributionSource {
    pub(crate) fn from_aidl(source: &AttributionSourceState) -> Self {
        Self {
            pid: source.r#pid,
            uid: source.r#uid,
            package_name: source.r#packageName.clone(),
            attribution_tag: source.r#attributionTag.clone(),
            token: source.r#token.clone(),
            renounced_permissions: source.r#renouncedPermissions.clone(),
            next: source.r#next.iter().map(Self::from_aidl).collect(),
        }
    }

    pub(crate) fn to_aidl(&self) -> AttributionSourceState {
        AttributionSourceState {
            r#pid: self.pid,
            r#uid: self.uid,
            r#packageName: self.package_name.clone(),
            r#attributionTag: self.attribution_tag.clone(),
            r#token: self.token.clone(),
            r#renouncedPermissions: self.renounced_permissions.clone(),
            r#next: self.next.iter().map(Self::to_aidl).collect(),
        }
    }
}

/// Direct check request presented to AppOpsPolicy and an optional temporary AMS delegate.
#[derive(Clone)]
pub struct AppOpsDelegateCheckRequest {
    /// AppOps operation code.
    pub code: i32,
    /// UID/package/attribution target.
    pub target: AppOpsDelegateTarget,
    /// Whether switch-mode translation must be skipped.
    pub raw: bool,
}

/// Audio check request presented to the delegate chain.
#[derive(Clone)]
pub struct AppOpsDelegateAudioCheckRequest {
    /// AppOps operation code.
    pub code: i32,
    /// AudioAttributes usage value.
    pub usage: i32,
    /// UID/package/attribution target.
    pub target: AppOpsDelegateTarget,
}

/// Direct note request presented to the delegate chain.
#[derive(Clone)]
pub struct AppOpsDelegateNoteRequest {
    /// AppOps operation code.
    pub code: i32,
    /// UID/package/attribution target.
    pub target: AppOpsDelegateTarget,
    /// Whether the owner should collect an async-noted operation.
    pub should_collect_async_noted_op: bool,
    /// Caller-supplied nullable attribution message, preserved through direct noteOperation.
    pub message: Option<String>,
    /// Whether the caller permits collection of the message.
    pub should_collect_message: bool,
}

/// Proxy note request presented to the delegate chain.
#[derive(Clone)]
pub struct AppOpsDelegateProxyNoteRequest {
    /// AppOps operation code.
    pub code: i32,
    /// Complete recursive proxy attribution source.
    pub attribution_source: AppOpsDelegateAttributionSource,
    /// Whether the owner should collect an async-noted operation.
    pub should_collect_async_noted_op: bool,
    /// Caller-supplied nullable attribution message, retained through the proxy chain.
    pub message: Option<String>,
    /// Whether the caller permits collection of the message.
    pub should_collect_message: bool,
    /// Whether only the proxied operation is noted.
    pub skip_proxy_operation: bool,
}

/// Direct start request presented to the delegate chain.
#[derive(Clone)]
pub struct AppOpsDelegateStartRequest {
    /// Binder token owning the started operation.
    pub client_token: SpIBinder,
    /// AppOps operation code.
    pub code: i32,
    /// UID/package/attribution target.
    pub target: AppOpsDelegateTarget,
    /// Whether MODE_DEFAULT permits the start.
    pub start_if_mode_default: bool,
    /// Whether the owner should collect an async-noted operation.
    pub should_collect_async_noted_op: bool,
    /// Caller-supplied attribution message; the original startOp overload supplies null.
    pub message: Option<String>,
    /// Whether the caller permits collection of the message.
    pub should_collect_message: bool,
    /// Attribution flags supplied for the target node.
    pub attribution_flags: i32,
    /// Attribution-chain correlation identifier.
    pub attribution_chain_id: i32,
}

/// Proxy start request presented to the delegate chain.
#[derive(Clone)]
pub struct AppOpsDelegateProxyStartRequest {
    /// Binder token owning the started proxy operation.
    pub client_token: SpIBinder,
    /// AppOps operation code.
    pub code: i32,
    /// Complete recursive proxy attribution source.
    pub attribution_source: AppOpsDelegateAttributionSource,
    /// Whether MODE_DEFAULT permits the start.
    pub start_if_mode_default: bool,
    /// Whether the owner should collect an async-noted operation.
    pub should_collect_async_noted_op: bool,
    /// Caller-supplied nullable attribution message, retained through the proxy chain.
    pub message: Option<String>,
    /// Whether the caller permits collection of the message.
    pub should_collect_message: bool,
    /// Whether only the proxied operation is started.
    pub skip_proxy_operation: bool,
    /// Attribution flags for the proxy node.
    pub proxy_attribution_flags: i32,
    /// Attribution flags for the proxied node.
    pub proxied_attribution_flags: i32,
    /// Attribution-chain correlation identifier.
    pub attribution_chain_id: i32,
}

/// Direct finish request presented to the delegate chain.
#[derive(Clone)]
pub struct AppOpsDelegateFinishRequest {
    /// Binder token owning the started operation.
    pub client_token: SpIBinder,
    /// AppOps operation code.
    pub code: i32,
    /// UID/package/attribution target.
    pub target: AppOpsDelegateTarget,
}

/// Proxy finish request presented to the delegate chain.
#[derive(Clone)]
pub struct AppOpsDelegateProxyFinishRequest {
    /// Binder token owning the started proxy operation.
    pub client_token: SpIBinder,
    /// AppOps operation code.
    pub code: i32,
    /// Complete recursive proxy attribution source.
    pub attribution_source: AppOpsDelegateAttributionSource,
    /// Whether only the proxied operation is finished.
    pub skip_proxy_operation: bool,
}

/// The next immutable stage in one API-34 delegate-dispatch snapshot.
///
/// A policy/delegate may call the supplied stage zero or one times, matching the Java
/// `superImpl` contract. Target arguments are explicit; caller identity remains the dispatch
/// entry's identity unless the trusted process-local delegate uses
/// [`AppOpsCheckOpsDelegateNext::clear_calling_identity`].
pub trait AppOpsCheckOpsDelegateNext {
    /// Clears Binder identity for a scoped call to this same next stage.
    ///
    /// AMS' API-34 shell delegate uses this before substituting the per-user shell target. The
    /// returned scope restores identity when dropped and does not alter ThreadLocalWorkSource.
    /// No arbitrary UID/PID can be supplied through this boundary.
    fn clear_calling_identity(&self) -> AppOpsDelegateClearedCallingIdentity<'_>;
    /// Dispatches a direct check to the next immutable stage.
    fn check_operation(&self, request: AppOpsDelegateCheckRequest) -> Result<i32, Status>;
    /// Dispatches an audio check to the next immutable stage.
    fn check_audio_operation(
        &self,
        request: AppOpsDelegateAudioCheckRequest,
    ) -> Result<i32, Status>;
    /// Dispatches a direct note to the next immutable stage.
    fn note_operation(&self, request: AppOpsDelegateNoteRequest) -> Result<AidlResult, Status>;
    /// Dispatches a proxy note to the next immutable stage.
    fn note_proxy_operation(
        &self,
        request: AppOpsDelegateProxyNoteRequest,
    ) -> Result<AidlResult, Status>;
    /// Dispatches a direct start to the next immutable stage.
    fn start_operation(&self, request: AppOpsDelegateStartRequest) -> Result<AidlResult, Status>;
    /// Dispatches a proxy start to the next immutable stage.
    fn start_proxy_operation(
        &self,
        request: AppOpsDelegateProxyStartRequest,
    ) -> Result<AidlResult, Status>;
    /// Dispatches a direct finish to the next immutable stage.
    fn finish_operation(&self, request: AppOpsDelegateFinishRequest) -> Result<(), Status>;
    /// Dispatches a proxy finish to the next immutable stage.
    fn finish_proxy_operation(
        &self,
        request: AppOpsDelegateProxyFinishRequest,
    ) -> Result<(), Status>;
}

/// Scoped local-process Binder identity for one delegate `superImpl` invocation.
#[must_use = "the cleared identity must remain alive through the delegate superImpl call"]
pub struct AppOpsDelegateClearedCallingIdentity<'a> {
    next: AppOpsCheckOpsDispatchStage<'a>,
    _identity: BinderCallingIdentity,
}

impl<'a> Deref for AppOpsDelegateClearedCallingIdentity<'a> {
    type Target = dyn AppOpsCheckOpsDelegateNext + 'a;

    fn deref(&self) -> &Self::Target {
        &self.next
    }
}

/// External API-34 AppOpsPolicy or temporary AMS ShellDelegate.
///
/// Implementations own their Voice/Location/Role/Package facts. AppOps retains only this
/// behavior endpoint and never caches or reconstructs those facts.
pub trait AppOpsCheckOpsDelegate: Send + Sync {
    /// Applies policy/delegate behavior to a direct check.
    fn check_operation(
        &self,
        request: AppOpsDelegateCheckRequest,
        next: &dyn AppOpsCheckOpsDelegateNext,
    ) -> Result<i32, Status>;
    /// Applies policy/delegate behavior to an audio check.
    fn check_audio_operation(
        &self,
        request: AppOpsDelegateAudioCheckRequest,
        next: &dyn AppOpsCheckOpsDelegateNext,
    ) -> Result<i32, Status>;
    /// Applies policy/delegate behavior to a direct note.
    fn note_operation(
        &self,
        request: AppOpsDelegateNoteRequest,
        next: &dyn AppOpsCheckOpsDelegateNext,
    ) -> Result<AidlResult, Status>;
    /// Applies policy/delegate behavior to a proxy note.
    fn note_proxy_operation(
        &self,
        request: AppOpsDelegateProxyNoteRequest,
        next: &dyn AppOpsCheckOpsDelegateNext,
    ) -> Result<AidlResult, Status>;
    /// Applies policy/delegate behavior to a direct start.
    fn start_operation(
        &self,
        request: AppOpsDelegateStartRequest,
        next: &dyn AppOpsCheckOpsDelegateNext,
    ) -> Result<AidlResult, Status>;
    /// Applies policy/delegate behavior to a proxy start.
    fn start_proxy_operation(
        &self,
        request: AppOpsDelegateProxyStartRequest,
        next: &dyn AppOpsCheckOpsDelegateNext,
    ) -> Result<AidlResult, Status>;
    /// Applies policy/delegate behavior to a direct finish.
    fn finish_operation(
        &self,
        request: AppOpsDelegateFinishRequest,
        next: &dyn AppOpsCheckOpsDelegateNext,
    ) -> Result<(), Status>;
    /// Applies policy/delegate behavior to a proxy finish.
    fn finish_proxy_operation(
        &self,
        request: AppOpsDelegateProxyFinishRequest,
        next: &dyn AppOpsCheckOpsDelegateNext,
    ) -> Result<(), Status>;
}

pub(crate) trait AppOpsCheckOpsTerminal {
    fn check_operation(
        &self,
        caller: AppOpsBinderCaller,
        request: AppOpsDelegateCheckRequest,
    ) -> Result<i32, Status>;
    fn check_audio_operation(
        &self,
        caller: AppOpsBinderCaller,
        request: AppOpsDelegateAudioCheckRequest,
    ) -> Result<i32, Status>;
    fn note_operation(
        &self,
        caller: AppOpsBinderCaller,
        request: AppOpsDelegateNoteRequest,
    ) -> Result<AidlResult, Status>;
    fn note_proxy_operation(
        &self,
        caller: AppOpsBinderCaller,
        request: AppOpsDelegateProxyNoteRequest,
    ) -> Result<AidlResult, Status>;
    fn start_operation(
        &self,
        caller: AppOpsBinderCaller,
        request: AppOpsDelegateStartRequest,
    ) -> Result<AidlResult, Status>;
    fn start_proxy_operation(
        &self,
        caller: AppOpsBinderCaller,
        request: AppOpsDelegateProxyStartRequest,
    ) -> Result<AidlResult, Status>;
    fn finish_operation(
        &self,
        caller: AppOpsBinderCaller,
        request: AppOpsDelegateFinishRequest,
    ) -> Result<(), Status>;
    fn finish_proxy_operation(
        &self,
        caller: AppOpsBinderCaller,
        request: AppOpsDelegateProxyFinishRequest,
    ) -> Result<(), Status>;
}

struct AppOpsCheckOpsDispatchConfiguration {
    // AppOpsPolicy is installed by ActivityManager only after AppOps' own systemReady callback.
    // The absent form is therefore an API-34 lifecycle state, not a pass-through substitute.
    policy: Option<Arc<dyn AppOpsCheckOpsDelegate>>,
    // AMS' temporary ShellDelegate can coexist with AppOpsPolicy and remains the next stage.
    delegate: Option<Arc<dyn AppOpsCheckOpsDelegate>>,
}

pub(crate) struct AppOpsCheckOpsDispatcher {
    configuration: Mutex<AppOpsCheckOpsDispatchConfiguration>,
}

impl AppOpsCheckOpsDispatcher {
    pub(crate) fn new(policy: Option<Arc<dyn AppOpsCheckOpsDelegate>>) -> Self {
        Self {
            configuration: Mutex::new(AppOpsCheckOpsDispatchConfiguration {
                policy,
                delegate: None,
            }),
        }
    }

    /// Installs the one API-34 AppOpsPolicy after ActivityManager `systemReady`.
    ///
    /// The policy is immutable once visible to Binder dispatch, matching
    /// `ActivityManagerService.setAppOpsPolicy`. A single configuration mutex makes policy and
    /// temporary-delegate snapshots coherent for every Binder transaction.
    pub(crate) fn attach_policy(
        &self,
        policy: Arc<dyn AppOpsCheckOpsDelegate>,
    ) -> Result<(), String> {
        let mut configuration = lock_unpoisoned(&self.configuration);
        if configuration.policy.is_some() {
            return Err("AppOpsPolicy was attached more than once".to_owned());
        }
        configuration.policy = Some(policy);
        Ok(())
    }

    pub(crate) fn set_delegate(&self, delegate: Option<Arc<dyn AppOpsCheckOpsDelegate>>) {
        lock_unpoisoned(&self.configuration).delegate = delegate;
    }

    /// Returns the currently installed AMS delegate without exposing AppOps policy state.
    ///
    /// API 34's `ActivityManagerService.startDelegateShellPermissionIdentity` inspects the
    /// current AppOps delegate under its process lock before coordinating the matching
    /// PermissionManager delegate. Returning the same `Arc` identity lets the Native AMS owner
    /// retain that invariant without moving shell-delegation state into AppOps.
    pub(crate) fn delegate(&self) -> Option<Arc<dyn AppOpsCheckOpsDelegate>> {
        lock_unpoisoned(&self.configuration).delegate.clone()
    }

    pub(crate) fn snapshot(&self) -> AppOpsCheckOpsDispatchSnapshot {
        let configuration = lock_unpoisoned(&self.configuration);
        AppOpsCheckOpsDispatchSnapshot {
            policy: configuration.policy.clone(),
            delegate: configuration.delegate.clone(),
        }
    }
}

pub(crate) struct AppOpsCheckOpsDispatchSnapshot {
    policy: Option<Arc<dyn AppOpsCheckOpsDelegate>>,
    delegate: Option<Arc<dyn AppOpsCheckOpsDelegate>>,
}

impl AppOpsCheckOpsDispatchSnapshot {
    pub(crate) fn entry<'a>(
        &'a self,
        caller: AppOpsBinderCaller,
        terminal: &'a dyn AppOpsCheckOpsTerminal,
    ) -> AppOpsCheckOpsDispatchStage<'a> {
        AppOpsCheckOpsDispatchStage {
            snapshot: self,
            caller,
            terminal,
            stage: DispatchStage::Policy,
        }
    }
}

#[derive(Clone, Copy)]
enum DispatchStage {
    Policy,
    Delegate,
    Terminal,
}

pub(crate) struct AppOpsCheckOpsDispatchStage<'a> {
    snapshot: &'a AppOpsCheckOpsDispatchSnapshot,
    caller: AppOpsBinderCaller,
    terminal: &'a dyn AppOpsCheckOpsTerminal,
    stage: DispatchStage,
}

impl AppOpsCheckOpsDispatchStage<'_> {
    fn next(&self) -> Self {
        Self {
            snapshot: self.snapshot,
            caller: self.caller,
            terminal: self.terminal,
            stage: match self.stage {
                DispatchStage::Policy => DispatchStage::Delegate,
                DispatchStage::Delegate | DispatchStage::Terminal => DispatchStage::Terminal,
            },
        }
    }
}

macro_rules! dispatch {
    ($self:ident, $method:ident, $request:ident) => {{
        match $self.stage {
            DispatchStage::Policy => match &$self.snapshot.policy {
                Some(policy) => policy.$method($request, &$self.next()),
                None => $self.next().$method($request),
            },
            DispatchStage::Delegate => match &$self.snapshot.delegate {
                Some(delegate) => delegate.$method($request, &$self.next()),
                None => $self.next().$method($request),
            },
            DispatchStage::Terminal => $self.terminal.$method($self.caller, $request),
        }
    }};
}

impl AppOpsCheckOpsDelegateNext for AppOpsCheckOpsDispatchStage<'_> {
    fn clear_calling_identity(&self) -> AppOpsDelegateClearedCallingIdentity<'_> {
        let identity = BinderCallingIdentity::clear();
        AppOpsDelegateClearedCallingIdentity {
            next: AppOpsCheckOpsDispatchStage {
                snapshot: self.snapshot,
                caller: AppOpsBinderCaller {
                    uid: ThreadState::get_calling_uid(),
                    pid: ThreadState::get_calling_pid(),
                    service_pid: self.caller.service_pid,
                },
                terminal: self.terminal,
                stage: self.stage,
            },
            _identity: identity,
        }
    }

    fn check_operation(&self, request: AppOpsDelegateCheckRequest) -> Result<i32, Status> {
        dispatch!(self, check_operation, request)
    }

    fn check_audio_operation(
        &self,
        request: AppOpsDelegateAudioCheckRequest,
    ) -> Result<i32, Status> {
        dispatch!(self, check_audio_operation, request)
    }

    fn note_operation(&self, request: AppOpsDelegateNoteRequest) -> Result<AidlResult, Status> {
        dispatch!(self, note_operation, request)
    }

    fn note_proxy_operation(
        &self,
        request: AppOpsDelegateProxyNoteRequest,
    ) -> Result<AidlResult, Status> {
        dispatch!(self, note_proxy_operation, request)
    }

    fn start_operation(&self, request: AppOpsDelegateStartRequest) -> Result<AidlResult, Status> {
        dispatch!(self, start_operation, request)
    }

    fn start_proxy_operation(
        &self,
        request: AppOpsDelegateProxyStartRequest,
    ) -> Result<AidlResult, Status> {
        dispatch!(self, start_proxy_operation, request)
    }

    fn finish_operation(&self, request: AppOpsDelegateFinishRequest) -> Result<(), Status> {
        dispatch!(self, finish_operation, request)
    }

    fn finish_proxy_operation(
        &self,
        request: AppOpsDelegateProxyFinishRequest,
    ) -> Result<(), Status> {
        dispatch!(self, finish_proxy_operation, request)
    }
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct RecordingDelegate {
        name: &'static str,
        calls: Arc<Mutex<Vec<&'static str>>>,
    }

    impl AppOpsCheckOpsDelegate for RecordingDelegate {
        fn check_operation(
            &self,
            request: AppOpsDelegateCheckRequest,
            next: &dyn AppOpsCheckOpsDelegateNext,
        ) -> Result<i32, Status> {
            lock_unpoisoned(&self.calls).push(self.name);
            next.check_operation(request)
        }

        fn check_audio_operation(
            &self,
            _request: AppOpsDelegateAudioCheckRequest,
            _next: &dyn AppOpsCheckOpsDelegateNext,
        ) -> Result<i32, Status> {
            panic!("unused audio check")
        }

        fn note_operation(
            &self,
            _request: AppOpsDelegateNoteRequest,
            _next: &dyn AppOpsCheckOpsDelegateNext,
        ) -> Result<AidlResult, Status> {
            panic!("unused note")
        }

        fn note_proxy_operation(
            &self,
            _request: AppOpsDelegateProxyNoteRequest,
            _next: &dyn AppOpsCheckOpsDelegateNext,
        ) -> Result<AidlResult, Status> {
            panic!("unused proxy note")
        }

        fn start_operation(
            &self,
            _request: AppOpsDelegateStartRequest,
            _next: &dyn AppOpsCheckOpsDelegateNext,
        ) -> Result<AidlResult, Status> {
            panic!("unused start")
        }

        fn start_proxy_operation(
            &self,
            _request: AppOpsDelegateProxyStartRequest,
            _next: &dyn AppOpsCheckOpsDelegateNext,
        ) -> Result<AidlResult, Status> {
            panic!("unused proxy start")
        }

        fn finish_operation(
            &self,
            _request: AppOpsDelegateFinishRequest,
            _next: &dyn AppOpsCheckOpsDelegateNext,
        ) -> Result<(), Status> {
            panic!("unused finish")
        }

        fn finish_proxy_operation(
            &self,
            _request: AppOpsDelegateProxyFinishRequest,
            _next: &dyn AppOpsCheckOpsDelegateNext,
        ) -> Result<(), Status> {
            panic!("unused proxy finish")
        }
    }

    struct RecordingTerminal {
        calls: Arc<Mutex<Vec<&'static str>>>,
    }

    impl AppOpsCheckOpsTerminal for RecordingTerminal {
        fn check_operation(
            &self,
            _caller: AppOpsBinderCaller,
            _request: AppOpsDelegateCheckRequest,
        ) -> Result<i32, Status> {
            lock_unpoisoned(&self.calls).push("terminal");
            Ok(17)
        }

        fn check_audio_operation(
            &self,
            _caller: AppOpsBinderCaller,
            _request: AppOpsDelegateAudioCheckRequest,
        ) -> Result<i32, Status> {
            panic!("unused audio check terminal")
        }

        fn note_operation(
            &self,
            _caller: AppOpsBinderCaller,
            _request: AppOpsDelegateNoteRequest,
        ) -> Result<AidlResult, Status> {
            panic!("unused note terminal")
        }

        fn note_proxy_operation(
            &self,
            _caller: AppOpsBinderCaller,
            _request: AppOpsDelegateProxyNoteRequest,
        ) -> Result<AidlResult, Status> {
            panic!("unused proxy note terminal")
        }

        fn start_operation(
            &self,
            _caller: AppOpsBinderCaller,
            _request: AppOpsDelegateStartRequest,
        ) -> Result<AidlResult, Status> {
            panic!("unused start terminal")
        }

        fn start_proxy_operation(
            &self,
            _caller: AppOpsBinderCaller,
            _request: AppOpsDelegateProxyStartRequest,
        ) -> Result<AidlResult, Status> {
            panic!("unused proxy start terminal")
        }

        fn finish_operation(
            &self,
            _caller: AppOpsBinderCaller,
            _request: AppOpsDelegateFinishRequest,
        ) -> Result<(), Status> {
            panic!("unused finish terminal")
        }

        fn finish_proxy_operation(
            &self,
            _caller: AppOpsBinderCaller,
            _request: AppOpsDelegateProxyFinishRequest,
        ) -> Result<(), Status> {
            panic!("unused proxy finish terminal")
        }
    }

    #[test]
    fn immutable_snapshot_runs_policy_then_delegate_then_terminal() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let dispatcher = AppOpsCheckOpsDispatcher::new(Some(Arc::new(RecordingDelegate {
            name: "policy",
            calls: calls.clone(),
        })));
        dispatcher.set_delegate(Some(Arc::new(RecordingDelegate {
            name: "old delegate",
            calls: calls.clone(),
        })));
        let snapshot = dispatcher.snapshot();
        dispatcher.set_delegate(Some(Arc::new(RecordingDelegate {
            name: "new delegate",
            calls: calls.clone(),
        })));
        let terminal = RecordingTerminal {
            calls: calls.clone(),
        };

        let mode = snapshot
            .entry(
                AppOpsBinderCaller {
                    uid: 10_001,
                    pid: 42,
                    service_pid: 1,
                },
                &terminal,
            )
            .check_operation(AppOpsDelegateCheckRequest {
                code: 26,
                target: AppOpsDelegateTarget {
                    uid: 10_001,
                    package_name: Some("com.example".to_owned()),
                    attribution_tag: None,
                },
                raw: false,
            })
            .unwrap();

        assert_eq!(mode, 17);
        assert_eq!(
            *lock_unpoisoned(&calls),
            vec!["policy", "old delegate", "terminal"]
        );
    }
}
