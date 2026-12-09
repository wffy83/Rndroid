// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/wm/ActivityStartController.java
// Copyright (C) 2017 The Android Open Source Project

//! ActivityStartController's API-34 constructor graph at ATMS.initialize.
//! ActivityStarter.obtain/startHomeActivity are later consumer methods, not constructor work.

#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
#[cfg(native_services_image)]
use native_framework::native_system_time;
#[cfg(not(native_services_image))]
use native_system_time_client as native_system_time;

#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_activity_task_manager::task_supervisor::ActivityTaskSupervisor;
use crate::native_activity_task_manager::{ActivityInterceptorInfo, ActivityInterceptorResolved, ActivityTaskGlobal,
    ActivityTaskManagerAuthority, ActivityTaskRootWindowContainer, CallerIdentity};
use binder::{ExceptionCode, SpIBinder, Status};
#[cfg(target_os = "android")]
use native_framework::native_activity_options::ActivityOptionsReference;
use native_framework::native_activity_thread_runtime::NativeApplicationContext;
use native_framework::native_handler_runtime::{CallbackFailure, Handler};
use native_framework::native_intent::{Intent, ParcelledIntent};
use native_package_manager_internal_client::ResolvedActivity;
use native_framework::native_binder_process::BinderTransactionContext;
#[cfg(target_os = "android")]
use native_framework::native_binder_process::{clear_calling_identity, restore_calling_identity};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, Weak};

const MAX_STARTER_COUNT: usize = 3;
const WINDOWING_MODE_FULLSCREEN: i32 = 1;
const ACTIVITY_TYPE_HOME: i32 = 2;
const RESOLVER_ACTIVITY_NAME: &str = "com.android.internal.app.ResolverActivity";
const APPLICATION_FLAG_SUSPENDED: u32 = 1 << 30;
const PRIVATE_FLAG_PRIVILEGED: u32 = 1 << 3;

#[allow(dead_code)]
struct ActivityStartInterceptor {
    service: Mutex<Weak<ActivityTaskManagerAuthority>>,
    supervisor: Arc<ActivityTaskSupervisor>,
    // Captured before WMS constructs Root; later `setWindowManager` does not rewrite it.
    initial_root: Option<Arc<dyn ActivityTaskRootWindowContainer>>,
    context: NativeApplicationContext,
}

impl ActivityStartInterceptor {
    /// The original interceptor's ordered prefix on the selected Home ActivityInfo. Stop at
    /// the first true branch whose replacement Activity/owner is not yet admitted; never turn
    /// that branch into an implicit "not intercepted" decision.
    #[cfg(target_os = "android")]
    fn intercept_home_until_registered_callbacks(&self, request: &HomeStarterRequest,
        service: &ActivityTaskManagerAuthority,
        am: &ActivityManagerInternal,
        real_caller: CallerIdentity)
        -> Result<(), CallbackFailure> {
        let activity_info = request.activity_info_value();
        let info = ActivityInterceptorInfo {
            caller: CallerIdentity { uid: request.calling_uid as u32, pid: -1 },
            real_caller,
            user_id: activity_info.uid.div_euclid(100_000),
            intent: request.intent.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).value.clone(),
            resolved_type: None,
            calling_package: None,
            calling_feature_id: None,
            resolved: ActivityInterceptorResolved {
                package_name: activity_info.package_name.clone(),
                activity_name: activity_info.class_name.clone(),
                theme_resource: activity_info.theme_resource_id(),
            },
            checked_options_present: request.options.is_some(),
        };
        self.intercept_start(&activity_info, &info, service, am)
    }

    #[cfg(target_os = "android")]
    fn intercept_start(&self, activity_info: &ResolvedActivity, info: &ActivityInterceptorInfo,
        service: &ActivityTaskManagerAuthority,
        am: &ActivityManagerInternal)
        -> Result<(), CallbackFailure> {
        let user_id = info.user_id;
        let user_manager = self.context.user_manager().map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
            .ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "ActivityStartInterceptor UserManager is null")))?;
        if user_manager.is_quiet_mode_enabled(user_id).map_err(native_framework::native_binder_death::failure::status_to_callback_failure)? {
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "Quiet-profile interceptor needs original DPMS and profile-parent dialog")));
        }
        if activity_info.application_flags & APPLICATION_FLAG_SUSPENDED != 0 {
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "Suspended-package interceptor needs original suspending Package and dialog")));
        }
        // ActivityRecord.getLockTaskLaunchMode runs before the LockTaskController query. Basic
        // Home options do not set lockTaskMode; non-privileged ALWAYS/NEVER become DEFAULT.
        let mut lock_mode = activity_info.activity_lock_task_launch_mode;
        if activity_info.application_private_flags & PRIVATE_FLAG_PRIVILEGED == 0
            && matches!(lock_mode, 1 | 2) { lock_mode = 0; }
        let allowed = {
            let state = service.lock_state().map_err(CallbackFailure::new)?;
            state.lock_task.is_activity_allowed(service.lock_task_mode_state(), user_id,
                &activity_info.package_name, lock_mode)
        };
        if !allowed {
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "LockTask denial needs original BlockedAppActivity interception")));
        }
        // ATMS.getPackageManager is AppGlobals.getPackageManager, not the Context PM cache.
        // ActivityStartInterceptor catches only RemoteException and IllegalArgumentException.
        let harmful = native_framework::native_package_client::NativePackageClient::connect()
            .and_then(|client| client.ok_or_else(|| Status::new_exception_str(
                ExceptionCode::NULL_POINTER, Some("AppGlobals PackageManager is null"))))
            .and_then(|client| client.harmful_app_warning(
                &activity_info.package_name, user_id));
        match harmful {
            Ok(None) => (),
            Ok(Some(_warning)) => return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "Harmful-app warning needs original HarmfulAppWarningActivity interception"))),
            Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error)
                || error.exception_code() == ExceptionCode::ILLEGAL_ARGUMENT => (),
            Err(error) => return Err(CallbackFailure::new(error)),
        }
        // Locked-managed-profile work-challenge check follows the harmful-app check. The
        // original AMS LocalService returns early for a user with no started UserState.
        if am.should_confirm_credentials(user_id)?
            && (activity_info.flags & 0x0080_0000 == 0
                || (!user_manager.is_user_unlocked(user_id).map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
                    && !activity_info.direct_boot_aware)) {
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "Locked-profile interception needs original Keyguard credential Intent")));
        }
        // The live ordered callback table is consumed at the next original statement. A
        // callback not yet paired with the real Package ActivityInfo cannot be skipped.
        service.intercept_home_registered_callbacks(info)
    }
}

#[allow(dead_code)] // Retained until executeRequest can publish the complete ActivityRecord.
struct ActivityStarter {
    home_request: Option<HomeStarterRequest>,
    #[cfg(target_os="android")]
    intent:Option<Arc<Mutex<ParcelledIntent>>>,
    #[cfg(target_os="android")]
    options:Option<ActivityOptionsReference>,
    launch_mode: i32,
    launch_flags: u32,
    do_resume: bool,
    adding_to_task: bool,
    #[cfg(target_os="android")]
    in_task_fragment: Option<Arc<dyn std::any::Any+Send+Sync>>,
    #[cfg(target_os = "android")]
    start_activity: Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>,
    #[cfg(target_os = "android")]
    last_start_activity_record: Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>,
    last_start_reason: Option<String>,
    last_start_activity_time_ms: i64,
    last_start_activity_result: i32,
    #[cfg(target_os = "android")]
    home_launch: Option<HomeLaunchState>,
    #[cfg(target_os = "android")]
    real_caller: Option<CallerIdentity>,
}

// These are ActivityStarter's original mutable launch fields. Every Task/area/Record
// reference projects the same WMS object; no task hierarchy or policy state lives here.
#[cfg(target_os = "android")]
#[derive(Clone)]
struct HomeLaunchState {
    launch_params: crate::native_activity_task_manager::launch_params::LaunchParams,
    preferred_area: Arc<dyn crate::native_activity_task_manager::launch_params::LaunchTaskDisplayArea>,
    preferred_windowing_mode: i32,
    target_task: Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>>,
    target_root_task: Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>>,
    #[allow(dead_code)] // Original occlusion result; later attached-task branches are unpaired.
    display_lock_and_occluded: bool,
}

// Locals of startActivityInner, not an additional task/launch state authority.
#[cfg(target_os = "android")]
struct HomeTaskSelection {
    previous_top_task: Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>>,
    #[allow(dead_code)] // Keep the original reuse result without manufacturing a consumer.
    reused_task: Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>>,
    dream_stopping: bool,
}

