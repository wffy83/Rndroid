// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! The ordered prefix of the API-34 WMS instance constructor. This is retained only by the
//! WMS instance being assembled; it is not a publishable WindowManagerService.

use crate::native_activity_task_manager::{ActivityTaskManagerAuthority, WindowManagerGlobalLock};
use native_framework::native_activity_thread_runtime::NativeSystemActivityThread;
use native_framework::native_context_impl::NativeApplicationContext;
use native_device_config_system_server::SystemServerDeviceConfig;
use crate::display_service::local_service::DisplayManagerInternal;
use native_framework::native_handler_runtime::Handler;
use crate::native_input_configuration::InputManagerService;
use crate::native_phone_window_manager::PhoneWindowManager;
use native_framework::native_surface_control_client::Transaction;
use crate::window_manager::letterbox_configuration::LetterboxConfiguration;
use crate::window_manager::possible_display_info_mapper::PossibleDisplayInfoMapper;
use std::error::Error;
use std::io;
use std::sync::{Arc, Weak};

// The generated table is shared with later WMS constructor modules; this prefix consumes
// only its own resources, so the remaining IDs are intentionally unused in this scope.
#[allow(dead_code)]
mod resources {
    include!(concat!(
        env!("OUT_DIR"),
        "/wm_service_constructor_resource_ids.rs"
    ));
}
use resources::*;

type AnyError = Box<dyn Error + Send + Sync>;

/// Resource values are fields on the WMS instance, read exactly once in Java assignment order.
#[allow(dead_code)]
pub struct ConstructorResources {
    pub is_pc: bool,
    pub limited_alpha_compositing: bool,
    pub has_permanent_dpad: bool,
    pub draw_lock_timeout_millis: i32,
    pub allow_animations_in_low_power_mode: bool,
    pub max_ui_width: i32,
    pub disable_transition_animation: bool,
    pub per_display_focus_enabled: bool,
    pub assistant_on_top_of_dream: bool,
    pub skip_activity_relaunch_when_docking: bool,
}

impl ConstructorResources {
    fn read(context: &NativeApplicationContext) -> Result<Self, AnyError> {
        // Context.getPackageManager().hasSystemFeature(FEATURE_PC) precedes Resources access.
        let pm = context.package_manager()?.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "Context.getPackageManager() returned null",
            )
        })?;
        let is_pc = pm.has_system_feature(Some("android.hardware.type.pc"), 0)?;
        Ok(Self {
            is_pc,
            limited_alpha_compositing: context
                .context_boolean_classified(CONFIG_SF_LIMITEDALPHA)?,
            has_permanent_dpad: context.context_boolean_classified(CONFIG_HASPERMANENTDPAD)?,
            draw_lock_timeout_millis: context
                .context_integer_classified(CONFIG_DRAWLOCKTIMEOUTMILLIS)?,
            allow_animations_in_low_power_mode: context
                .context_boolean_classified(CONFIG_ALLOWANIMATIONSINLOWPOWERMODE)?,
            max_ui_width: context.context_integer_classified(CONFIG_MAXUIWIDTH)?,
            disable_transition_animation: context
                .context_boolean_classified(CONFIG_DISABLETRANSITIONANIMATION)?,
            per_display_focus_enabled: context
                .context_boolean_classified(CONFIG_PERDISPLAYFOCUSENABLED)?,
            assistant_on_top_of_dream: context
                .context_boolean_classified(CONFIG_ASSISTANTONTOPOFDREAM)?,
            skip_activity_relaunch_when_docking: context
                .context_boolean_classified(CONFIG_SKIPACTIVITYRELAUNCHWHENDOCKING)?,
        })
    }
}

/// Instance fields present immediately before `new WindowAnimator(this)`. The original
/// `mH` and `mAnimationHandler` field initializers run before the constructor body.
#[allow(dead_code)]
pub struct FirstBlock {
    /// WMS mH on DisplayThread.
    pub handler: Handler,
    /// Separate Handler on AnimationThread's Looper.
    pub animation_handler: Handler,
    /// The ATMS/WMS shared global monitor.
    pub global_lock: WindowManagerGlobalLock,
    /// The original ActivityTaskManagerService instance.
    pub atm: Weak<ActivityTaskManagerAuthority>,
    /// WMS mContext, retained from the main argument.
    pub context: NativeApplicationContext,
    /// Resources read in original constructor assignment order.
    pub resources: ConstructorResources,
    /// Boot-message flag passed to the constructor.
    pub show_boot_messages: bool,
    /// This WMS instance's LetterboxConfiguration.
    pub letterbox: Arc<LetterboxConfiguration>,
    /// The original InputManagerService instance.
    pub input: Arc<InputManagerService>,
    /// LocalServices DisplayManagerInternal value read at the original slot.
    pub display_manager_internal: Option<Arc<DisplayManagerInternal>>,
    /// This WMS instance's PossibleDisplayInfoMapper.
    pub possible_display_info_mapper: Arc<PossibleDisplayInfoMapper>,
    /// Initial SurfaceControl transaction from mTransactionFactory.
    pub transaction: Transaction,
    /// The same PhoneWindowManager passed by SystemServer.
    pub policy: Arc<PhoneWindowManager>,
}

impl FirstBlock {
    /// Called only after WMS's field initializers and LockGuard.installLock(this, INDEX_WINDOW)
    /// in WMS.main's DisplayThread runnable. `activity_thread` is the process-current object.
    #[allow(clippy::too_many_arguments)] // Original five arguments plus ordered native owners.
    pub fn construct(
        context: NativeApplicationContext,
        input: Arc<InputManagerService>,
        show_boot_messages: bool,
        policy: Arc<PhoneWindowManager>,
        atm: Arc<ActivityTaskManagerAuthority>,
        activity_thread: &NativeSystemActivityThread,
        device_config: SystemServerDeviceConfig,
        handler: Handler,
        animation_handler: Handler,
    ) -> Result<Self, AnyError> {
        let global_lock = atm.window_manager_global_lock();
        let resources = ConstructorResources::read(&context)?;
        let system_ui_context = activity_thread
            .system_ui_context(0)
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
        let letterbox = Arc::new(LetterboxConfiguration::new(system_ui_context, device_config)?);
        let display_manager_internal = DisplayManagerInternal::get().map(Arc::new);
        let possible_display_info_mapper =
            Arc::new(PossibleDisplayInfoMapper::new(display_manager_internal.clone()));
        let transaction = Transaction::new();
        Ok(Self {
            handler,
            animation_handler,
            global_lock,
            atm: Arc::downgrade(&atm),
            context,
            resources,
            show_boot_messages,
            letterbox,
            input,
            display_manager_internal,
            possible_display_info_mapper,
            transaction,
            policy,
        })
    }
}
