// Copyright (C) 2014 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original Dependency constructor/start and class-field publication.
//! Installing its Lazy.get creators never evaluates a provider. This selected
//! startup body does not offer arbitrary get/destroy/dump APIs before their
//! actual deferred owners are supplied by the concrete SysUI component.
use crate::{dump_manager::DumpManager,
    status_bar_content_insets_provider::StatusBarContentInsetsProvider,
    reference_component_providers::ReferenceSysUIProviders};
use native_application_abi::SourceBinding;
use native_handler_runtime::CallbackFailure;
use parking_lot::ReentrantMutex;
use std::{any::Any, cell::RefCell, sync::{Arc, Mutex, MutexGuard, Weak}};

#[derive(Clone, Copy, Eq, PartialEq)]
enum DependencyKey {
    // These are the ORIGINAL seven DependencyKey allocation identities, not
    // string equality with a Class key or arbitrary reflection/classloading.
    Named(&'static str),
    // Within this same loaded APP class cohort each original Class constant has
    // one stable key. No class lookup or constructor occurs during start.
    Class(&'static str),
}

const STATUS_BAR_CONTENT_INSETS: DependencyKey =
    DependencyKey::Class("com.android.systemui.statusbar.phone.StatusBarContentInsetsProvider");

// Exactly Dependency.java367-564, in original put order. The second element is
// the injected Lazy field to which the original method-reference binds.
// They are not Domain objects, fake references or pre-evaluated provider values.
const START_BINDINGS: &[(DependencyKey, &str)] = &[
    (DependencyKey::Named("TIME_TICK_HANDLER"), "mTimeTickHandler"),
    (DependencyKey::Named("BG_LOOPER"), "mBgLooper"),
    (DependencyKey::Named("MAIN_LOOPER"), "mMainLooper"),
    (DependencyKey::Named("MAIN_HANDLER"), "mMainHandler"),
    (DependencyKey::Named("MAIN_EXECUTOR"), "mMainExecutor"),
    (DependencyKey::Named("BACKGROUND_EXECUTOR"), "mBackgroundExecutor"),
    (DependencyKey::Class("com.android.systemui.plugins.ActivityStarter"), "mActivityStarter"),
    (DependencyKey::Class("com.android.systemui.broadcast.BroadcastDispatcher"), "mBroadcastDispatcher"),
    (DependencyKey::Class("com.android.systemui.util.sensors.AsyncSensorManager"), "mAsyncSensorManager"),
    (DependencyKey::Class("com.android.systemui.statusbar.policy.BluetoothController"), "mBluetoothController"),
    (DependencyKey::Class("android.hardware.SensorPrivacyManager"), "mSensorPrivacyManager"),
    (DependencyKey::Class("com.android.systemui.statusbar.policy.LocationController"), "mLocationController"),
    (DependencyKey::Class("com.android.systemui.statusbar.policy.RotationLockController"), "mRotationLockController"),
    (DependencyKey::Class("com.android.systemui.statusbar.policy.ZenModeController"), "mZenModeController"),
    (DependencyKey::Class("com.android.systemui.statusbar.policy.HotspotController"), "mHotspotController"),
    (DependencyKey::Class("com.android.systemui.statusbar.policy.CastController"), "mCastController"),
    (DependencyKey::Class("com.android.systemui.statusbar.policy.FlashlightController"), "mFlashlightController"),
    (DependencyKey::Class("com.android.systemui.statusbar.policy.KeyguardStateController"), "mKeyguardMonitor"),
    (DependencyKey::Class("com.android.keyguard.KeyguardUpdateMonitor"), "mKeyguardUpdateMonitor"),
    (DependencyKey::Class("com.android.systemui.statusbar.policy.UserSwitcherController"), "mUserSwitcherController"),
    (DependencyKey::Class("com.android.systemui.statusbar.policy.UserInfoController"), "mUserInfoController"),
    (DependencyKey::Class("android.hardware.display.NightDisplayListener"), "mNightDisplayListener"),
    (DependencyKey::Class("com.android.systemui.qs.ReduceBrightColorsController"), "mReduceBrightColorsController"),
    (DependencyKey::Class("com.android.systemui.statusbar.phone.ManagedProfileController"), "mManagedProfileController"),
    (DependencyKey::Class("com.android.systemui.statusbar.policy.NextAlarmController"), "mNextAlarmController"),
    (DependencyKey::Class("com.android.systemui.statusbar.policy.DataSaverController"), "mDataSaverController"),
    (DependencyKey::Class("com.android.systemui.statusbar.policy.AccessibilityController"), "mAccessibilityController"),
    (DependencyKey::Class("com.android.systemui.statusbar.policy.DeviceProvisionedController"), "mDeviceProvisionedController"),
    (DependencyKey::Class("com.android.systemui.plugins.PluginManager"), "mPluginManager"),
    (DependencyKey::Class("com.android.systemui.assist.AssistManager"), "mAssistManager"),
    (DependencyKey::Class("com.android.systemui.statusbar.policy.SecurityController"), "mSecurityController"),
    (DependencyKey::Class("com.android.systemui.util.leak.LeakDetector"), "mLeakDetector"),
    (DependencyKey::Named("LEAK_REPORT_EMAIL"), "mLeakReportEmail"),
    (DependencyKey::Class("com.android.systemui.util.leak.LeakReporter"), "mLeakReporter"),
    (DependencyKey::Class("com.android.systemui.util.leak.GarbageMonitor"), "mGarbageMonitor"),
    (DependencyKey::Class("com.android.systemui.tuner.TunerService"), "mTunerService"),
    (DependencyKey::Class("com.android.systemui.statusbar.NotificationShadeWindowController"), "mNotificationShadeWindowController"),
    (DependencyKey::Class("com.android.systemui.statusbar.window.StatusBarWindowController"), "mTempStatusBarWindowController"),
    (DependencyKey::Class("com.android.systemui.plugins.DarkIconDispatcher"), "mDarkIconDispatcher"),
    (DependencyKey::Class("com.android.systemui.statusbar.phone.StatusBarIconController"), "mStatusBarIconController"),
    (DependencyKey::Class("com.android.systemui.keyguard.ScreenLifecycle"), "mScreenLifecycle"),
    (DependencyKey::Class("com.android.systemui.keyguard.WakefulnessLifecycle"), "mWakefulnessLifecycle"),
    (DependencyKey::Class("com.android.systemui.fragments.FragmentService"), "mFragmentService"),
    (DependencyKey::Class("com.android.systemui.statusbar.policy.ExtensionController"), "mExtensionController"),
    (DependencyKey::Class("com.android.systemui.plugins.PluginDependencyProvider"), "mPluginDependencyProvider"),
    (DependencyKey::Class("com.android.settingslib.bluetooth.LocalBluetoothManager"), "mLocalBluetoothManager"),
    (DependencyKey::Class("com.android.systemui.plugins.VolumeDialogController"), "mVolumeDialogController"),
    (DependencyKey::Class("com.android.internal.logging.MetricsLogger"), "mMetricsLogger"),
    (DependencyKey::Class("com.android.systemui.statusbar.policy.AccessibilityManagerWrapper"), "mAccessibilityManagerWrapper"),
    (DependencyKey::Class("com.android.systemui.colorextraction.SysuiColorExtractor"), "mSysuiColorExtractor"),
    (DependencyKey::Class("com.android.systemui.tuner.TunablePadding.TunablePaddingService"), "mTunablePaddingService"),
    (DependencyKey::Class("com.android.systemui.ForegroundServiceController"), "mForegroundServiceController"),
    (DependencyKey::Class("com.android.systemui.UiOffloadThread"), "mUiOffloadThread"),
    (DependencyKey::Class("com.android.systemui.power.PowerUI.WarningsUI"), "mWarningsUI"),
    (DependencyKey::Class("com.android.systemui.statusbar.phone.LightBarController"), "mLightBarController"),
    (DependencyKey::Class("android.view.IWindowManager"), "mIWindowManager"),
    (DependencyKey::Class("com.android.systemui.recents.OverviewProxyService"), "mOverviewProxyService"),
    (DependencyKey::Class("com.android.systemui.navigationbar.NavigationModeController"), "mNavBarModeController"),
    (DependencyKey::Class("com.android.systemui.accessibility.AccessibilityButtonModeObserver"), "mAccessibilityButtonModeObserver"),
    (DependencyKey::Class("com.android.systemui.accessibility.AccessibilityButtonTargetsObserver"), "mAccessibilityButtonListController"),
    (DependencyKey::Class("com.android.systemui.power.EnhancedEstimates"), "mEnhancedEstimates"),
    (DependencyKey::Class("com.android.systemui.statusbar.VibratorHelper"), "mVibratorHelper"),
    (DependencyKey::Class("com.android.internal.statusbar.IStatusBarService"), "mIStatusBarService"),
    (DependencyKey::Class("android.util.DisplayMetrics"), "mDisplayMetrics"),
    (DependencyKey::Class("com.android.systemui.statusbar.phone.LockscreenGestureLogger"), "mLockscreenGestureLogger"),
    (DependencyKey::Class("com.android.systemui.shade.ShadeController"), "mShadeController"),
    (DependencyKey::Class("com.android.systemui.statusbar.NotificationRemoteInputManager.Callback"), "mNotificationRemoteInputManagerCallback"),
    (DependencyKey::Class("com.android.systemui.appops.AppOpsController"), "mAppOpsController"),
    (DependencyKey::Class("com.android.systemui.navigationbar.NavigationBarController"), "mNavigationBarController"),
    (DependencyKey::Class("com.android.systemui.accessibility.floatingmenu.AccessibilityFloatingMenuController"), "mAccessibilityFloatingMenuController"),
    (DependencyKey::Class("com.android.systemui.plugins.statusbar.StatusBarStateController"), "mStatusBarStateController"),
    (DependencyKey::Class("com.android.systemui.statusbar.NotificationLockscreenUserManager"), "mNotificationLockscreenUserManager"),
    (DependencyKey::Class("com.android.systemui.statusbar.NotificationMediaManager"), "mNotificationMediaManager"),
    (DependencyKey::Class("com.android.systemui.statusbar.notification.row.NotificationGutsManager"), "mNotificationGutsManager"),
    (DependencyKey::Class("com.android.systemui.statusbar.NotificationRemoteInputManager"), "mNotificationRemoteInputManager"),
    (DependencyKey::Class("com.android.systemui.statusbar.policy.SmartReplyConstants"), "mSmartReplyConstants"),
    (DependencyKey::Class("com.android.systemui.statusbar.NotificationListener"), "mNotificationListener"),
    (DependencyKey::Class("com.android.systemui.statusbar.notification.logging.NotificationLogger"), "mNotificationLogger"),
    (DependencyKey::Class("com.android.systemui.statusbar.phone.KeyguardDismissUtil"), "mKeyguardDismissUtil"),
    (DependencyKey::Class("com.android.systemui.statusbar.SmartReplyController"), "mSmartReplyController"),
    (DependencyKey::Class("com.android.systemui.statusbar.policy.RemoteInputQuickSettingsDisabler"), "mRemoteInputQuickSettingsDisabler"),
    (DependencyKey::Class("com.android.keyguard.clock.ClockManager"), "mClockManager"),
    (DependencyKey::Class("com.android.systemui.privacy.PrivacyItemController"), "mPrivacyItemController"),
    (DependencyKey::Class("com.android.systemui.shared.system.ActivityManagerWrapper"), "mActivityManagerWrapper"),
    (DependencyKey::Class("com.android.systemui.shared.system.DevicePolicyManagerWrapper"), "mDevicePolicyManagerWrapper"),
    (DependencyKey::Class("com.android.systemui.shared.system.PackageManagerWrapper"), "mPackageManagerWrapper"),
    (DependencyKey::Class("com.android.systemui.statusbar.policy.SensorPrivacyController"), "mSensorPrivacyController"),
    (DependencyKey::Class("com.android.systemui.dock.DockManager"), "mDockManager"),
    (DependencyKey::Class("android.app.INotificationManager"), "mINotificationManager"),
    (DependencyKey::Class("com.android.systemui.model.SysUiState"), "mSysUiStateFlagsContainer"),
    (DependencyKey::Class("android.app.AlarmManager"), "mAlarmManager"),
    (DependencyKey::Class("com.android.keyguard.KeyguardSecurityModel"), "mKeyguardSecurityModel"),
    (DependencyKey::Class("com.android.systemui.statusbar.phone.DozeParameters"), "mDozeParameters"),
    (DependencyKey::Class("android.app.IWallpaperManager"), "mWallpaperManager"),
    (DependencyKey::Class("com.android.systemui.statusbar.CommandQueue"), "mCommandQueue"),
    (DependencyKey::Class("com.android.systemui.tracing.ProtoTracer"), "mProtoTracer"),
    (DependencyKey::Class("com.android.systemui.util.DeviceConfigProxy"), "mDeviceConfigProxy"),
    (DependencyKey::Class("com.android.systemui.telephony.TelephonyListenerManager"), "mTelephonyListenerManager"),
    (DependencyKey::Class("com.android.systemui.statusbar.phone.AutoHideController"), "mAutoHideController"),
    (DependencyKey::Class("com.android.systemui.screenrecord.RecordingController"), "mRecordingController"),
    (DependencyKey::Class("com.android.systemui.media.dialog.MediaOutputDialogFactory"), "mMediaOutputDialogFactory"),
    (DependencyKey::Class("com.android.systemui.statusbar.events.SystemStatusAnimationScheduler"), "mSystemStatusAnimationSchedulerLazy"),
    (DependencyKey::Class("com.android.systemui.statusbar.events.PrivacyDotViewController"), "mPrivacyDotViewControllerLazy"),
    (DependencyKey::Class("com.android.systemui.qs.tiles.dialog.InternetDialogFactory"), "mInternetDialogFactory"),
    (DependencyKey::Class("com.android.systemui.navigationbar.gestural.EdgeBackGestureHandler.Factory"), "mEdgeBackGestureHandlerFactoryLazy"),
    (DependencyKey::Class("com.android.internal.logging.UiEventLogger"), "mUiEventLogger"),
    (DependencyKey::Class("com.android.systemui.flags.FeatureFlags"), "mFeatureFlagsLazy"),
    (STATUS_BAR_CONTENT_INSETS, "mContentInsetsProviderLazy"),
    (DependencyKey::Class("com.android.systemui.statusbar.notification.stack.NotificationSectionsManager"), "mNotificationSectionsManagerLazy"),
    (DependencyKey::Class("com.android.systemui.statusbar.phone.ScreenOffAnimationController"), "mScreenOffAnimationController"),
    (DependencyKey::Class("com.android.systemui.statusbar.notification.stack.AmbientState"), "mAmbientStateLazy"),
    (DependencyKey::Class("com.android.systemui.statusbar.notification.collection.render.GroupMembershipManager"), "mGroupMembershipManagerLazy"),
    (DependencyKey::Class("com.android.systemui.statusbar.notification.collection.render.GroupExpansionManager"), "mGroupExpansionManagerLazy"),
    (DependencyKey::Class("com.android.systemui.statusbar.phone.SystemUIDialogManager"), "mSystemUIDialogManagerLazy"),
    (DependencyKey::Class("com.android.systemui.animation.DialogLaunchAnimator"), "mDialogLaunchAnimatorLazy"),
    (DependencyKey::Class("com.android.systemui.settings.UserTracker"), "mUserTrackerLazy"),
];

struct LazyDependencyCreator {
    _field: &'static str,
    _component: Weak<ReferenceSysUIProviders>,
    // Weak Application identity plus separate code metadata: no reverse strong
    // Application/component edge is put into the original static Dependency.
    _source: SourceBinding,
}
struct Fields {
    dependencies: Vec<(DependencyKey, Arc<dyn Any + Send + Sync>)>,
    providers: Vec<(DependencyKey, Arc<LazyDependencyCreator>)>,
}
/// Native owner of this image's original Dependency.sDependency class field.
/// The real image/factory owns it; it is NOT a Framework/global root service.
pub struct DependencyClassFields {
    instance: Mutex<Option<Arc<Dependency>>>,
}
impl DependencyClassFields {
    /// Constructs this original owner object without evaluating unrelated lazy providers.
    pub fn new() -> Arc<Self> {
        Arc::new(Self { instance: Mutex::new(None) })
    }
    fn set_instance(&self, dependency: Arc<Dependency>) {
        // Original single static assignment. Foreign fields of the displaced
        // same-class instance are retired outside the storage mutex.
        let retired = lock(&self.instance).replace(dependency);
        drop(retired);
    }

    /// Original Dependency.get from the PhoneStatusBarView constructor.
    pub(crate) fn status_bar_content_insets(&self) -> Result<Arc<StatusBarContentInsetsProvider>, CallbackFailure> {
        let dependency = lock(&self.instance).clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let monitor = dependency.fields.lock();
        if let Some(existing) = monitor.borrow().dependencies.iter()
            .find(|(key, _)| *key == STATUS_BAR_CONTENT_INSETS).map(|(_, value)| value.clone()) {
            return existing.downcast().map_err(|_| native_throwable_sdk::class_cast_message(None));
        }
        let creator = monitor.borrow().providers.iter()
            .find(|(key, _)| *key == STATUS_BAR_CONTENT_INSETS).map(|(_, creator)| creator.clone())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let _root = creator._source.rooted().ok_or_else(retired_source)?;
        let component = creator._component.upgrade().ok_or_else(retired_source)?;
        let value = component.status_bar_content_insets_provider()?;
        monitor.borrow_mut().dependencies.push((STATUS_BAR_CONTENT_INSETS, value.clone()));
        Ok(value)
    }

    pub(crate) fn sys_ui_component(&self) -> Result<Arc<ReferenceSysUIProviders>, CallbackFailure> {
        let dependency = lock(&self.instance).clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let _source = dependency.source.rooted().ok_or_else(retired_source)?;
        dependency.component.upgrade().ok_or_else(retired_source)
    }
}

/// Same original injected Dependency instance. The constructor is genuinely
/// empty apart from its original map field initializers. Dagger member injection
/// follows construction; DumpManager is evaluated before the Lazy assignments.
pub struct Dependency {
    fields: ReentrantMutex<RefCell<Fields>>,
    dump_manager: Mutex<Option<Arc<DumpManager>>>,
    component: Weak<ReferenceSysUIProviders>,
    // sDependency owns this object; the reverse class-field edge must not root
    // the same class holder. The active Initializer call owns that holder.
    class_fields: Weak<DependencyClassFields>,
    source: SourceBinding,
}
impl Dependency {
    /// Constructs the same original Dependency then evaluates only its non-lazy DumpManager injection.
    pub fn construct_and_inject(component: &Arc<ReferenceSysUIProviders>,
        source: SourceBinding, class_fields: &Arc<DependencyClassFields>)
        -> Result<Arc<Self>, CallbackFailure> {
        let value = Arc::new(Self {
            fields: ReentrantMutex::new(RefCell::new(Fields {
                dependencies: Vec::new(), providers: Vec::new(),
            })),
            dump_manager: Mutex::new(None),
            component: Arc::downgrade(component),
            class_fields: Arc::downgrade(class_fields), source,
        });
        // This is the actual DumpManager getter. No Lazy<T>.get is called by
        // Dependency's generated members injection, including unused fields.
        let dump = component.dependency_dump_manager()?;
        let retired = lock(&value.dump_manager).replace(dump);
        drop(retired);
        Ok(value)
    }

    /// Original unsynchronized startup is on its actual Initializer caller.
    /// It puts every real lazy field creator and then commits sDependency; it
    /// does not construct Domain objects, invoke startables or set readiness.
    pub fn start(self: &Arc<Self>, class_fields: &DependencyClassFields)
        -> Result<(), CallbackFailure> {
        // The Initializer already retains its Application through this call;
        // this Arc owns the Dependency state and all creators being published.
        let result: Result<(), CallbackFailure> = {
            for &(key, field) in START_BINDINGS {
                let creator = Arc::new(LazyDependencyCreator {
                    _field: field, _component: self.component.clone(),
                    _source: self.source.clone(),
                });
                let retired = {
                    let monitor = self.fields.lock();
                    let mut fields = monitor.borrow_mut();
                    if let Some((_, stored)) = fields.providers.iter_mut()
                        .find(|(registered, _)| *registered == key) {
                        Some(std::mem::replace(stored, creator))
                    } else {
                        fields.providers.push((key, creator));
                        None
                    }
                };
                // No storage borrow spans destruction of the old Lazy metadata.
                drop(retired);
            }
            class_fields.set_instance(self.clone());
            Ok(())
        };
        result
    }
}
impl crate::system_ui_initializer::Dependency for Dependency {
    fn start(self: Arc<Self>) -> Result<(), CallbackFailure> {
        let class_fields = self.class_fields.upgrade().ok_or_else(retired_source)?;
        Dependency::start(&self, &class_fields)
    }
}
fn retired_source() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::BrokenPipe,
        "NativeBoundary: Dependency startup's published Application was retired"))
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