#[allow(dead_code)] // All fields are the one original Starter request, not a second task model.
struct HomeStarterRequest {
    intent: Arc<Mutex<ParcelledIntent>>,
    reason: String,
    // Request.aInfo and Record.info retain this same mutable ActivityInfo. Only the
    // original Launch wire point copies its value for the APP process.
    activity_info: Arc<Mutex<ResolvedActivity>>,
    calling_uid: i32,
    // SafeActivityOptions captures the Binder identity after ActivityOptions.fromBundle.
    options_caller: Option<CallerIdentity>,
    #[cfg(target_os = "android")]
    options: Option<ActivityOptionsReference>,
}

impl HomeStarterRequest {
    fn copy_from(&self) -> Self {
        Self { intent: Arc::clone(&self.intent), reason: self.reason.clone(),
            activity_info: Arc::clone(&self.activity_info), calling_uid: self.calling_uid,
            options_caller: self.options_caller,
            #[cfg(target_os = "android")]
            options: self.options.clone() }
    }

    fn activity_info_value(&self) -> ResolvedActivity {
        self.activity_info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
}

impl ActivityStarter {
    fn new() -> Self { Self { home_request: None,
        #[cfg(target_os="android")] intent:None,
        #[cfg(target_os="android")] options:None,
        launch_mode:-1,launch_flags:0,do_resume:false,adding_to_task:false,
        #[cfg(target_os="android")] in_task_fragment:None,
        #[cfg(target_os = "android")]
        start_activity: None,
        #[cfg(target_os = "android")]
        last_start_activity_record: None,
        last_start_reason: None, last_start_activity_time_ms: 0,
        last_start_activity_result: 0,
        #[cfg(target_os = "android")]
        home_launch: None,
        #[cfg(target_os = "android")]
        real_caller: None } }

    #[cfg(target_os = "android")]
    fn mirror_from(&mut self,source:&Self)->Self {
        // Same mLastStarter allocation. The actual old last-record field is not
        // copied by ActivityStarter.set; all retired fields leave storage first.
        let last=self.last_start_activity_record.take();
        let replacement=Self {home_request:source.home_request.as_ref().map(HomeStarterRequest::copy_from),
            intent:source.intent.clone(),options:source.options.clone(),
            start_activity:source.start_activity.clone(),last_start_activity_record:last,
            last_start_reason:source.last_start_reason.clone(),
            last_start_activity_time_ms:source.last_start_activity_time_ms,
            last_start_activity_result:source.last_start_activity_result,
            home_launch:source.home_launch.clone(),launch_mode:source.launch_mode,
            launch_flags:source.launch_flags,do_resume:source.do_resume,adding_to_task:source.adding_to_task,
            in_task_fragment:source.in_task_fragment.clone(), real_caller: source.real_caller};
        std::mem::replace(self,replacement)
    }

    fn set_home_request(&mut self, intent: Intent, reason: String,
        activity_info: ResolvedActivity) {
        // obtainStarter(intent,reason) -> setOutActivity -> setCallingUid(0) ->
        // setActivityInfo. The out ActivityRecord identity is installed only by the
        // completed executeRequest, so no substitute record is allocated here.
        self.home_request = Some(HomeStarterRequest { intent: Arc::new(Mutex::new(
                ParcelledIntent::from(intent))), reason,
            activity_info: Arc::new(Mutex::new(activity_info)),
            calling_uid: 0, options_caller: None,
            #[cfg(target_os = "android")]
            options: None });
    }

    #[cfg(target_os = "android")]
    fn set_home_activity_options(&mut self, options: &ActivityOptionsReference) {
        // Java's toBundle/fromBundle pair was only an in-process carrier for the values
        // supplied by this same ActivityOptions owner. Preserve owner getter evaluation
        // before SafeActivityOptions captures Binder identity; external tx1 is unchanged.
        let parsed = options.home_options();
        // This is SafeActivityOptions.fromBundle's original new ActivityOptions,
        // not a retained view of the caller's makeBasic object. All later consumers
        // retain this one object, including Record.setOptions and LaunchActivityItem.
        let retained = native_framework::native_activity_options::
            from_home_bundle_values(parsed);
        let calling = BinderTransactionContext::capture();
        let request = self.home_request.as_mut().expect("Home Starter setters precede options");
        request.options = Some(retained);
        request.options_caller = Some(CallerIdentity { uid: calling.calling_uid(),
            pid: calling.calling_pid() });
    }

