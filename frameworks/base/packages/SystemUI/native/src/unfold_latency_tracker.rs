// Copyright (C) 2021 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original UnfoldLatencyTracker constructor and its configuration-selected init.
//! This is not a replacement for enabled fold callbacks, transition tracking or
//! a complete SysUIComponent. In the selected product the actual array is empty;
//! all seven constructor providers still execute before init reads it again.
use crate::{screen_lifecycle::ScreenLifecycle, sysui_initialization_ids as ids};
use native_application_client::InwardApplicationContext;
use native_context_sdk::{ContentResolver, Context, DeviceStateManager};
use native_handler_runtime::CallbackFailure;
use native_latency_tracker_sdk::LatencyTracker;
use native_thread_pool_executor_client::SingleThreadExecutor;
use std::sync::Arc;

/// Actual optional progress object; enabled implementations are not synthesized
/// from an empty enum or a successful callback.
pub trait TransitionProgressProvider: Send + Sync {}

pub use native_systemui_unfold::ResourceUnfoldTransitionConfig;

/// The original globally scoped Optional, not a hard-coded empty provider.
pub struct ProgressProviderValue {
    pub provider: Option<Arc<dyn TransitionProgressProvider>>,
}
impl ProgressProviderValue {
    pub fn from_config(config: &ResourceUnfoldTransitionConfig)
        -> Result<Arc<Self>, CallbackFailure> {
        // The assisted factory and tracing listener are pure construction
        // arguments in this false branch. Their providers do not evaluate the
        // ContentResolver or the physics/fixed-timing Provider.get calls.
        let _trace_name = "systemui#FoldUnfoldTransitionInProgress";
        if !config.is_enabled()? { return Ok(Arc::new(Self { provider: None })); }
        Err(unpaired("enabled UnfoldSharedInternalModule progress provider is not paired"))
    }
}

/// Original DeviceStateManager.FoldStateListener field construction, including
/// the first resource read and initial nullable result. It is not registered by
/// constructing the UnfoldLatencyTracker.
struct FoldStateListener {
    _folded_device_states: Vec<i32>,
    _last_result: Option<bool>,
}
impl FoldStateListener {
    fn new(context: &Context) -> Result<Self, CallbackFailure> {
        let folded_device_states = folded_states(context)?;
        Ok(Self { _folded_device_states: folded_device_states, _last_result: None })
    }
}

/// Same original constructor fields. The Context inverse edge is inward weak;
/// no callback/accepted work is rooted only by this field.
pub struct UnfoldLatencyTracker {
    _latency_tracker: LatencyTracker,
    _device_state_manager: DeviceStateManager,
    _transition_progress_provider: Option<Arc<dyn TransitionProgressProvider>>,
    _ui_bg_executor: Arc<SingleThreadExecutor>,
    context: InwardApplicationContext,
    _content_resolver: ContentResolver,
    _screen_lifecycle: Arc<ScreenLifecycle>,
    _folded: Option<bool>,
    _is_transition_enabled: Option<bool>,
    _fold_state_listener: FoldStateListener,
}
impl UnfoldLatencyTracker {
    #[allow(clippy::too_many_arguments)] // Original seven constructor fields.
    pub fn new(latency_tracker: LatencyTracker, device_state_manager: DeviceStateManager,
        transition_progress_provider: Option<Arc<dyn TransitionProgressProvider>>,
        ui_bg_executor: Arc<SingleThreadExecutor>, context: InwardApplicationContext,
        content_resolver: ContentResolver, screen_lifecycle: Arc<ScreenLifecycle>)
        -> Result<Arc<Self>, CallbackFailure> {
        let source = context.rooted()?;
        let listener = FoldStateListener::new(&Context::from_borrowed(source.as_abi()))?;
        Ok(Arc::new(Self { _latency_tracker: latency_tracker,
            _device_state_manager: device_state_manager,
            _transition_progress_provider: transition_progress_provider,
            _ui_bg_executor: ui_bg_executor, context, _content_resolver: content_resolver,
            _screen_lifecycle: screen_lifecycle, _folded: None, _is_transition_enabled: None,
            _fold_state_listener: listener }))
    }

    /// Original SysUIComponent.init invokes this unconditionally. Only the
    /// resource test inside init suppresses callback/observer registration.
    pub fn init(&self) -> Result<(), CallbackFailure> {
        let source = self.context.rooted()?;
        let folded_device_states = folded_states(&Context::from_borrowed(source.as_abi()))?;
        if folded_device_states.is_empty() { return Ok(()); }
        Err(unpaired("foldable UnfoldLatencyTracker registration is not paired"))
    }
}
fn folded_states(context: &Context) -> Result<Vec<i32>, CallbackFailure> {
    context.context_resources().map_err(|original| original.into_callback_failure())?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?
        .int_array(ids::CONFIG_FOLDEDDEVICESTATES)
        .map_err(|original| original.into_callback_failure())
}
fn unpaired(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}