    #[cfg(target_os = "android")]
    fn execute_home_until_record(&mut self, controller: &ActivityStartController)
        -> Result<i32, CallbackFailure> {
        let request = self.home_request.as_ref().expect("Home Starter request set").copy_from();
        // Original execute first rejects FDs before taking mGlobalLock. Home's in-process
        // Intent is the same Arc object passed to metrics and later executeRequest.
        let intent = request.intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Self::reject_intent_file_descriptors(Some(&intent))?;
        drop(intent);
        let guard = controller.pending_remote_animations.global_lock.enter_monitor();
        let transaction = BinderTransactionContext::capture();
        let real_calling_uid = transaction.calling_uid() as i32;
        let real_caller = CallerIdentity { uid: transaction.calling_uid(),
            pid: transaction.calling_pid() };
        self.real_caller = Some(real_caller);
        let launching = controller.supervisor.metrics_logger.notify_activity_launching(
            &guard, Arc::clone(&request.intent), None, real_calling_uid)
            .map_err(CallbackFailure::new)?;
        drop(guard);
        // The second original synchronized(mGlobalLock) remains held through
        // executeRequest and notifyActivityLaunched, not just through preflight.
        let execution_guard = controller.pending_remote_animations.global_lock.enter_monitor();
        let service = controller.service.lock().map_err(|_| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other,
                "ActivityStartController.mService field poisoned")))?.upgrade()
            .ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::NotFound, "ActivityStartController.mService released")))?;
        let root = service.lock_state().map_err(CallbackFailure::new)?
            .root_window_container.clone().ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::NotFound,
                    "ATMS.mRootWindowContainer is null during Home execute")))?;
        if let Some(focused_task) = root.top_display_focused_root_task_for_launch()? {
            focused_task.set_config_will_change(false);
        }
        // execute does not put restoreCallingIdentity in a finally. Its original outer
        // Binder dispatcher restores the transaction identity when executeRequest throws.
        // Preserve the same raw token and restore only after the normal request/log path.
        let original_identity = clear_calling_identity();
        use crate::native_activity_task_manager::activity_client_controller::home_handoff_diagnostic as diag;
        let diagnostic_object = self as *const Self as usize;
        let heavy_result = service.resolve_home_heavy_weight_switch(&request.activity_info_value());
        diag("ActivityStarter", "preflight.heavy.return", diagnostic_object, Some(heavy_result.is_ok()));
        heavy_result?;
        let mut request_log = String::new();
        let preflight = (|| -> Result<(bool, bool), CallbackFailure> {
            let activity_info = request.activity_info_value();
            if request.reason.is_empty() {
                let message: Vec<u16> = "Need to specify a reason.".to_utf16_vec();
                return Err(native_throwable_sdk::illegal_argument_message(
                    Some(&message)));
            }
            self.last_start_reason = Some(request.reason.clone());
            self.last_start_activity_time_ms = native_system_time::current_time_millis();
            let former = self.last_start_activity_record.take();
            drop(former);
            diag("ActivityStarter", "preflight.header.retired", diagnostic_object, None);
            let launch_mode = match activity_info.activity_launch_mode {
                0 => "LAUNCH_MULTIPLE", 1 => "LAUNCH_SINGLE_TOP", 2 => "LAUNCH_SINGLE_TASK",
                3 => "LAUNCH_SINGLE_INSTANCE", 4 => "LAUNCH_SINGLE_INSTANCE_PER_TASK",
                _ => "unknown",
            };
            let intent_text = request.intent.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).value.to_short_string();
            request_log = format!("START u{} {{{intent_text}}} with {launch_mode} from uid {}",
                activity_info.uid.div_euclid(100_000), request.calling_uid);
            if request.calling_uid != real_calling_uid && real_calling_uid != -1 {
                request_log.push_str(&format!(" (realCallingUid={real_calling_uid})"));
            }
            diag("ActivityStarter", "preflight.header.ready", diagnostic_object, None);
            let permission_result = controller.supervisor.check_start_any_activity_permission_for_home(0,
                request.calling_uid);
            diag("ActivityStarter", "preflight.permission.return", diagnostic_object, Some(permission_result.is_ok()));
            permission_result?;
            let intent = request.intent.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).value.clone();
            let component = intent.component.as_ref().ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::InvalidInput,
                    "Home executeRequest Intent has no resolved component")))?;
            let firewall_allowed = service.intent_firewall.check_start_activity(component, &intent,
                request.calling_uid, 0, activity_info.uid)?;
            // Java uses non-short-circuit `abort |=`: PermissionPolicy is called even when
            // IntentFirewall blocked the start. Home's callingPackage is the original null.
            let policy = service.permission_policy_internal().ok_or_else(||
                CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::NotFound,
                    "ATMS.getPermissionPolicyInternal returned null at Home executeRequest")))?;
            let policy_allowed = policy.check_start_activity(intent.action.as_deref(),
                request.calling_uid, None)?.allowed();
            // SafeActivityOptions.getOptions runs even when the prior abort flag is set.
            // This makeBasic Home object has no launchTaskId/transient/featureId/lockTask,
            // transition or remote-animation setters. Its first active checks are the
            // selected TDA and launch Display, each with its own original AMS permission call.
            let retained_options = request.options.as_ref().ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::InvalidInput,
                    "Home SafeActivityOptions has no original options")))?;
            // Read the original owner at getOptions' evaluation point. No cached
            // five-field shadow can bypass a later mutation of this same object.
            let options = native_framework::native_activity_options::
                home_options_from_reference(retained_options);
            let options_caller = request.options_caller.ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::InvalidInput,
                    "Home SafeActivityOptions has no captured caller")))?;
            let am = service.activity_manager_internal.lock().map_err(|_| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other,
                    "ATMS.mAmInternal field poisoned")))?.clone().ok_or_else(||
                CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::NotFound,
                    "ATMS.mAmInternal is null at Home display permission check")))?;
            controller.supervisor.check_home_launch_display_options(&options, options_caller,
                |pid, uid| am.check_internal_system_window_permission(pid, uid))?;
            // The remaining Home option with a permission guard is ACTIVITY_TYPE_HOME.
            // isSystemOrSystemUI returns immediately for the actual system UID. A future
            // non-system caller must run its STATUS_BAR_SERVICE check, not inherit this grant.
            if options.launch_activity_type != 0 && options_caller.uid != 1_000 {
                return Err(CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported,
                    "Home non-system launchActivityType STATUS_BAR_SERVICE check is not paired")));
            }
            // With the in-process Home setter chain the originating PendingIntent and thread
            // caller are null, while callingUid remains ROOT_UID. The original BAL controller
            // therefore takes its first allowlisted-UID branch when abort is false; code 2 has
            // no BAL_ALLOWED atom side effect. If another caller reaches this helper, it must
            // enter the unspecialized BAL path rather than inherit Home's result.
            if firewall_allowed && policy_allowed && request.calling_uid != 0 {
                return Err(CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported,
                    "Home BAL non-root caller branch is not paired")));
            }
            // mPendingRemoteAnimationRegistry lookup is enabled by Request's default true.
            // The original internal Home caller supplies a null callingPackage; this Native
            // registry presently has no nullable-package registration entry to consume.
            if controller.pending_remote_animations.entries.lock().map_err(|_|
                CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                    "PendingRemoteAnimationRegistry entries poisoned")))?
                .contains_key(&None) {
                return Err(CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported,
                    "Home null-package pending remote animation key is not paired")));
            }
            // ATMS.mController starts null; its setActivityController route remains outside this
            // Home batch. No Native controller has been installed on this original boot path.
            controller.factory.interceptor.intercept_home_until_registered_callbacks(&request,
                &service, &am, real_caller)?;
            // executeRequest checks abort after the interceptor and before Package's review
            // query. A blocked start needs START_ABORTED/ActivityOptions.abort, not a review read.
            if firewall_allowed && policy_allowed {
                let package = service.package_manager_internal_locked().ok_or_else(||
                    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::NotFound,
                        "ATMS.getPackageManagerInternalLocked returned null")))?;
                if package.is_permissions_review_required(
                    &activity_info.package_name,
                    activity_info.uid.div_euclid(100_000))? {
                    return Err(CallbackFailure::new(std::io::Error::new(
                        std::io::ErrorKind::Unsupported,
                        "Home permissions review needs original review Activity and IntentSender")));
                }
            }
            Ok((firewall_allowed, policy_allowed))
        })();
        diag("ActivityStarter", "preflight.return", diagnostic_object, Some(preflight.is_ok()));
        // An exception from executeRequest skips notifyActivityLaunched in the original
        // execute. Do not inject IntentFailed/trace retirement merely because a Native
        // dependency is not implemented: only the normal START_ABORTED/null-record branch
        // reaches ActivityMetricsLogger.abort(launchingState,"nothing launched").
        let mut request_result = 0; // The preceding heavy-weight check returned START_SUCCESS.
        let execution = (|| -> Result<(), CallbackFailure> {
        let (firewall_allowed, policy_allowed) = preflight?;
        if !firewall_allowed || !policy_allowed {
            // START_ABORTED follows interception and precedes the permission-review read.
            // ActivityOptions.abort on this makeBasic object only tests its originally null
            // mAnimationStartedListener; no animation listener setter exists in this Home
            // chain. There is also no resultRecord to receive RESULT_CANCELED.
            request_result = 102; // START_ABORTED; external translation occurs after metrics.
            return Ok(());
        }
        // Request.resolveInfo is null in the original internal startHomeActivity setter
        // chain, so auxiliaryInfo is not read or synthesized from ActivityInfo. The raw
        // PID map fallback happens after the review/installer branches and before Builder.
        let caller = if real_caller.pid > 0 {
            service.process_map.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .process_for_pid(real_caller.pid)
        } else { None };
        let configuration = root.global_configuration().map_err(|error|
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, error)))?;
        let record = root.build_home_activity_record(Arc::clone(&request.activity_info),
            Arc::clone(&request.intent), configuration, caller.as_ref(), 0,
            request.calling_uid, request.options.as_ref())?;
        self.last_start_activity_record = Some(Arc::clone(&record));
        if !service.is_home_process_uid(request.activity_info_value().uid) {
            service.resume_app_switches()?;
        }
        request_result = self.start_home_activity_unchecked(controller, &service, &root,
            &request, &record, real_caller)?;
        // Original executeRequest commits this result and the supplied out-array
        // slot before execute's metrics callback. A later exception leaves this
        // real tmpOutRecord prefix intact, without publishing lastHome yet.
        self.last_start_activity_result = request_result;
        let retired = std::mem::replace(&mut *controller.home_out_activity.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), self.last_start_activity_record.clone());
        drop(retired);
        Ok(())
        })();
        // Original executeRequest finally logs the current result even on an exception,
        // then clears only the request builder. No metrics/identity restoration is added
        // on that exceptional path.
        request_log.push_str(&format!(" result code={request_result}"));
        native_framework::native_log_output::info_record(
            native_framework::native_log_output::SYSTEM, "ActivityTaskManager", &request_log);
        request_log.clear();
        execution?;
        restore_calling_identity(original_identity);
        // executeRequest has already completed normally and identity is restored.
        // Only mDoResume chooses the launching record; the original request options
        // remain owned by Request even when setTargetRootTask cleared mOptions.
        let launching_record = if self.do_resume {
            self.last_start_activity_record.clone()
        } else { None };
        let created = self.start_activity.as_ref().zip(launching_record.as_ref())
            .map_or(false, |(created, launched)| std::ptr::eq(Arc::as_ptr(created).cast::<()>(), Arc::as_ptr(launched).cast::<()>()));
        controller.supervisor.metrics_logger.notify_basic_activity_launched(&execution_guard,
            &launching, request_result, created,
            launching_record.map(|activity| activity.metrics_record()))?;
        // ActivityStarter.getExternalResult: START_ABORTED is success only for
        // this original execute return; the stored internal result is unchanged.
        Ok(if request_result == 102 { 0 } else { request_result })
    }

    #[cfg(target_os = "android")]
    fn initialize_home_launch_state(&mut self, controller: &ActivityStartController,
        root: &Arc<dyn crate::native_activity_task_manager::ActivityTaskRootWindowManager>, request: &HomeStarterRequest,
        record: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>, real_caller: CallerIdentity)
        -> Result<(), CallbackFailure> {
        self.start_activity = Some(Arc::clone(record));
        self.intent=Some(request.intent.clone());
        self.options=request.options.clone();
        let params = controller.supervisor.calculate_launch_params(None, Some(record),
            request.options.as_ref(), Some(crate::native_activity_task_manager::launch_params::LaunchRequest {
                real_calling_pid: real_caller.pid, real_calling_uid: real_caller.uid as i32 }),
            crate::native_activity_task_manager::launch_params::Phase::Display)?;
        let preferred = match &params.preferred_area {
            Some(area) => Arc::clone(area), None => root.default_launch_task_display_area()?,
        };
        let info = record.activity_info();
        let launch_mode = record.launch_mode()?;
        self.launch_mode=launch_mode;
        let flags = request.intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .value.flags;
        let mut launch_flags = Self::adjust_launch_flags_to_document_mode(&info,
            launch_mode, flags);
        if launch_mode == 4 { launch_flags |= 0x1000_0000; }
        // Home has no resultTo/source/inTask and its actual basic options never set
        // launch-behind. NEW_DOCUMENT therefore requires the original NEW_TASK bit.
        if launch_flags & 0x0008_0000 != 0 { launch_flags |= 0x1000_0000; }
        if launch_flags & 0x1000_0000 != 0 && info.activity_document_launch_mode == 2 {
            launch_flags |= 0x0800_0000;
        }
        self.launch_flags=launch_flags;
        controller.supervisor.set_user_leaving(launch_flags & 0x0004_0000 == 0);
        let do_resume = record.show_to_current_user()?;
        self.do_resume=do_resume;
        if !do_resume { record.set_delayed_resume(true); }
        let display_id = preferred.display_id()?;
        // These reads occur even though basic Home's transientLaunch is false.
        let keyguard = controller.supervisor.keyguard_controller();
        let display_lock_and_occluded = keyguard.is_keyguard_locked(display_id)
            && keyguard.is_display_occluded(display_id);
        self.in_task_fragment=None;
        self.adding_to_task=false;
        self.home_launch = Some(HomeLaunchState { preferred_windowing_mode: params.windowing_mode,
            launch_params: params, preferred_area: preferred,
            target_task: None, target_root_task: None,
            display_lock_and_occluded });
        Ok(())
    }

    #[cfg(target_os = "android")]
    fn adjust_launch_flags_to_document_mode(info: &ResolvedActivity, launch_mode: i32,
        mut flags: u32) -> u32 {
        const NEW_DOCUMENT: u32 = 0x0008_0000;
        const MULTIPLE_TASK: u32 = 0x0800_0000;
        if flags & NEW_DOCUMENT != 0 && matches!(launch_mode, 2 | 3) {
            native_framework::native_log_output::info_record(
                native_framework::native_log_output::SYSTEM, "ActivityTaskManager",
                "Ignoring FLAG_ACTIVITY_NEW_DOCUMENT, launchMode is \"singleInstance\" or \"singleTask\"");
            flags &= !(NEW_DOCUMENT | MULTIPLE_TASK);
        } else {
            match info.activity_document_launch_mode {
                1 | 2 => flags |= NEW_DOCUMENT,
                3 if launch_mode != 4 || flags & NEW_DOCUMENT != 0 =>
                    flags &= !(NEW_DOCUMENT | MULTIPLE_TASK),
                _ => (),
            }
        }
        flags
    }

    #[cfg(target_os = "android")]
    fn prepare_home_task_selection(&mut self, controller: &ActivityStartController,
        root: &Arc<dyn crate::native_activity_task_manager::ActivityTaskRootWindowManager>, request: &HomeStarterRequest,
        record: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>, real_caller: CallerIdentity)
        -> Result<HomeTaskSelection, CallbackFailure> {
        // computeLaunchingTaskFlags: this internal Home request has no sourceRecord,
        // inTask, or resultTo. Those original null sources force NEW_TASK and remove
        // LAUNCH_ADJACENT, rather than relying on a typical Home Intent's flags.
        let launch = self.home_launch.as_mut().expect("setInitialState precedes task selection");
        if self.launch_flags & 0x1000_0000 == 0 {
            let description = request.intent.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).value.to_short_string();
            native_framework::native_log_output::warning_record(
                native_framework::native_log_output::SYSTEM, "ActivityTaskManager",
                &format!("startActivity called from non-Activity context; forcing Intent.FLAG_ACTIVITY_NEW_TASK for: {description}"));
            self.launch_flags |= 0x1000_0000;
        }
        self.launch_flags &= !0x0000_1000;
        request.intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .value.flags = self.launch_flags;
        let launch_flags = self.launch_flags;
        let launch_mode = self.launch_mode;
        let preferred = Arc::clone(&launch.preferred_area);
        let dream_stopping = controller.supervisor.has_stopping_dream_activity();
        let previous_top_task = match root.focused_root_task_in_area(&preferred)? {
            Some(task) => Some(task.top_leaf_task()?), None => None,
        };
        // Basic Home options have no launchTaskId setter. All five actual Home
        // fields remain on the same object; no fabricated invalid ID is consulted.
        let put_into_existing = (launch_flags & 0x1000_0000 != 0
            && launch_flags & 0x0800_0000 == 0) || matches!(launch_mode, 2 | 3);
        let reused_task = if put_into_existing {
            root.find_reusable_task(record, &preferred)?
        } else { None };
        // computeTargetTask reaches its first null branch when NEW_TASK is present
        // and source/inTask/resultTo are the original null internal Home inputs.
        let target_task = reused_task.clone();
        self.home_launch.as_mut().expect("launch state assigned").target_task = target_task.clone();
        let launch_task = target_task.as_ref().map(|task| Arc::clone(task).launch_task());
        let params = controller.supervisor.calculate_launch_params(launch_task.as_ref(),
            Some(record), request.options.as_ref(), Some(crate::native_activity_task_manager::launch_params::LaunchRequest {
                real_calling_pid: real_caller.pid, real_calling_uid: real_caller.uid as i32 }),
            crate::native_activity_task_manager::launch_params::Phase::Bounds)?;
        let preferred = match &params.preferred_area {
            Some(area) => Arc::clone(area), None => root.default_launch_task_display_area()?,
        };
        let launch = self.home_launch.as_mut().expect("launch state assigned");
        launch.preferred_windowing_mode = params.windowing_mode;
        launch.preferred_area = preferred;
        launch.launch_params = params;
        Ok(HomeTaskSelection { previous_top_task, reused_task, dream_stopping })
    }

    #[cfg(target_os = "android")]
    fn is_home_allowed_to_start(&self, service: &ActivityTaskManagerAuthority,
        root: &Arc<dyn crate::native_activity_task_manager::ActivityTaskRootWindowManager>, request: &HomeStarterRequest,
        record: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>) -> Result<i32, CallbackFailure> {
        let launch = self.home_launch.as_ref().expect("launch state assigned");
        let preferred = Arc::clone(&launch.preferred_area);
        let target = launch.target_task.clone();
        let launch_mode = self.launch_mode;
        if record.activity_type() == ACTIVITY_TYPE_HOME
            && !root.can_start_home_record_in_area(record, &preferred)? {
            native_framework::native_log_output::warning_record(
                native_framework::native_log_output::SYSTEM, "ActivityTaskManager",
                &format!("Cannot launch home on display area {}", preferred.display_id()?));
            return Ok(-96); // START_CANCELED
        }
        // The whole expression is evaluated even for the Home caller's admitted
        // BAL_ALLOW_ALLOWLISTED_UID code. Only the later BAL test short-circuits.
        let _block_bal_in_task = match &target {
            None => true,
            Some(task) => !task.is_uid_present(request.calling_uid)?
                || (launch_mode == 3 && Arc::clone(task).launch_task()
                    .configuration()?.window.windowing_mode == 2),
        };
        let intent = request.intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .value.clone();
        let lock_task_violation = match &target {
            None => service.is_new_task_lock_task_mode_violation(record, &intent)?,
            Some(task) => service.lock_task_blocks_existing_task(task)?,
        };
        if lock_task_violation {
            native_framework::native_log_output::error_record(
                native_framework::native_log_output::SYSTEM, "ActivityTaskManager",
                &format!("Attempted Lock Task Mode violation r={}", record.activity_info().class_name));
            return Ok(101); // START_RETURN_LOCK_TASK_MODE_VIOLATION
        }
        if !root.can_launch_record_on_display(record, &intent, preferred.display_id()?,
            target.as_ref(), target.is_none())? {
            native_framework::native_log_output::warning_record(
                native_framework::native_log_output::SYSTEM, "ActivityTaskManager",
                &format!("Abort to launch {} on display area {}",
                    record.activity_info().class_name, preferred.display_id()?));
            return Ok(102); // START_ABORTED
        }
        // checkActivitySecurityModel returns at its first code==ALLOWLISTED guard.
        // This code is the real internal system Home result of the preceding BAL
        // controller, not a newly inferred permission from a Native-only caller.
        Ok(0)
    }

    #[cfg(target_os = "android")]
    fn start_home_activity_inner(&mut self, controller: &ActivityStartController,
        service: &Arc<ActivityTaskManagerAuthority>,
        root: &Arc<dyn crate::native_activity_task_manager::ActivityTaskRootWindowManager>, request: &HomeStarterRequest,
        record: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>, real_caller: CallerIdentity)
        -> Result<i32, CallbackFailure> {
        self.initialize_home_launch_state(controller, root, request, record, real_caller)?;
        let selected = self.prepare_home_task_selection(controller, root, request, record,
            real_caller)?;
        let start_result = self.is_home_allowed_to_start(service, root, request, record)?;
        if start_result != 0 { return Ok(start_result); }
        let target = self.home_launch.as_ref().expect("setInitialState assigned").target_task.clone();
        let new_task = target.is_none();
        if let Some(target) = &target {
            if Arc::clone(target).remove_if_over_launch_weight()? { return Ok(102); }
            if target.top_non_finishing_activity_including_overlays()?.is_some() {
                return self.recycle_home_task(service, root, request, record, target);
            }
        }
        self.adding_to_task = true;
        let preferred = Arc::clone(&self.home_launch.as_ref().expect("launch state assigned")
            .preferred_area);
        let top_root = root.focused_root_task_in_area(&preferred)?;
        if let Some(top_root) = &top_root {
            let top = top_root.top_running_non_delayed_activity(None)?;
            if let Some(top) = top {
                // The component and user tests precede the actual app/thread read.
                let same_component = top.launch_params_persistence_identity()?.0
                    == record.launch_params_persistence_identity()?.0;
                let same_user = top.activity_info().uid.div_euclid(100_000)
                    == record.activity_info().uid.div_euclid(100_000);
                if same_component && same_user && top.attached_to_process()?
                    && (self.launch_flags & 0x2000_0000 != 0 || self.launch_mode == 1) {
                    return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                        "Home deliver-to-current-top/display-area suffix is not paired")));
                }
            }
        }
        if self.home_launch.as_ref().expect("launch state assigned").target_root_task.is_none() {
            let launch = self.home_launch.as_ref().expect("launch state assigned");
            let chosen = root.get_or_create_home_root_task(record, &launch.preferred_area,
                &launch.launch_params, target.as_ref())?;
            self.home_launch.as_mut().expect("launch state assigned").target_root_task = Some(chosen);
        }
        let target_root = self.home_launch.as_ref().expect("launch state assigned")
            .target_root_task.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if new_task {
            // setNewTask: Home source/voice/launch-behind are the original null
            // inputs, so affiliation is not invented and placement is toTop.
            let created = Arc::clone(&target_root).reuse_or_create_home_task(record,
                request.options.as_ref(), true)?;
            created.collect_existence_change()?;
            Arc::clone(&created).add_activity(Arc::clone(record))?;
        } else if self.adding_to_task {
            Arc::clone(target.as_ref().expect("existing target branch")).add_activity(Arc::clone(record))?;
        }
        if self.do_resume {
            Arc::clone(&target_root).root_task()?.move_to_front("reuseOrNewTask", target.as_ref())?;
            if !target_root.is_top_root_task_in_display_area()?
                && service.lock_state().map_err(CallbackFailure::new)?.active_dream_component.is_some()
                && !selected.dream_stopping {
                record.mark_launch_behind_dream();
            }
        }
        // Java evaluates the mUgmInternal receiver before getUriPermissionsLocked,
        // but a null receiver is dereferenced only after the same Record owner is
        // created. Null NeededUriGrants is passed to the real LocalService body.
        let ugm = service.uri_grants_internal_for_launch()?;
        let uri_owner = Arc::clone(record).uri_permission_owner()?;
        ugm.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .grant_uri_permission_unchecked_from_intent(None, &uri_owner)?;
        let started_task = record.task()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if new_task { Arc::clone(&started_task).log_create_task(record.activity_info().uid.div_euclid(100_000))?; }
        record.log_start_activity(30005, &started_task)?;
        started_task.clear_last_paused_activity()?;
        root.start_power_mode_launch_if_needed(false, record)?;
        let task_switch = !selected.previous_top_task.as_ref()
            .map_or(false, |previous| std::ptr::eq(Arc::as_ptr(previous).cast::<()>(), Arc::as_ptr(&started_task).cast::<()>()));
        Arc::clone(&target_root).start_home_activity_locked(Arc::clone(record), top_root.as_ref(),
            new_task, task_switch, request.options.as_ref())?;
        let launch = self.home_launch.as_ref().expect("launch state assigned");
        if self.do_resume {
            let top = started_task.top_running_activity_for_result()?;
            if !target_root.is_top_activity_focusable()? || top.as_ref().map_or(false, |top|
                top.is_task_overlay() && !std::ptr::eq(Arc::as_ptr(top).cast::<()>(), Arc::as_ptr(record).cast::<()>())) {
                target_root.ensure_activities_visible_for_start()?;
                Arc::clone(&target_root).execute_app_transition_for_start()?;
            } else {
                if target_root.is_top_activity_focusable()?
                    && !root.is_top_display_focused_root_task_for_start(&target_root)? {
                    Arc::clone(&target_root).move_to_front("startActivityInner", None)?;
                }
                root.resume_focused_tasks_top_activities(Some(&target_root), Some(record),
                    request.options.as_ref(), false)?;
            }
        }
        root.update_user_root_task_for_start(record.activity_info().uid.div_euclid(100_000), &target_root)?;
        service.add_recent_task_for_start(Arc::clone(&started_task))?;
        controller.supervisor.handle_non_resizable_home_task(&started_task,
            launch.preferred_windowing_mode, &launch.preferred_area)?;
        if record.is_launch_into_pip() {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "Root.moveActivityToPinnedRootTask launch-into-PiP receiver is not paired")));
        }
        Ok(0)
    }

    #[cfg(target_os = "android")]
    fn recycle_home_task(&mut self, service: &Arc<ActivityTaskManagerAuthority>,
        root: &Arc<dyn crate::native_activity_task_manager::ActivityTaskRootWindowManager>, request: &HomeStarterRequest,
        starting: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>, task: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>)
        -> Result<i32, CallbackFailure> {
        let top = task.top_non_finishing_activity_including_overlays()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let bottom = task.bottom_most_activity_for_launch()?;
        if top.is_task_overlay() || top.user_id_for_resume() != starting.user_id_for_resume()
            || top.launch_params_persistence_identity()?.0 != starting.launch_params_persistence_identity()?.0
            || !bottom.as_ref().is_some_and(|bottom| Arc::ptr_eq(bottom, &top))
            || !matches!(self.launch_mode, 2 | 3)
            || self.launch_flags & (0x0000_8000 | 0x0020_0000 | 0x0008_0000) != 0 {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "Home recycle requires additional activity clearing, reset, or reparenting")));
        }
        let launch = self.home_launch.as_ref().expect("Home launch state assigned");
        let preferred = Arc::clone(&launch.preferred_area);
        let target_root = Arc::clone(task).root_task()?;
        let proposed = root.get_or_create_home_root_task(starting, &preferred,
            &launch.launch_params, Some(task))?;
        if !Arc::ptr_eq(&target_root, &proposed) {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "Home recycle requires task reparenting across display roots")));
        }
        // The reused Home task already has its original base Intent. Preserve
        // that allocation. ActivityStarter only updates its TASK_ON_HOME bit.
        const TASK_ON_HOME: u32 = 0x0000_4000;
        let base = task.intent_for_recents_activation()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        {
            let mut base = base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            base.value.flags = (base.value.flags & !TASK_ON_HOME) | (self.launch_flags & TASK_ON_HOME);
        }
        root.start_power_mode_launch_if_needed(false, &top)?;
        self.home_launch.as_mut().expect("Home launch state assigned").target_root_task = Some(target_root.clone());
        let participant = Arc::clone(task).transition_participant()?;
        let hidden = service.get_transition_controller().is_transient_hide(participant.as_ref())?;
        let focused = root.focused_root_task_in_area(&preferred)?;
        let current = focused.map(|root| root.top_leaf_task()).transpose()?;
        let different = !current.as_ref().is_some_and(|current| Arc::ptr_eq(current, task));
        let moved = different && self.do_resume && !hidden;
        if moved {
            const BROUGHT_TO_FRONT: u32 = 0x0040_0000;
            request.intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .value.flags |= BROUGHT_TO_FRONT;
            Arc::clone(&target_root).move_to_front("bringingFoundTaskToFront", Some(task))?;
        }

        // Internal Home has no caller-supplied URI grants. Retain the real URI
        // permission owner and forward the existing request to this same Record.
        top.log_start_activity(30003, task)?;
        let grants = service.uri_grants_internal_for_launch()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        grants.grant_uri_permission_unchecked_from_intent(None, &Arc::clone(&top).uri_permission_owner()?)?;
        top.deliver_new_intent_for_launch(request.intent.clone(), starting.filtered_referrer_for_launch()?)?;
        if moved { top.show_starting_window_for_recycle()?; }
        if self.do_resume && !hidden {
            if !moved { Arc::clone(&target_root).move_to_front("intentActivityFound", Some(task))?; }
            root.resume_focused_tasks_top_activities(Some(&target_root), Some(&top), request.options.as_ref(), false)?;
            root.update_user_root_task_for_start(top.user_id_for_resume(), &target_root)?;
        } else {
            service.add_recent_task_for_start(Arc::clone(task))?;
        }
        self.last_start_activity_record = Some(top);
        Ok(if moved { 2 } else { 3 })
    }

    /// Original nested finally order: trace end -> result cleanup -> layout
    /// continuation. A failure from a finally replaces the pending inner failure.
    #[cfg(target_os = "android")]
    fn start_home_activity_unchecked(&mut self, controller: &ActivityStartController,
        service: &Arc<ActivityTaskManagerAuthority>,
        root: &Arc<dyn crate::native_activity_task_manager::ActivityTaskRootWindowManager>, request: &HomeStarterRequest,
        record: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>, real_caller: CallerIdentity)
        -> Result<i32, CallbackFailure> {
        let transition = service.get_transition_controller();
        let new_transition = if transition.is_shell_transitions_enabled() {
            let options = request.options.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let id = native_framework::native_activity_options::home_options_from_reference(options).launch_display_id;
            let display = root.display_for_activity_start_transition(id)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            transition.begin_home_start(display)?
        } else { None };
        // The internal Home producer supplies basic options with no remote transition.
        let mut result = -96; // START_CANCELED survives an exception from startActivityInner.
        let mut started_root = None;
        let body = (|| {
            service.defer_window_layout_for_launch()?;
            if transition.is_collecting() {
                transition.collect_transition_participant(Arc::clone(record).transition_participant()?, false)?;
            }
            const TAG: u64 = 1 << 5;
            native_framework::native_trace_client::trace_begin(TAG, Some("startActivityInner"));
            let inner = self.start_home_activity_inner(controller, service, root, request, record, real_caller);
            if let Ok(value) = &inner { result = *value; }
            native_framework::native_trace_client::trace_end(TAG);
            // Java invokes this finally even when Inner threw and result remains CANCELED.
            started_root = self.handle_home_start_result(controller, root, record, result,
                new_transition.is_some())?;
            inner?;
            if let Some(owned) = &new_transition {
                if started_root.is_some() && matches!(result, 0 | 2) {
                    let task = self.home_launch.as_ref().and_then(|launch| launch.target_task.clone());
                    let task = match task { Some(task) => Some(task), None => record.task()? };
                    let info = task.map(|task| task.task_info()).transpose()?;
                    transition.start_collected_home(owned, info)?;
                } else {
                    transition.abort_collected_transition(owned)?;
                }
            }
            Ok(())
        })();
        if body.is_err() {
            if let Some(owned) = &new_transition {
                if let Err(failure) = transition.abort_collected_transition(owned) {
                    native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM,
                        "ActivityTaskManager", &format!("Unable to abort failed Home transition: {failure}"));
                }
            }
        }
        let continuation = service.continue_window_layout_for_launch();
        continuation?;
        body?;
        let reported = self.last_start_activity_record.as_ref().unwrap_or(record);
        self.post_home_start_processing(controller, service, request, reported, real_caller,
            result, started_root.as_ref())?;
        Ok(result)
    }

    #[cfg(target_os = "android")]
    fn handle_home_start_result(&self, controller: &ActivityStartController,
        root: &Arc<dyn crate::native_activity_task_manager::ActivityTaskRootWindowManager>,
        record: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>, result: i32, owns_transition: bool)
        -> Result<Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>>, CallbackFailure> {
        let user_leaving = controller.supervisor.take_user_leaving();
        let current_task = record.task()?;
        let current_root = current_task.as_ref().map(|task| Arc::clone(task).root_task()).transpose()?;
        let started_root = current_root.or_else(|| self.home_launch.as_ref()
            .and_then(|launch| launch.target_root_task.clone()));
        if !matches!(result, 0..=99) || started_root.is_none() {
            if current_task.is_some() { Arc::clone(record).finish_if_possible("startActivity", true)?; }
            else if record.has_parent_for_start() {
                return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "Starter removeChild non-Task parent receiver is not paired")));
            }
            if let Some(task) = &started_root {
                if task.is_attached_for_start()? && !task.has_activity_for_start()?
                    && Arc::clone(task).launch_task().activity_type() != ACTIVITY_TYPE_HOME
                    && !task.created_by_organizer_for_start()? {
                    return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                        "Task.removeIfPossible failed-start empty root receiver is not paired")));
                }
            }
            return Ok(None);
        }
        let started_root = started_root.expect("successful result has a root above");
        // makeBasic Home options never set taskAlwaysOnTop or transientLaunch.
        if let Some(top) = started_root.top_running_activity_for_result()? {
            if top.should_update_configuration_for_display_changed()? {
                root.ensure_visibility_and_config_for_start(&top)?;
            }
        }
        if self.do_resume
            && root.has_visible_window_above_but_does_not_own_shade_for_start(record.launched_from_uid()?)? {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "StatusBarManagerInternal.collapsePanels visible-above-shade receiver is not paired")));
        }
        let service = controller.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let transition = service.get_transition_controller();
        let container = Arc::clone(record).window_container_identity();
        let is_started = matches!(result, 0 | 2);
        if is_started && transition.is_collecting() {
            transition.collect_transition_participant(Arc::clone(record).transition_participant()?, true)?;
        }
        if !user_leaving { transition.set_can_pip_on_finish(false)?; }
        if !owns_transition && is_started && !(result == 0 && record.is_resumed()) {
            transition.set_activity_start_ready(container.as_ref(), false)?;
        }
        Ok(Some(started_root))
    }

    #[cfg(target_os = "android")]
    #[allow(clippy::too_many_arguments)] // Original Starter locals, not a second launch carrier.
    fn post_home_start_processing(&self, controller: &ActivityStartController,
        service: &Arc<ActivityTaskManagerAuthority>, request: &HomeStarterRequest,
        record: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>, real_caller: CallerIdentity,
        result: i32, started_root: Option<&Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>>)
        -> Result<(), CallbackFailure> {
        // This internal Home producer never freezes RecentTasks reordering.
        if matches!(result, -100..=-1) { return Ok(()); } // isStartResultFatalError.
        controller.supervisor.report_waiting_activity_launched_for_start(record, result)?;
        let target = record.task()?.or_else(|| self.home_launch.as_ref()
            .and_then(|launch| launch.target_task.clone()));
        let Some(target) = target else { return Ok(()); };
        if started_root.is_none() || !target.is_attached_for_start()? { return Ok(()); }
        if matches!(result, 2 | 3) {
            Self::report_restart_attempt(service, &target)?;
        }
        if matches!(result, 0..=99) {
            let info = Self::home_interceptor_info(request, real_caller);
            service.notify_interceptors_activity_launched(target.task_info()?.as_ref(), &info)?;
        }
        Ok(())
    }

    #[cfg(target_os = "android")]
    fn home_interceptor_info(request: &HomeStarterRequest, real_caller: CallerIdentity)
        -> ActivityInterceptorInfo {
        let resolved = request.activity_info_value();
        let theme_resource = resolved.theme_resource_id();
        ActivityInterceptorInfo {
            caller: CallerIdentity { uid: request.calling_uid as u32, pid: -1 },
            real_caller,
            user_id: resolved.uid.div_euclid(100_000),
            intent: request.intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).value.clone(),
            resolved_type: None,
            calling_package: None,
            calling_feature_id: None,
            resolved: ActivityInterceptorResolved {
                package_name: resolved.package_name, activity_name: resolved.class_name, theme_resource,
            },
            checked_options_present: request.options.is_some(),
        }
    }

    #[cfg(target_os = "android")]
    fn report_restart_attempt(service: &ActivityTaskManagerAuthority,
        target: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>) -> Result<(), CallbackFailure> {
        let home_visible = target.home_task_visible_for_restart()?;
        let was_visible = target.top_non_finishing_activity()?.map_or(false, |activity|
            activity.is_visible_for_metrics());
        // The currently admitted Starter's Home request never clears the Task.
        service.task_change_notifications().notify_activity_restart_attempt(
            target.task_info()?, home_visible, false, was_visible)
    }

    /// The first check in `execute`, after `onExecutionStarted` and before metrics or either
    /// ATMS global-lock section. The caller of this step must still run `onExecutionComplete`
    /// in the original `finally`, including when this throws; tx1 is not published yet.
    #[allow(dead_code)] // Full Starter.execute/finally remains the tx1 publication gate.
    fn reject_intent_file_descriptors(intent: Option<&ParcelledIntent>) -> Result<(), CallbackFailure> {
        if intent.map_or(false, ParcelledIntent::has_file_descriptors) {
            let message: Vec<u16> = "File descriptors passed in Intent".to_utf16_vec();
            return Err(native_throwable_sdk::illegal_argument_message(
                Some(&message)));
        }
        Ok(())
    }
}

#[allow(dead_code)]
struct DefaultFactory {
    service: Mutex<Weak<ActivityTaskManagerAuthority>>,
    supervisor: Arc<ActivityTaskSupervisor>,
    interceptor: ActivityStartInterceptor,
    controller: Mutex<Weak<ActivityStartController>>,
    starter_pool: Mutex<Vec<ActivityStarter>>,
    starter_pool_capacity: usize,
}

#[allow(dead_code)]
struct PendingRemoteAnimationRegistry {
    global_lock: Arc<ActivityTaskGlobal>,
    handler: Handler,
    entries: Mutex<BTreeMap<Option<String>, PendingRemoteAnimation>>,
}

#[allow(dead_code)]
struct PendingRemoteAnimation {
    // The real RemoteAnimationAdapter/launch cookie is captured only when registered.
    registration_identity: u64,
}

#[allow(dead_code)]
struct BackgroundActivityStartController {
    service: Mutex<Weak<ActivityTaskManagerAuthority>>,
    supervisor: Arc<ActivityTaskSupervisor>,
}

#[cfg(target_os = "android")]
struct LastHomeActivityStart {
    result: i32,
    record: Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>,
}

#[allow(dead_code)]
pub(in crate::native_activity_task_manager) struct ActivityStartController {
    service: Mutex<Weak<ActivityTaskManagerAuthority>>,
    supervisor: Arc<ActivityTaskSupervisor>,
    factory: Arc<DefaultFactory>,
    pending_remote_animations: PendingRemoteAnimationRegistry,
    bal_controller: BackgroundActivityStartController,
    in_execution: Mutex<bool>,
    last_starter: Mutex<Option<Arc<Mutex<ActivityStarter>>>>,
    // Original independent lastHome fields and tmpOutRecord[0]. These are
    // written only at their startHomeActivity/executeRequest slots under Global;
    // the Mutex loans protect Rust storage, never callbacks or final retirement.
    #[cfg(target_os = "android")]
    last_home_activity_start: Mutex<LastHomeActivityStart>,
    #[cfg(target_os = "android")]
    home_out_activity: Mutex<Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>>>,
    checked_for_setup: Mutex<bool>,
}

impl ActivityStartController {
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn intercept_resolved_foreground_start(&self, activity: &ResolvedActivity,
        info: &ActivityInterceptorInfo, service: &ActivityTaskManagerAuthority,
        am: &ActivityManagerInternal)
        -> Result<(), CallbackFailure> {
        self.factory.interceptor.intercept_start(activity, info, service, am)
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn in_execution(&self) -> bool {
        *self.in_execution.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn post_start_activity_processing_for_last_starter(
        &self, service: &ActivityTaskManagerAuthority,
        record: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>,
    ) -> Result<(), CallbackFailure> {
        const START_TASK_TO_FRONT: i32 = 2;
        let last = self.last_starter.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let Some(last) = last else { return Ok(()); };
        self.supervisor.report_waiting_activity_launched_for_start(record, START_TASK_TO_FRONT)?;
        let (fallback, request) = {
            let last = last.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fallback = last.home_launch.as_ref().and_then(|launch| launch.target_task.clone());
            let request = last.home_request.as_ref().map(HomeStarterRequest::copy_from)
                .zip(last.real_caller);
            (fallback, request)
        };
        let Some(task) = record.task()?.or(fallback) else { return Ok(()); };
        if !task.is_attached_for_start()? { return Ok(()); }
        ActivityStarter::report_restart_attempt(service, &task)?;
        if let Some((request, caller)) = request {
            let info = ActivityStarter::home_interceptor_info(&request, caller);
            service.notify_interceptors_activity_launched(task.task_info()?.as_ref(), &info)?;
        }
        Ok(())
    }
    /// Original once-per-boot upgrade-setup check at realStart's focused-root suffix.
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn start_setup_activity(&self) -> Result<(), CallbackFailure> {
        if *self.checked_for_setup.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) { return Ok(()); }
        let service = self.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .upgrade().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other, "ActivityStartController.mService retired")))?;
        // getContentResolver precedes even the LOW_LEVEL factory-test short circuit.
        let resolver = service.context.content_resolver().map_err(|detail|
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, detail)))?;
        if service.factory_test_mode == native_framework::native_factory_test::FACTORY_TEST_LOW_LEVEL {
            return Ok(());
        }
        let settings = native_framework::native_content_settings_client::NativeAppContextSettingsClient::new(
            resolver, service.context.registration_user_id())
            .map_err(native_framework::native_content_runtime::ContentError::into_callback_failure)?;
        if settings.global_int("device_provisioned", 0)
            .map_err(native_framework::native_content_runtime::ContentError::into_callback_failure)? == 0 {
            return Ok(());
        }
        // A failed PM query still leaves this original flag set. No Rust field guard is
        // held across the synchronous Package call or its possible reentrant callbacks.
        *self.checked_for_setup.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = true;
        let package = service.context.package_manager()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        let candidates = package.upgrade_setup_activities()?;
        if !candidates.is_empty() {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "startSetupActivity selected upgrade Activity metadata/start receiver is not paired")));
        }
        Ok(())
    }

    /// Original internal startHomeActivity setter chain on a pooled ActivityStarter, after the
    /// selected WMS root HOME Task exists. This is distinct from the external tx1 preflight.
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn start_home_activity(&self, intent: Intent, activity_info: ResolvedActivity,
        reason: String, options: ActivityOptionsReference) -> Result<(), CallbackFailure> {
        let mut starter = self.factory.starter_pool.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .pop().unwrap_or_else(ActivityStarter::new);
        // ActivityStartController.startHomeActivity prefixes Root's display/user reason only
        // when obtaining the Starter; Root itself passes the unprefixed myReason.
        starter.set_home_request(intent, format!("startHomeActivity: {reason}"), activity_info);
        starter.set_home_activity_options(&options);
        *self.in_execution.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = true;
        let result = starter.execute_home_until_record(self);
        *self.in_execution.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = false;
        // Original onExecutionComplete obtains/updates mLastStarter before recycling the
        // executing Starter. Neither mirror nor recycle invents a record or successful result.
        let previous=self.last_starter.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let last=match previous {
            Some(last)=>last,
            None=>{
                let fields=self.factory.starter_pool.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .pop().unwrap_or_else(ActivityStarter::new);
                let last=Arc::new(Mutex::new(fields));
                *self.last_starter.lock().unwrap_or_else(std::sync::PoisonError::into_inner)=Some(last.clone());
                last
            }
        };
        let retired=last.lock().unwrap_or_else(std::sync::PoisonError::into_inner).mirror_from(&starter);
        drop(retired);
        // reset(true) clears the active start/request, not mLastStartActivityRecord.
        // A pooled instance can therefore retain that same record until its next request.
        starter.start_activity = None;
        starter.home_launch = None;
        starter.real_caller = None;
        starter.home_request = None;starter.intent=None;starter.options=None;
        starter.launch_mode = -1;starter.launch_flags=0;starter.do_resume=false;starter.adding_to_task=false;
        starter.in_task_fragment=None;
        let mut pool = self.factory.starter_pool.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if pool.len() < self.factory.starter_pool_capacity { pool.push(starter); }
        drop(pool);
        if let Ok(external_result) = &result {
            // execute's finally/onExecutionComplete has returned. The Home
            // result commits first; only then read the original temp out slot.
            self.last_home_activity_start.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .result = *external_result;
            let record = self.home_out_activity.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            let retired = std::mem::replace(&mut self.last_home_activity_start.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).record, record);
            drop(retired);
        }
        result.map(|_| ())
    }

    /// The first `startHomeActivity` step: one ActivityOptions.makeBasic object receives
    /// the four setters in Java order. The typed owner view is read only after the root HOME
    /// Task is obtained and resume deferral ends, at Starter's original evaluation slot.
    /// WMS supplies the token of the same live TaskDisplayArea selected by Root, not a new
    /// Binder or a copied display id. No Task/ActivityRecord is created at this preparation step.
    #[cfg(target_os = "android")]
    #[allow(dead_code)] // Called when WMS's real TaskDisplayArea invokes startHomeActivity.
    pub(in crate::native_activity_task_manager) fn prepare_home_options(&self, activity_info_name: &str, display_id: i32,
        task_display_area_token: &SpIBinder) -> ActivityOptionsReference {
        let options = ActivityOptionsReference::make_basic();
        options.set_launch_windowing_mode(WINDOWING_MODE_FULLSCREEN);
        if activity_info_name != RESOLVER_ACTIVITY_NAME {
            options.set_launch_activity_type(ACTIVITY_TYPE_HOME);
        }
        options.set_launch_display_id(display_id);
        options.set_launch_task_display_area(task_display_area_token);
        options
    }

    /// Original `checkTargetUser(... validateIncomingUser=true)` reached after ATMS's two
    /// SDK-sandbox gates. The controller uses its original mService and mService.mAmInternal,
    /// never a fresh AMS lookup or Alarm's differently attributed LocalService operation.
    #[allow(dead_code)] // The tx1 Binder dispatch and ActivityStarter are not publishable yet.
    pub(in crate::native_activity_task_manager) fn check_target_user_for_tx1(&self, caller: CallerIdentity,
        requested_user: i32) -> binder::Result<i32> {
        let service = self.service.lock().map_err(|_| Status::new_exception_str(
            ExceptionCode::ILLEGAL_STATE, Some("ActivityStartController.mService poisoned")))?
            .upgrade().ok_or_else(|| Status::new_exception_str(
                ExceptionCode::ILLEGAL_STATE, Some("ActivityStartController.mService released")))?;
        // Java reads mAmInternal directly here, without ATMS.mGlobalLock. The short Rust field
        // borrow only clones the same retained LocalService and ends before entering AMS.
        let activity_manager = service.activity_manager_internal.lock().map_err(|_|
            Status::new_exception_str(ExceptionCode::ILLEGAL_STATE,
                Some("ATMS.mAmInternal lock poisoned")))?
            .clone().ok_or_else(|| Status::new_exception_str(
                ExceptionCode::NULL_POINTER, Some("ATMS.mAmInternal is null")))?;
        activity_manager.handle_incoming_user_for_activity_start(caller.pid,
            i32::try_from(caller.uid).map_err(|_|
                Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT,
                    Some("invalid Binder calling UID")))?, requested_user)
    }

    pub(in crate::native_activity_task_manager) fn construct(
        supervisor: Arc<ActivityTaskSupervisor>,
        global_lock: Arc<ActivityTaskGlobal>,
        task_handler: &Handler,
        context: NativeApplicationContext,
    ) -> Arc<Self> {
        // The interceptor snapshots a null Root before WMS.main constructs that Root.
        let interceptor = ActivityStartInterceptor {
            service: Mutex::new(Weak::new()),
            supervisor: Arc::clone(&supervisor),
            initial_root: None,
            context,
        };
        let factory = Arc::new(DefaultFactory {
            service: Mutex::new(Weak::new()),
            supervisor: Arc::clone(&supervisor),
            interceptor,
            controller: Mutex::new(Weak::new()),
            starter_pool: Mutex::new(Vec::new()),
            starter_pool_capacity: MAX_STARTER_COUNT,
        });
        Arc::new_cyclic(|self_ref| {
            // AOSP mFactory.setController(this) precedes the animation registry and BAL owner.
            *factory
                .controller
                .lock()
                .unwrap_or_else(|error| error.into_inner()) = self_ref.clone();
            Self {
                service: Mutex::new(Weak::new()),
                supervisor: Arc::clone(&supervisor),
                factory: Arc::clone(&factory),
                pending_remote_animations: PendingRemoteAnimationRegistry {
                    global_lock,
                    handler: task_handler.clone(),
                    entries: Mutex::new(BTreeMap::new()),
                },
                bal_controller: BackgroundActivityStartController {
                    service: Mutex::new(Weak::new()),
                    supervisor,
                },
                in_execution: Mutex::new(false),
                last_starter: Mutex::new(None),
                #[cfg(target_os = "android")]
                last_home_activity_start: Mutex::new(LastHomeActivityStart { result: 0, record: None }),
                #[cfg(target_os = "android")]
                home_out_activity: Mutex::new(None),
                checked_for_setup: Mutex::new(false),
            }
        })
    }

    pub(in crate::native_activity_task_manager) fn bind_service(&self, service: Weak<ActivityTaskManagerAuthority>) {
        *self
            .service
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = service.clone();
        *self
            .factory
            .service
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = service.clone();
        *self
            .factory
            .interceptor
            .service
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = service.clone();
        *self
            .bal_controller
            .service
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = service;
    }
}

#[cfg(target_os="android")]
impl ActivityStartController {
    pub(in crate::native_activity_task_manager) fn dump_anr(&self,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,prefix:&[u16])
        ->Result<(),CallbackFailure>{
        use super::anr_diagnostics::prefixed;
        let mut dumped=false;
        let record=self.last_home_activity_start.lock().unwrap_or_else(std::sync::PoisonError::into_inner).record.clone();
        if let Some(record)=record {
            let result=self.last_home_activity_start.lock().unwrap_or_else(std::sync::PoisonError::into_inner).result;
            prefixed(writer,prefix,&format!("mLastHomeActivityStartResult={result}"))?;
            prefixed(writer,prefix,"mLastHomeActivityStartRecord:")?;
            let mut inner=prefix.to_vec();inner.extend([32,32]);record.dump_anr(writer,&inner)?;
            dumped=true;
        }
        let last=self.last_starter.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(last)=last {
            if !dumped {
                let result=self.last_home_activity_start.lock().unwrap_or_else(std::sync::PoisonError::into_inner).result;
                prefixed(writer,prefix,&format!("mLastHomeActivityStartResult={result}"))?;
            }
            prefixed(writer,prefix,"mLastStarter:")?;
            let mut inner=prefix.to_vec();inner.extend([32,32]);
            ActivityStarter::dump_anr(&last,self,writer,&inner)?;dumped=true;
        }
        if !dumped{prefixed(writer,prefix,"(nothing)")?;}
        // No lock/request/pool lease survives this synchronous output.
        Ok(())
    }
}
#[cfg(target_os="android")]
impl ActivityStarter {
    fn dump_anr(this:&Arc<Mutex<Self>>,controller:&ActivityStartController,
        writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,prefix:&[u16])->Result<(),CallbackFailure>{
        use super::anr_diagnostics::{prefixed,print,line};
        let service=controller.service.lock().unwrap_or_else(std::sync::PoisonError::into_inner).upgrade()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let root=service.lock_state().map_err(CallbackFailure::new)?.root_window_container.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        prefixed(writer,prefix,&format!("mCurrentUser={}",root.current_user().map_err(super::anr_diagnostics::native_error)?))?;
        let reason=this.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_start_reason.clone();
        prefixed(writer,prefix,&format!("mLastStartReason={}",reason.as_deref().unwrap_or("null")))?;
        print(writer,prefix)?;print(writer,&"mLastStartActivityTimeMs=".to_utf16_vec())?;
        let mut date=native_core_oj::native_simple_date_format_numeric::PatternFormat::default_date_time()?;
        let time=this.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_start_activity_time_ms;
        line(writer,&date.format(time)?)?;
        let result=this.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_start_activity_result;
        prefixed(writer,prefix,&format!("mLastStartActivityResult={result}"))?;
        for (last,label) in [(true,"mLastStartActivityRecord:"),(false,"mStartActivity:")] {
            let record={let fields=this.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if last{fields.last_start_activity_record.clone()}else{fields.start_activity.clone()}};
            if let Some(record)=record {
                prefixed(writer,prefix,label)?;let mut inner=prefix.to_vec();inner.extend([32,32]);
                record.dump_anr(writer,&inner)?;
            }
        }
        let intent=this.lock().unwrap_or_else(std::sync::PoisonError::into_inner).intent.clone();
        if let Some(intent)=intent {
            print(writer,prefix)?;print(writer,&"mIntent=".to_utf16_vec())?;
            let text=intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).to_string_original();
            line(writer,&text.to_utf16_vec())?;
        }
        let options=this.lock().unwrap_or_else(std::sync::PoisonError::into_inner).options.clone();
        if let Some(options)=options {
            print(writer,prefix)?;print(writer,&"mOptions=".to_utf16_vec())?;
            line(writer,&options.to_string_original()?)?;
        }
        print(writer,prefix)?;print(writer,&"mLaunchMode=".to_utf16_vec())?;
        let mode=this.lock().unwrap_or_else(std::sync::PoisonError::into_inner).launch_mode;
        let text=match mode{0=>"LAUNCH_MULTIPLE".to_owned(),1=>"LAUNCH_SINGLE_TOP".to_owned(),2=>"LAUNCH_SINGLE_TASK".to_owned(),
            3=>"LAUNCH_SINGLE_INSTANCE".to_owned(),4=>"LAUNCH_SINGLE_INSTANCE_PER_TASK".to_owned(),_=>format!("unknown={mode}")};
        print(writer,&text.to_utf16_vec())?;print(writer,prefix)?;
        let flags=this.lock().unwrap_or_else(std::sync::PoisonError::into_inner).launch_flags;
        print(writer,&format!("mLaunchFlags=0x{flags:x} mDoResume=").to_utf16_vec())?;
        let resume=this.lock().unwrap_or_else(std::sync::PoisonError::into_inner).do_resume;
        print(writer,&format!("{resume} mAddingToTask=").to_utf16_vec())?;
        let adding=this.lock().unwrap_or_else(std::sync::PoisonError::into_inner).adding_to_task;
        print(writer,&format!("{adding} mInTaskFragment=").to_utf16_vec())?;
        let fragment=this.lock().unwrap_or_else(std::sync::PoisonError::into_inner).in_task_fragment.clone();
        if fragment.is_some(){return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "ActivityStarter actual non-Task fragment diagnostic is not paired")));}
        line(writer,&"null".to_utf16_vec())
    }
}
