// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! The actual Home WindowState. Its WindowContainer, input handle and channel belong
//! to this allocation; WindowId is the original weak view, not a window registry.
#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::window_manager::activity_record::{ActivityRecord, ActivityStartingData};
use crate::window_manager::display_area::{AreaParent, DisplayAreaObject, WindowContainerState,
    WindowContainerRemovalListener, PendingTransactionLease, MagnificationContainer};
use crate::window_manager::display_content::DisplayContent;
use crate::window_manager::input_window_handle_wrapper::InputWindowHandleWrapper;
use crate::window_manager::session::Session;
#[path = "window_state_insets.rs"]
mod insets_animation;
#[path="window_gesture_exclusion.rs"] mod gesture_exclusion;
#[path="diagnostics/window_state.rs"] mod anr_diagnostics;
use crate::window_manager::window_frames::WindowFrames;
use crate::window_manager::window_token::{WindowTokenReference, WeakWindowTokenReference, WindowToken};
use crate::window_manager::window_state_animator::WindowStateAnimator;
use crate::window_manager::wms_instance::WindowManagerService;
use crate::window_manager::window_container_sync::{ContainerSync, METHOD_BLAST, SYNC_NONE, WAITING_FOR_DRAW};
use crate::window_manager::root_window_container::{RootDisplayChild, RootWindowState};
use binder::{SpIBinder, binder_impl::IBinderInternal};
use crate::native_activity_task_manager::{ActivityTaskSyncGroup, ActivityTaskSyncMember};
use native_framework::native_activity_thread_runtime::NativeContextAppOpsManager;
use native_framework::native_binder_death::failure::status_to_callback_failure;
use native_framework::native_binder_death::BinderDeathRecipient;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_configuration::{Configuration, MergedConfiguration,
    ConfigurationFieldAccess, ConfigurationReference, set_to_fields_original,
    update_from_field_sources_original, diff_field_sources_original};
use crate::window_manager::root_window_container::configuration_container::{self as configuration_phase,
    ConfigurationContainerMember as ConfigurationMember,
    ConfigurationContainerMemberFields as ConfigurationMemberFields, ConfigurationTreeSource};
use native_framework::native_graphics_region_client::Region;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_protolog_owner;
use native_framework::native_framework_input_channel::InputChannel;
use native_framework::native_input_window_handle::InputWindowHandle;
use native_framework::native_insets_source_client::InsetsSource;
use native_framework::InsetsState;
use native_framework::native_graphics_matrix_client::Matrix;
use native_framework::native_rect::Rect;
use native_framework::native_surface_control_client::{SurfaceControl, SurfaceControlBuilder,
    SurfaceCreateError, Transaction};
use native_framework::native_window_container_token_client::WindowContainerIdentity;
use native_framework::native_window_session_client::{KeepClearRect, KeepClearRectList};
use native_framework::native_window_manager_layout_params::WindowAttributes;
use crate::native_phone_window_manager::PhoneWindowManager;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, Weak};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};

const MODE_ALLOWED: i32 = 0;
const MODE_DEFAULT: i32 = 3;

/// Escaping lease to the same WindowState and its original WindowToken allocation.
/// Hierarchy children are inward WindowState Arcs; this value roots the parent when
/// a window escapes a traversal/removal. It has no business state or alternate identity.
#[derive(Clone)]
pub(in crate::window_manager) struct WindowStateReference {
    pub(in crate::window_manager) window: Arc<WindowState>,
    pub(in crate::window_manager) token: WindowTokenReference,
    // Every escaping lease shares this WindowState's native parent-root link.
    // setParent updates that link along with the sole canonical mParent. A parent
    // window lease shares its own link, so ancestor changes are not snapshots.
    _parent_roots: Arc<WindowParentRoots>,
}
impl std::ops::Deref for WindowStateReference {
    type Target = WindowState;
    fn deref(&self) -> &Self::Target { &self.window }
}

impl crate::native_activity_task_manager::TransitionExitWindow for WindowStateReference {
    fn exit_window_identity(&self) -> usize { Arc::as_ptr(&self.window) as usize }

    fn finish_exit_if_released(&self, controller: &crate::native_activity_task_manager::ActivityTaskTransitionController)
        -> Result<bool, CallbackFailure> {
        if self.is_animating_exit() && self.has_surface()
            && !controller.is_container_in_transition(self.window.as_ref())? {
            self.on_exit_animation_done()?;
        }
        Ok(!self.is_animating_exit() || !self.has_surface())
    }
}

impl ContainerSync for WindowStateReference {
    fn with_sync_container<T>(&self, body: impl FnOnce(&mut WindowContainerState) -> T)
        -> Result<T, CallbackFailure> {
        Ok(self.with_container(body))
    }
    fn sync_children(&self) -> Result<Vec<Arc<dyn DisplayAreaObject>>, CallbackFailure> {
        self.animation_children()
    }
    fn sync_parent(&self) -> Option<AreaParent> { self.parent_for_ordering() }
    fn retained_sync_member(&self) -> Result<Arc<dyn ActivityTaskSyncMember>, CallbackFailure> {
        Ok(Arc::new(self.clone()))
    }
}

impl ActivityTaskSyncMember for WindowStateReference {
    fn sync_identity(&self) -> *const () { Arc::as_ptr(&self.window).cast() }
    fn sync_identity_hash(&self) -> i32 {
        native_core_oj::native_java_lang_object::identity_hash_code(&self.object_hash)
    }
    fn sync_object_to_string(&self) -> Result<Vec<u16>, CallbackFailure> { Ok(self.diagnostic_string()) }
    fn is_sync_window_state(&self) -> bool { true }
    fn is_sync_visible_requested(&self) -> Result<bool, CallbackFailure> {
        Ok(self.is_visible_requested())
    }
    fn sync_fills_parent(&self) -> Result<bool, CallbackFailure> {
        Ok(self.window_type() == 3 /* TYPE_APPLICATION_STARTING */)
    }
    fn own_sync_group(&self) -> Result<Option<Arc<dyn ActivityTaskSyncGroup>>, CallbackFailure> {
        self.container_own_group()
    }
    fn inherited_sync_group(&self) -> Result<Option<Arc<dyn ActivityTaskSyncGroup>>, CallbackFailure> {
        self.get_sync_group()
    }
    fn set_sync_group(&self, group: Arc<dyn ActivityTaskSyncGroup>, replace: bool)
        -> Result<(), CallbackFailure> {
        self.set_container_group(group, replace)
    }
    fn prepare_sync(&self) -> Result<bool, CallbackFailure> {
        if !self.draw_handlers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty() {
            native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM,
                "WindowManager", &format!("prepareSync with pending draw handlers for {}",
                    String::from_utf16_lossy(&self.diagnostic_string())));
        }
        if !self.prepare_container_sync()? { return Ok(false); }
        if self.window_type() == 2013 { return Ok(false); } // TYPE_WALLPAPER
        self.with_container(WindowContainerState::wait_for_sync_drawing);
        if self.prepare_sync_sequence() > 0 { self.drop_sync_buffer()?; }
        let blast = self.sync_method()? == METHOD_BLAST;
        let request_redraw = blast || self.has_surface() && self.window_animator()?.draw_state() != 1;
        let mut fields = self.fields.lock();
        let fields = fields.as_mut().expect("original WindowState field initializers");
        fields.sync_seq_id = fields.sync_seq_id.wrapping_add(1);
        if blast { fields.prepare_sync_seq_id = fields.sync_seq_id; }
        if request_redraw { fields.redraw_for_sync_reported = false; }
        Ok(true)
    }
    fn is_sync_finished(&self, group: &dyn ActivityTaskSyncGroup) -> Result<bool, CallbackFailure> {
        if !self.is_visible_requested() || self.is_transparent_for_snapshot() { return Ok(true); }
        if self.with_container(|container| container.sync_state()) == WAITING_FOR_DRAW
            && self.window_animator()?.draw_state() == 4 {
            let redraw_reported = self.fields.lock()
                .as_ref().expect("original WindowState field initializers").redraw_for_sync_reported;
            if !redraw_reported && !self.service_for_surface()?.has_resizing_window(&self.window) {
                self.with_container(WindowContainerState::on_sync_finished_drawing);
            }
        }
        self.container_sync_finished(group)
    }
    fn finish_sync(&self, transaction: &mut Transaction, group: &dyn ActivityTaskSyncGroup, cancel: bool)
        -> Result<(), CallbackFailure> {
        if self.get_sync_group()?.is_some_and(|own| own.sync_id() != group.sync_id()) { return Ok(()); }
        self.fields.lock()
            .as_mut().expect("original WindowState field initializers").prepare_sync_seq_id = 0;
        if cancel { self.drop_sync_buffer()?; }
        self.finish_container_sync(transaction, group, cancel)
    }
    fn wait_for_sync_commit(&self, awaiting: &mut Vec<Arc<dyn ActivityTaskSyncMember>>)
        -> Result<(), CallbackFailure> {
        self.wait_for_container_commit(awaiting)
    }
    fn on_sync_committed(&self, transaction: &mut Transaction) -> Result<(), CallbackFailure> {
        self.finish_container_commit(transaction)
    }
}

/// A synchronous field loan of the actual WindowState scratch Configuration.
/// It carries no snapshot, additional Reference or configuration authority.
struct WindowTemporaryConfigurationFields<'a>(&'a WindowState);
impl ConfigurationFieldAccess for WindowTemporaryConfigurationFields<'_> {
    fn with_configuration_fields(&self, visit: &mut dyn FnMut(&mut Configuration))
        -> Result<(), CallbackFailure> {
        let visited = {
            let mut storage = self.0.fields.lock();
            if let Some(fields) = storage.as_mut() { visit(&mut fields.temp_configuration); true }
            else { false }
        };
        if visited { Ok(()) } else { Err(native_throwable_sdk::null_pointer_failure()) }
    }
}
/// The real getConfiguration result: either its inherited final Full object or
/// its same independent mTempConfiguration after the process-global prefix.
enum WindowConfigurationFields<'a> {
    Full(ConfigurationReference),
    Temporary(WindowTemporaryConfigurationFields<'a>),
}
impl ConfigurationFieldAccess for WindowConfigurationFields<'_> {
    fn with_configuration_fields(&self, visit: &mut dyn FnMut(&mut Configuration))
        -> Result<(), CallbackFailure> {
        match self {
            Self::Full(fields) => fields.with_configuration_fields(visit),
            Self::Temporary(fields) => fields.with_configuration_fields(visit),
        }
    }
}

struct DeathRegistrationRoot {
    window: WindowStateReference,
    service: Arc<WindowManagerService>,
}

/// Original WindowState.DeathRecipient. The native registration owns the strong
/// outer lease, which becomes inward-only after unlink or obituary. The WindowState
/// keeps the same recipient object (nonnull final field); clearing a registration
/// must not fabricate deathRecipient=null after a successful link.
struct WindowDeathRecipient {
    outer: Weak<WindowState>,
    registered_root: Mutex<Option<DeathRegistrationRoot>>,
}
impl WindowDeathRecipient {
    fn release_registration_root(&self) {
        let previous = self.registered_root.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(previous);
    }
    fn deliver(&self) -> Result<(), CallbackFailure> {
        // Keep the complete original outer lease through the callback and its failure.
        let rooted = self.registered_root.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|root| (root.window.clone(), Arc::clone(&root.service)));
        let result = match &rooted {
            Some((window, service)) => window.window.binder_died(service),
            None => {
                let window = self.outer.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let service = window.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                window.binder_died(&service)
            }
        };
        self.release_registration_root();
        result
    }
}

/// Original WindowState.WindowId's WeakReference<WindowState>. It does not retain
/// the window just because an application holds a WindowId Binder.
struct WindowId {
    #[allow(dead_code)] // Original weak WindowId binding; its Binder consumer is not paired here.
    outer: Weak<WindowState>,
}

// This contains only native outward roots, not another mParent used by Android
// logic. WindowState keeps merely a Weak to it: inward hierarchy children cannot
// keep their parent alive in a permanent parent/child cycle.
struct WindowParentRoots {
    parent: Mutex<Option<WindowParentLease>>,
}

// An original setParent local holds both the former and new parent until every
// callback returns. The inward mParent stays weak; these temporary leases carry
// the actual allocations and the Record root of a window parent, not tree state.
#[derive(Clone)]
enum WindowParentLease {
    Activity(Arc<ActivityRecord>),
    Token(Arc<WindowToken>),
    Window(WindowStateReference),
}
impl WindowParentLease {
    fn sync_state(&self) -> Result<i32, CallbackFailure> {
        match self {
            Self::Activity(parent) => Ok(parent.window_token.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.container.sync_state()),
            Self::Token(parent) => parent.sync_state(),
            Self::Window(parent) => Ok(parent.with_container(|container| container.sync_state())),
        }
    }
    fn sync_group(&self) -> Result<Option<Arc<dyn ActivityTaskSyncGroup>>, CallbackFailure> {
        match self {
            Self::Activity(parent) => parent.inherited_sync_group(),
            Self::Token(parent) => parent.get_sync_group(),
            Self::Window(parent) => parent.get_sync_group(),
        }
    }
    fn local_sync_transaction(&self) -> Result<Arc<Mutex<Option<Transaction>>>, CallbackFailure> {
        match self {
            Self::Activity(parent) => parent.with_container_for_removal(|container| container.local_sync_transaction()),
            Self::Token(parent) => parent.local_sync_transaction(),
            Self::Window(parent) => Ok(parent.with_container(|container| container.local_sync_transaction())),
        }
    }
    fn retain(parent: &AreaParent) -> Self {
        match parent {
            AreaParent::ActivityRecord(parent) => Self::Activity(parent.upgrade()
                .expect("the outward window lease retains its original ActivityRecord")),
            AreaParent::WindowToken(parent) => Self::Token(parent.upgrade()
                .expect("the outward window lease retains its original WindowToken")),
            AreaParent::WindowState(parent) => Self::Window(parent.upgrade()
                .expect("the caller retains the original parent window").reference()),
            _ => unreachable!("a WindowState has a WindowToken or WindowState parent"),
        }
    }
    fn added_child(&self, child: &WindowState) -> Result<(), CallbackFailure> {
        match self {
            Self::Activity(parent) => {
                parent.adjust_tree_weight(child.tree_weight()?)?;
                parent.on_child_visible_requested_changed(Some(child))
            }
            Self::Token(parent) => {
                parent.adjust_tree_weight(child.tree_weight()?)?;
                parent.on_child_visible_requested_changed(Some(child))
            }
            Self::Window(parent) => {
                parent.adjust_tree_weight(child.tree_weight()?)?;
                parent.on_child_visible_requested_changed(Some(child))
            }
        }
        // WindowToken and WindowState both inherit WindowContainer's empty
        // onChildPositionChanged. No Task/DisplayArea callback is substituted.
    }
    fn raw_display(&self) -> Result<Option<Arc<DisplayContent>>, CallbackFailure> {
        match self {
            Self::Activity(parent) => parent.window_token.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .container.display_content().map_err(crate::window_manager::display_area::ordering_failure),
            Self::Token(parent) => parent.display(),
            Self::Window(parent) => parent.with_container(|container| container.display_content())
                .map_err(crate::window_manager::display_area::ordering_failure),
        }
    }
    fn configuration_source_for_tree(&self, member: ConfigurationMember)
        -> ConfigurationTreeSource {
        match self {
            Self::Activity(parent) => ConfigurationTreeSource::new(parent.clone(), member),
            Self::Token(parent) => ConfigurationTreeSource::new(parent.clone(), member),
            // Keep the original token/ancestor outward roots along with this
            // same WindowState, not merely an inward WindowState Arc.
            Self::Window(parent) => ConfigurationTreeSource::new(Arc::new(parent.clone()), member),
        }
    }
    fn bounds(&self) -> Result<Rect, CallbackFailure> {
        match self {
            Self::Activity(parent) => parent.bounds_for_window(),
            Self::Token(parent) => Ok(parent.configuration_pair()?.0.window.bounds),
            Self::Window(parent) => parent.bounds_for_window(),
        }
    }
    fn assign_child_layers(&self) -> Result<(), CallbackFailure> {
        let (owner, service) = match self {
            Self::Activity(parent) => {
                let owner = parent.window_token.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .container.sync_transaction_reference();
                let owner = owner.owner()?;
                (owner, parent.service_for_finish()?)
            }
            Self::Window(parent) => (parent.sync_transaction_for_window()?,
                parent.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?),
            Self::Token(parent) => (parent.sync_transaction_for_window()?, parent.service_for_window()?),
        };
        let mut lease = PendingTransactionLease::new(owner)
            .map_err(crate::window_manager::display_area::ordering_failure)?;
        self.assign_child_layers_to(lease.transaction())?;
        drop(lease);
        service.schedule_animation_locked()
    }
    fn assign_child_layers_to(&self, transaction: &mut Transaction)
        -> Result<(), CallbackFailure> {
        match self {
            Self::Activity(parent) => parent.assign_child_layers(transaction),
            Self::Token(parent) => parent.assign_child_layers(transaction),
            Self::Window(parent) => parent.assign_child_layers(transaction),
        }
    }
    fn remove_window(&self, window: &Arc<WindowState>) -> Result<(), CallbackFailure> {
        match self {
            Self::Activity(parent) => parent.remove_child_window(window),
            Self::Token(parent) => parent.remove_child_window(window),
            Self::Window(parent) => parent.window.remove_child_window(window),
        }
    }
}

pub(in crate::window_manager) struct WindowState {
    self_reference: Weak<WindowState>,
    object_hash: AtomicI32,
    service: Weak<WindowManagerService>,
    pub(in crate::window_manager) token: WeakWindowTokenReference,
    pub(in crate::window_manager) session: Arc<Session>,
    pub(in crate::window_manager) client: SpIBinder,
    #[allow(dead_code)] // Retain the original per-window ID, rather than constructing an extra owner.
    window_id: WindowId,
    // Original nullable mFocusCallbacks; only registerFocusObserver creates
    // its RemoteCallbackList. WindowId registration is not yet issued here.
    focus_callbacks: Mutex<Option<Arc<native_framework::native_remote_callback_list::RemoteCallbackList>>>,
    fields: parking_lot::Mutex<Option<WindowStateFields>>,
    parent: Mutex<Option<AreaParent>>,
    outward_parent_roots: Mutex<Weak<WindowParentRoots>>,
    draw_handlers: Mutex<Vec<Arc<DrawHandler>>>,
    draw_lock: Mutex<Option<Arc<native_framework::native_power_manager_client::PowerWakeLock>>>,
    // Native Message.obj identity for this original WindowState, shared by its
    // pending H messages; the event itself retains the whole window reference.
    message_object: native_framework::native_handler_runtime::ObjectToken,
    container_listeners: Mutex<Vec<Arc<dyn WindowContainerRemovalListener>>>,
    controllable_inset_provider: Mutex<Option<Arc<dyn crate::window_manager::insets_state_controller::InsetsVisibilityProvider>>>,
    pub(in crate::window_manager) attributes: Arc<WindowAttributes>,
    pub(in crate::window_manager) input_window_handle: Mutex<Option<InputWindowHandleWrapper>>,
    input_channel: Mutex<Option<Arc<InputChannel>>>,
    input_channel_token: Mutex<Option<SpIBinder>>,
    key_interception_info: Mutex<Option<Arc<native_framework::native_key_interception_info::KeyInterceptionInfo>>>,
    death_recipient: Mutex<Option<Arc<BinderDeathRecipient>>>,
    death_callback: Mutex<Option<Arc<WindowDeathRecipient>>>,
    on_back_invoked_callback_info: Mutex<Option<Arc<
        native_framework::native_on_back_invoked_callback_info::OnBackInvokedCallbackInfo>>>,
    animator: Mutex<Option<Arc<WindowStateAnimator>>>,
    surface_control: Mutex<Option<Arc<SurfaceControl>>>,
    pub(in crate::window_manager) app_op: i32,
    pub(in crate::window_manager) owner_uid: i32,
    pub(in crate::window_manager) show_user_id: i32,
    owner_can_add_internal_system_window: bool,
    policy: Arc<PhoneWindowManager>,
    #[allow(dead_code)] // Original WMS Context root for later window consumers; keep its lifetime.
    context: NativeApplicationContext,
    view_visibility: AtomicI32,
    requested_visible_types: AtomicI32,
    disable_flags: AtomicI32,
    force_seamlessly_rotate: bool,
    is_child_window: AtomicBool,
    layout_attached: AtomicBool,
    is_im_window: AtomicBool,
    is_wallpaper: AtomicBool,
    is_floating_layer: AtomicBool,
    base_layer: AtomicI32,
    sub_layer: AtomicI32,
    override_scale: AtomicU32,
    compat_scale: AtomicU32,
    global_scale: AtomicU32,
    inv_global_scale: AtomicU32,
    wpc_for_display_area_config_changes:
        Mutex<Option<Arc<crate::native_activity_task_manager::ActivityTaskWindowProcessController>>>,
}

// Two bindings of the original ClientWindowFrames output object: the resident
// callback carrier and the caller-borrowed relayout OUT. Each field borrow ends
// before Configuration, parent or other owner callbacks; no output snapshot.
enum WindowFramesOutput<'a> {
    Direct(&'a mut native_framework::native_client_window_frames::ClientWindowFrames),
    Shared(&'a Arc<Mutex<native_framework::native_client_window_frames::ClientWindowFrames>>),
}
impl WindowFramesOutput<'_> {
    fn with_fields(&mut self, operation: impl FnOnce(&mut native_framework::native_client_window_frames::ClientWindowFrames)) {
        match self {
            Self::Direct(output) => operation(output),
            Self::Shared(output) => operation(&mut output.lock().unwrap_or_else(std::sync::PoisonError::into_inner)),
        }
    }
}

// A snapshot retains membership while the comparison calls into the incoming
// List. Rects keep their original shared identity and may still be mutated.
#[derive(Clone, Default)]
struct RetainedWindowRects(Option<Arc<Vec<Option<KeepClearRect>>>>);

impl RetainedWindowRects {
    fn as_slice(&self) -> &[Option<KeepClearRect>] {
        self.0.as_deref().map_or(&[], Vec::as_slice)
    }

    fn append(&mut self, members: Vec<Option<KeepClearRect>>) {
        if members.is_empty() {
            return;
        }
        match &mut self.0 {
            Some(retained) => Arc::make_mut(retained).extend(members),
            None => self.0 = Some(Arc::new(members)),
        }
    }

    fn equals(&self, incoming: Option<&KeepClearRectList>) -> Result<bool, CallbackFailure> {
        let Some(incoming) = incoming else { return Ok(false); };
        let current = self.as_slice();
        if current.len() != incoming.len() { return Ok(false); }
        for (index, left) in current.iter().enumerate() {
            let right = incoming.get(index)?;
            let equal = match (left, right.as_ref()) {
                (None, None) => true,
                (Some(left), Some(right)) if Arc::ptr_eq(left, right) => true,
                (Some(left), Some(right)) => {
                    let left = *left.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    let right = *right.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    left == right
                }
                _ => false,
            };
            if !equal { return Ok(false); }
        }
        Ok(true)
    }
}

struct WindowStateFields {
    container: WindowContainerState,
    tmp_transaction: Arc<Mutex<Option<Transaction>>>,
    last_surface_insets: Rect,
    given_content_insets: Rect,
    given_visible_insets: Rect,
    given_touchable_region: Region,
    touchable_insets: i32,
    wallpaper_offset_matrix: Option<Matrix>,
    window_frames: WindowFrames,
    tmp_rect: Rect,
    temp_configuration: Configuration,
    // Original final objects: a local IWindow call may retain these exact
    // mutable carriers, rather than a per-dispatch snapshot.
    client_window_frames: Arc<Mutex<native_framework::native_client_window_frames::ClientWindowFrames>>,
    last_reported_configuration: Arc<MergedConfiguration>,
    last_config_reported_to_client: bool,
    touch_exclusion_scratch: Option<Region>,
    tap_exclude_region: Region,
    keep_clear_areas: RetainedWindowRects,
    // Original mExclusionRects ArrayList. addAll copies element references,
    // preserving the original mutable Rect aliases on local Binder calls.
    exclusion_rects: RetainedWindowRects,
    unrestricted_keep_clear_areas: RetainedWindowRects,
    above_insets_state: Arc<Mutex<InsetsState>>,
    merged_local_insets_sources: Option<Arc<Mutex<BTreeMap<i32, InsetsSource>>>>,
    frozen_insets_state: Option<Arc<Mutex<InsetsState>>>,
    policy_visibility: i32,
    legacy_policy_visibility_after_animation: bool,
    hidden_while_suspended: bool,
    app_op_visibility: bool,
    permanently_hidden: bool,
    force_hide_non_system_overlay_window: bool,
    hidden: bool,
    obscured: bool,
    has_surface: bool,
    relayout_called: bool,
    relayout_seq: i32,
    sync_seq_id: i32,
    resized_while_gone: bool,
    last_visible_layout_rotation: i32,
    have_frame: bool,
    layout_needed: bool,
    moved_by_resize: bool,
    given_insets_pending: bool,
    drawn_state_evaluated: bool,
    app_freezing: bool,
    in_relayout: bool,
    redraw_for_sync_reported: bool,
    prepare_sync_seq_id: i32,
    removed: bool,
    removal_allowed: bool,
    remove_on_exit: bool,
    animating_exit: bool,
    // Original WindowState.toString cache and its two invalidation fields.
    // These hold the actual immutable title/String objects, not buffer addresses.
    string_name_cache: Option<Arc<[u16]>>,
    last_title: Option<Arc<[u16]>>,
    was_exiting: bool,
    destroying: bool,
    requested_width: i32,
    requested_height: i32,
    last_requested_width: i32,
    last_requested_height: i32,
    layer: i32,
    layout_seq: i32,
    x_offset: i32,
    y_offset: i32,
    wallpaper_scale: f32,
    wallpaper_x: f32,
    wallpaper_y: f32,
    wallpaper_x_step: f32,
    wallpaper_y_step: f32,
    wallpaper_display_offset_x: i32,
    wallpaper_display_offset_y: i32,
    wallpaper_zoom_out: f32,
    should_scale_wallpaper: bool,
    h_scale: f32,
    v_scale: f32,
    last_h_scale: f32,
    last_v_scale: f32,
    frame_rate_selection_priority: i32,
    frame_rate_vote: crate::window_manager::refresh_rate_policy::FrameRateVote,
    is_dimming: bool,
    surface_placement_needed: bool,
    surface_position: (i32, i32),
    tmp_point: (i32, i32),
    surface_translation_y: i32,
    drag_resizing: bool,
    drag_resizing_change_reported: bool,
    orientation_changing: bool,
    orientation_change_timed_out: bool,
    last_freeze_duration: i32,
    orientation_change_redraw_request_time: i64,
    seamlessly_rotated: bool,
    starting_data: Option<Arc<Mutex<ActivityStartingData>>>,
    pending_seamless_rotate: Option<Arc<dyn WindowSeamlessRotation>>,
    last_shown_changed_reported: bool,
    last_requested_exclusion_height: [i32; 2],
    last_granted_exclusion_height: [i32; 2],
    last_exclusion_log_uptime_millis: [i64; 2],
}

// Original WindowState.DrawHandler. The timeout/message and draw consumers keep
// this same WindowState alive; the native class does not create a substitute queue.
struct DrawHandler {
    consumer: Arc<dyn Fn(&mut Transaction) -> Result<(), CallbackFailure> + Send + Sync>,
    seq_id: i32,
}

/// The original pending SeamlessRotator object. Only its actual producer may
/// install an implementation; the nullable field is not a fixed rotation flag.
/// Its transform/finish production remains part of the corresponding rotation path.
pub(in crate::window_manager) trait WindowSeamlessRotation: Send + Sync {
    fn old_rotation(&self) -> i32;
    fn unrotate(&self, transaction: &mut Transaction, window: &WindowState)
        -> Result<(), CallbackFailure>;
    fn finish(&self, transaction: &mut Transaction, window: &WindowState)
        -> Result<(), CallbackFailure>;
}

impl WindowContainerIdentity for WindowState {
    fn object_to_string_for_remote_token(&self) -> Result<Vec<u16>, CallbackFailure> {
        Ok(self.diagnostic_string())
    }
}

impl crate::native_phone_window_manager::PolicyWindowState for WindowState {
    fn owning_package(&self) -> Option<Vec<u16>> {
        self.attributes.package_name.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_deref().map(<[u16]>::to_vec)
    }
}

impl WindowState {
    /// Original constructor with the actual WindowToken selected under the WMS
    /// monitor. Its nullable ActivityRecord view is derived from that same token,
    /// never fabricated for a WallpaperWindowToken.
    // The original constructor returns the outward envelope retaining Window/AR/parent roots.
    #[allow(clippy::too_many_arguments, clippy::new_ret_no_self)]
    pub(in crate::window_manager) fn new(service: &Arc<WindowManagerService>, session: Arc<Session>,
        client: SpIBinder, token: &WindowTokenReference, parent: Option<&Arc<WindowState>>,
        app_op: i32, source_attributes: &WindowAttributes, view_visibility: i32,
        owner_uid: i32, show_user_id: i32, owner_can_add_internal_system_window: bool)
        -> Result<WindowStateReference, CallbackFailure> {
        let policy = service.policy_for_display_content().map_err(CallbackFailure::new)?;
        let context = service.context_for_display_content().map_err(CallbackFailure::new)?;
        let rounded_corner_overlay = token.with_state(|state| state.rounded_corner_overlay)?;
        let window = Arc::new_cyclic(|weak| Self {
            self_reference: weak.clone(), object_hash: AtomicI32::new(0), service: Arc::downgrade(service),
            token: token.downgrade(), session, client, window_id: WindowId { outer: weak.clone() },
            focus_callbacks: Mutex::new(None),
            fields: parking_lot::Mutex::new(None), parent: Mutex::new(None),
            outward_parent_roots: Mutex::new(Weak::new()),
            draw_handlers: Mutex::new(Vec::new()),
            draw_lock: Mutex::new(None),
            on_back_invoked_callback_info: Mutex::new(None),
            message_object: native_framework::native_handler_runtime::ObjectToken::new(),
            container_listeners: Mutex::new(Vec::new()),
            controllable_inset_provider: Mutex::new(None),
            attributes: Arc::new(WindowAttributes::default()),
            input_window_handle: Mutex::new(None), input_channel: Mutex::new(None),
            input_channel_token: Mutex::new(None), key_interception_info: Mutex::new(None), death_recipient: Mutex::new(None),
            death_callback: Mutex::new(None),
            animator: Mutex::new(None), surface_control: Mutex::new(None),
            app_op, owner_uid, show_user_id,
            owner_can_add_internal_system_window, policy, context,
            view_visibility: AtomicI32::new(view_visibility),
            // WindowInsets.Type.defaultVisible() is ~IME, not no requested types.
            requested_visible_types: AtomicI32::new(!8), force_seamlessly_rotate: rounded_corner_overlay,
            disable_flags: AtomicI32::new(0),
            is_child_window: AtomicBool::new(false), layout_attached: AtomicBool::new(false),
            is_im_window: AtomicBool::new(false), is_wallpaper: AtomicBool::new(false),
            is_floating_layer: AtomicBool::new(false), base_layer: AtomicI32::new(0),
            sub_layer: AtomicI32::new(0), override_scale: AtomicU32::new(1.0_f32.to_bits()),
            compat_scale: AtomicU32::new(1.0_f32.to_bits()), global_scale: AtomicU32::new(1.0_f32.to_bits()),
            inv_global_scale: AtomicU32::new(1.0_f32.to_bits()),
            wpc_for_display_area_config_changes: Mutex::new(None),
        });
        let atm = service.activity_task_manager_for_display_window_settings()
            .map_err(CallbackFailure::new)?;
        let container = WindowContainerState::new(&window, service, &atm);
        // Same original final fields, before the constructor body mTmpTransaction.
        let given_touchable_region = Region::new();
        let window_frames = WindowFrames::default();
        let tap_exclude_region = Region::new();
        let above_insets_state = Arc::new(Mutex::new(InsetsState::new()));
        let tmp_transaction = Arc::new(Mutex::new(Some(Transaction::new())));
        window.attributes.copy_from(source_attributes)?;
        let last_surface_insets = *window.attributes.surface_insets.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *window.fields.lock() =
            Some(WindowStateFields { container, tmp_transaction, last_surface_insets,
                given_content_insets: Rect::default(), given_visible_insets: Rect::default(),
                given_touchable_region, touchable_insets: 0, wallpaper_offset_matrix: None, window_frames,
                tmp_rect: Rect::default(),
                temp_configuration: Configuration::default(),
                client_window_frames: Arc::new(Mutex::new(native_framework::native_client_window_frames::ClientWindowFrames::default())),
                last_reported_configuration: Arc::new(MergedConfiguration::empty()),
                last_config_reported_to_client: false,
                touch_exclusion_scratch: None,
                tap_exclude_region, keep_clear_areas: RetainedWindowRects::default(),
                exclusion_rects: RetainedWindowRects::default(),
                unrestricted_keep_clear_areas: RetainedWindowRects::default(),
                above_insets_state, merged_local_insets_sources: None,
                frozen_insets_state: None, policy_visibility: 3,
                legacy_policy_visibility_after_animation: true, hidden_while_suspended: false,
                app_op_visibility: true, permanently_hidden: false,
                force_hide_non_system_overlay_window: false, hidden: true, obscured: false,
                has_surface: false, relayout_called: false, relayout_seq: -1, sync_seq_id: 0,
                resized_while_gone: false, last_visible_layout_rotation: -1,
                have_frame: false, layout_needed: false,
                moved_by_resize: false, given_insets_pending: false, drawn_state_evaluated: false,
                app_freezing: false, in_relayout: false, redraw_for_sync_reported: true, prepare_sync_seq_id: 0,
                removed: false, removal_allowed: false, remove_on_exit: false,
                animating_exit: false, string_name_cache: None, last_title: None, was_exiting: false,
                destroying: false, requested_width: 0, requested_height: 0,
                last_requested_width: 0, last_requested_height: 0, layer: 0, layout_seq: -1,
                x_offset: 0, y_offset: 0, wallpaper_scale: 1.0, surface_placement_needed: false,
                wallpaper_x: -1.0, wallpaper_y: -1.0,
                wallpaper_x_step: -1.0, wallpaper_y_step: -1.0,
                wallpaper_display_offset_x: i32::MIN, wallpaper_display_offset_y: i32::MIN,
                wallpaper_zoom_out: -1.0,
                should_scale_wallpaper: false,
                h_scale: 1.0, v_scale: 1.0, last_h_scale: 1.0, last_v_scale: 1.0,
                frame_rate_selection_priority: -1,
                frame_rate_vote: crate::window_manager::refresh_rate_policy::FrameRateVote::default(),
                is_dimming: false,
                surface_position: (0, 0), tmp_point: (0, 0), surface_translation_y: 0,
                drag_resizing: false, drag_resizing_change_reported: false,
                orientation_changing: false, orientation_change_timed_out: false,
                last_freeze_duration: 0, orientation_change_redraw_request_time: 0, seamlessly_rotated: false,
                starting_data: None, pending_seamless_rotate: None,
                last_shown_changed_reported: false, last_requested_exclusion_height: [0; 2],
                last_granted_exclusion_height: [0; 2], last_exclusion_log_uptime_millis: [0; 2] });
        let application = token.as_activity_record().map(|activity|
            activity.input_application_handle(false)).transpose()?;
        let display_id = window.display()?.as_ref().map_or(-1, |display| display.display_id_for_root());
        let mut handle = InputWindowHandleWrapper::new(InputWindowHandle::new(application, display_id));
        handle.set_focusable(false);
        handle.set_owner_pid(window.session.pid);
        handle.set_owner_uid(window.session.uid);
        handle.set_name(Some(window.name()));
        handle.set_package_name(window.attributes.package_name.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_deref().map(<[u16]>::to_vec));
        handle.set_layout_params_type(window.attributes.window_type.load(Ordering::Relaxed));
        handle.set_trusted_overlay(window.should_window_handle_be_trusted());
        *window.input_window_handle.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(handle);
        let callback = Arc::new(WindowDeathRecipient { outer: Arc::downgrade(&window),
            registered_root: Mutex::new(if window.client.is_remote() {
                Some(DeathRegistrationRoot { window: window.reference(), service: Arc::clone(service) })
            } else { None }) });
        let target = Arc::clone(&callback);
        let recipient = Arc::new(BinderDeathRecipient::new_fallible(move |_| target.deliver()));
        *window.death_callback.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::clone(&callback));
        *window.death_recipient.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::clone(&recipient));
        if let Err(error) = recipient.link(&window.client) {
            let previous = window.death_recipient.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).take();
            drop(previous);
            callback.release_registration_root();
            let previous = window.death_callback.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
            drop(previous);
            if !error.is_remote_failure() {
                return Err(native_framework::native_binder_death::failure::status_to_callback_failure(
                    error.original_link_exception_status()));
            }
            // The original checked-Remote catch returns this actual, partially initialized
            // WindowState. addWindow observes deathRecipient=null before registering it.
            return Ok(window.reference());
        }
        let window_type = window.attributes.window_type.load(Ordering::Relaxed);
        if (1000..=1999).contains(&window_type) {
            let parent = parent.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            window.base_layer.store(parent.window_layer()? * 10_000 + 1_000, Ordering::Relaxed);
            window.sub_layer.store(window.policy.sub_window_layer_from_type(
                source_attributes.window_type.load(Ordering::Relaxed)), Ordering::Relaxed);
            window.is_child_window.store(true, Ordering::Relaxed);
            window.layout_attached.store(window_type != 1003, Ordering::Relaxed);
            let parent_type = parent.attributes.window_type.load(Ordering::Relaxed);
            window.is_im_window.store(matches!(parent_type, 2011 | 2012), Ordering::Relaxed);
            window.is_wallpaper.store(parent_type == 2013, Ordering::Relaxed);
        } else {
            window.base_layer.store(window.window_layer()? * 10_000 + 1_000, Ordering::Relaxed);
            window.is_im_window.store(matches!(window_type, 2011 | 2012), Ordering::Relaxed);
            window.is_wallpaper.store(window_type == 2013, Ordering::Relaxed);
        }
        window.is_floating_layer.store(window.is_im_window.load(Ordering::Relaxed)
            || window.is_wallpaper.load(Ordering::Relaxed), Ordering::Relaxed);
        if token.as_activity_record().map(|activity| activity.show_for_all_users_for_task())
            .transpose()?.unwrap_or(false) {
            window.attributes.flags.fetch_or(0x0008_0000, Ordering::Relaxed);
        }
        let animator = WindowStateAnimator::new(&window, service)?;
        animator.set_alpha(*source_attributes.alpha.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        *window.animator.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(animator);
        {
            let mut fields = window.fields.lock();
            let fields = fields.as_mut().expect("WindowState field initializers completed");
            fields.requested_width = -1;
            fields.requested_height = -1;
            fields.last_requested_width = -1;
            fields.last_requested_height = -1;
            fields.layer = 0;
        }
        let package = window.attributes.package_name.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let scale = atm.window_compat_scale_utf16(package.as_deref(), window.session.uid)?;
        window.override_scale.store(scale.to_bits(), Ordering::Relaxed);
        window.update_global_scale()?;
        if window.is_child_window.load(Ordering::Relaxed) {
            parent.expect("original sub-window constructor dereferenced its parent")
                .add_child_window(&window)?;
        }
        let pid = window.session.pid;
        if pid != unsafe { getpid() } && pid >= 0 {
            *window.wpc_for_display_area_config_changes.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) =
                    atm.process_controller_for_launch_pid_uid(pid, window.session.uid)?;
        }
        Ok(window.reference())
    }

    pub(in crate::window_manager) fn process(&self)
        -> Option<Arc<crate::native_activity_task_manager::ActivityTaskWindowProcessController>> {
        self.wpc_for_display_area_config_changes.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// Original nullable mActivityRecord = mToken.asActivityRecord(). The outward
    /// window lease roots mToken; this projection introduces no second allocation.
    pub(in crate::window_manager) fn activity_record(&self) -> Result<Option<Arc<ActivityRecord>>, CallbackFailure> {
        Ok(self.token.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .as_activity_record().cloned())
    }

    pub(in crate::window_manager) fn name(&self) -> Vec<u16> {
        let mut name: Vec<u16> = format!("{:x} ", self as *const Self as usize as u32).to_utf16_vec();
        let title = self.attributes.get_title();
        if !title.is_empty() { name.extend(title); }
        else {
            let package = self.attributes.package_name.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            match package { Some(package) => name.extend(package.iter().copied()), None => name.extend("null".encode_utf16()) }
        }
        name
    }
    pub(in crate::window_manager) fn description_utf16(&self) -> Vec<u16> {
        self.string_name().to_vec()
    }
    fn string_name(&self) -> Arc<[u16]> {
        // getWindowTag is evaluated before the original cache/identity tests.
        let title = self.window_tag();
        let (name, retired_title, retired_name) = {
            let mut fields = self.fields.lock();
            let fields = fields.as_mut().expect("original WindowState field initializers");
            let same_title = match (&fields.last_title, &title) {
                (Some(previous), Some(current)) => Arc::ptr_eq(previous, current),
                (None, None) => true,
                _ => false,
            };
            if same_title && fields.was_exiting == fields.animating_exit {
                if let Some(name) = fields.string_name_cache.as_ref() { return Arc::clone(name); }
            }
            let retired_title = std::mem::replace(&mut fields.last_title, title);
            fields.was_exiting = fields.animating_exit;
            // identityHashCode is the fixed shared Core header/LCG atomic
            // primitive: no callbacks, source admission, monitor or foreign
            // release occurs under this short native field borrow.
            let mut text: Vec<u16> = format!("Window{{{:x} u{} ",
                native_core_oj::native_java_lang_object::identity_hash_code(&self.object_hash) as u32, self.show_user_id).to_utf16_vec();
            match fields.last_title.as_ref() {
                Some(title) => text.extend_from_slice(title),
                None => text.extend("null".encode_utf16()),
            }
            text.extend(if fields.animating_exit { " EXITING}" } else { "}" }.encode_utf16());
            let name: Arc<[u16]> = Arc::from(text);
            let retired_name = fields.string_name_cache.replace(Arc::clone(&name));
            (name, retired_title, retired_name)
        };
        drop(retired_title);
        drop(retired_name);
        name
    }
    pub(in crate::window_manager) fn force_input_window_handle_change(&self) -> Result<(), CallbackFailure> {
        let mut handle = self.input_window_handle.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        handle.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?.force_change();
        Ok(())
    }
    // These closures only read/mutate original local state. An Android owner call,
    // callback or the final release of an outward reference must occur after return.
    fn with_container<T>(&self, read: impl FnOnce(&mut WindowContainerState) -> T) -> T {
        let mut state = self.fields.lock();
        read(&mut state.as_mut().expect("original WindowState field initializers").container)
    }
    fn full_configuration_reference_for_resolution(&self) -> Result<ConfigurationReference, CallbackFailure> {
        let mut full = None;
        configuration_phase::ConfigurationContainerFieldAccess::with_configuration_container_fields(
            self, &mut |fields| full = Some(fields.full_reference()))?;
        Ok(full.expect("one synchronous WindowState configuration field visit"))
    }
    pub(in crate::window_manager) fn pending_transaction_for_window(&self)
        -> Result<Arc<Mutex<Option<Transaction>>>, CallbackFailure> {
        self.with_container(|container| container.pending_transaction_reference()).owner()
    }
    pub(in crate::window_manager) fn sync_transaction_for_window(&self)
        -> Result<Arc<Mutex<Option<Transaction>>>, CallbackFailure> {
        self.with_container(|container| container.sync_transaction_reference()).owner()
    }
    pub(in crate::window_manager) fn get_sync_group(&self) -> Result<Option<Arc<dyn ActivityTaskSyncGroup>>, CallbackFailure> {
        let direct = self.with_container(|container| container.own_sync_group());
        if direct.is_some() { return Ok(direct); }
        self.parent_for_ordering().map_or(Ok(None), |parent| parent.inherited_sync_group())
    }
    fn sync_method(&self) -> Result<i32, CallbackFailure> {
        let Some(group) = self.get_sync_group()? else { return Ok(0); }; // METHOD_NONE
        let method = self.with_container(|container| container.sync_method_override());
        Ok(if method == -1 { group.sync_method() } else { method })
    }
    fn drop_sync_buffer(&self) -> Result<(), CallbackFailure> {
        let Some(surface) = self.window_animator()?.surface_controller()
            .and_then(|controller| controller.surface_control()) else { return Ok(()); };
        let owner = self.with_container(|container| container.local_sync_transaction());
        let mut transaction = PendingTransactionLease::new(owner).map_err(crate::window_manager::display_area::ordering_failure)?;
        transaction.transaction().unset_buffer(&surface);
        Ok(())
    }
    pub(in crate::window_manager) fn service_for_surface(&self) -> Result<Arc<WindowManagerService>, CallbackFailure> {
        self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(in crate::window_manager) fn parent_for_ordering(&self) -> Option<AreaParent> {
        self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    pub(in crate::window_manager) fn configuration_pair(&self)
        -> Result<(native_framework::native_configuration::Configuration,
            native_framework::native_configuration::Configuration), String> {
        Ok(self.with_container(|container| (container.full_configuration(),
            container.merged_override_configuration().clone())))
    }
    pub(in crate::window_manager) fn tree_weight(&self) -> Result<i32, CallbackFailure> {
        Ok(self.with_container(|container| container.tree_weight()))
    }
    pub(in crate::window_manager) fn adjust_local_tree_weight(&self, delta: i32) -> Result<(), CallbackFailure> {
        self.with_container(|container| container.adjust_tree_weight(delta));
        Ok(())
    }
    pub(in crate::window_manager) fn adjust_tree_weight(&self, delta: i32) -> Result<(), CallbackFailure> {
        self.adjust_local_tree_weight(delta)?;
        if let Some(parent) = self.parent_for_ordering() { parent.adjust_tree_weight(delta)?; }
        Ok(())
    }
    pub(in crate::window_manager) fn animation_children(&self) -> Result<Vec<Arc<dyn DisplayAreaObject>>, CallbackFailure> {
        Ok(self.with_container(|container| container.children().to_vec()))
    }
    pub(in crate::window_manager) fn commit_finish_drawing_for_transition(&self, transaction: &mut Transaction)
        -> Result<bool, CallbackFailure> {
        let animator = self.window_animator()?;
        let mut committed = animator.commit_finish_drawing_locked()?;
        if committed { animator.prepare_surface_locked(transaction)?; }
        for child in self.animation_children()?.into_iter().rev() {
            let window = child.as_window_state().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            committed |= window.retained_window_reference().commit_finish_drawing_for_transition(transaction)?;
        }
        Ok(committed)
    }
    fn needs_z_boost_for_window(&self) -> Result<bool, CallbackFailure> {
        // getDisplayContent/getImeTarget are evaluated even for a non-IME window.
        let target = self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .ime_layering_window();
        if self.is_im_window.load(Ordering::Relaxed) {
            if let Some(target) = target {
                return target.token.needs_z_boost();
            }
        }
        Ok(false)
    }
    fn assign_window_layer(&self, transaction: &mut Transaction, layer: i32)
        -> Result<(), CallbackFailure> {
        if self.fields.lock().as_ref()
            .expect("original WindowState field initializers").starting_data.is_some() {
            let surface = self.surface_control().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            transaction.set_layer(&surface, i32::MAX)?;
            return Ok(());
        }
        if self.needs_relative_layering_to_ime()? {
            self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .assign_relative_layer_for_ime_target_child(transaction, self)?;
            return Ok(());
        }
        crate::window_manager::display_area::assign_container_layer(self, transaction, layer)
    }
    // Both comparison calls must retain the complete target envelope through
    // callbacks/errors, not consume just its WindowState allocation early.
    #[allow(clippy::redundant_clone)]
    fn needs_relative_layering_to_ime(&self) -> Result<bool, CallbackFailure> {
        let display = self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if display.should_ime_attached_to_app()? { return Ok(false); }
        if !display.ime_container_for_policy().is_visible_for_layering()? { return Ok(false); }
        if self.is_child_window.load(Ordering::Relaxed) {
            if self.parent_window().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .is_ime_layering_target()? { return Ok(true); }
            // A child whose parent is not the target still falls through to the
            // original trusted-overlay test; it is not an unconditional false.
            if self.attributes.flags.load(Ordering::Relaxed) & (8 | 0x20000) != 0x20000 {
                return Ok(false);
            }
            if !self.input_window_handle.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
                    "WindowState's original InputWindowHandle is not assigned"))?.is_trusted_overlay()
                || !self.owner_can_add_internal_system_window { return Ok(false); }
            let Some(target) = display.ime_layering_window() else { return Ok(false); };
            if std::ptr::eq(target.window.as_ref(), self) { return Ok(false); }
            let current = self.self_reference.upgrade().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
                "WindowState layering source retired"))?;
            return Ok(crate::window_manager::display_area::compare_window_containers(target.window.clone(), current)? <= 0);
        }
        let Some(target) = display.ime_layering_window() else { return Ok(false); };
        let token = self.token.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if std::ptr::eq(target.window.as_ref(), self) || !target.token.same_object(&token)
            || self.window_type() == 3 || self.parent_for_ordering().is_none() { return Ok(false); }
        let current = self.self_reference.upgrade().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
            "WindowState layering source retired"))?;
        Ok(crate::window_manager::display_area::compare_window_containers(target.window.clone(), current)? <= 0)
    }

    pub(in crate::window_manager) fn assign_relative_layer_for_ime(&self, _transaction: &mut Transaction,
        relative_to: Option<Arc<SurfaceControl>>) -> Result<(), CallbackFailure> {
        let (layer, previous, freezer, animator) = self.with_container(|container| {
            let state = container.layer_state();
            (container.last_layer_for_relative(), container.last_relative_layer_for_relative(),
                state.freezer_leash, state.animator_leash)
        });
        let same = match (&previous, &relative_to) {
            (None, None) => true,
            (Some(previous), Some(current)) => Arc::ptr_eq(previous, current),
            _ => false,
        };
        if layer == 1 && same { return Ok(()); }
        let Some(surface) = self.surface_control() else { return Ok(()); };
        let _target = freezer.or(animator).unwrap_or(surface);
        // Current pre-keyboard Home never installs the original IME window;
        // its actual visible/target guards above decide that path. A changed
        // positive relative layer needs the original SurfaceAnimator operation,
        // not a normal-layer substitute or a committed fake cache value.
        Err(crate::window_manager::display_area::ordering_failure(
            "WindowContainer positive IME-relative SurfaceAnimator layer is not paired"))
    }

    pub(super) fn dim_animation_duration(&self) -> i64 {
        self.with_container(|container| container.animation_for_finished_log())
            .map_or(200, |animation| animation.duration_hint())
    }

    fn apply_dims(&self) -> Result<(), CallbackFailure> {
        const FLAG_DIM_BEHIND: u32 = 2;
        const FLAG_BLUR_BEHIND: u32 = 4;

        let flags = self.attributes.flags.load(Ordering::Relaxed) as u32;
        let blur = flags & FLAG_BLUR_BEHIND != 0 && self.service_for_surface()?.blur_enabled_for_window()?;
        if flags & FLAG_DIM_BEHIND == 0 && !blur { return Ok(()); }
        let token = self.token.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !token.is_visible_requested() || !self.is_visible_now()? || self.fields.lock().as_ref()
            .expect("original WindowState field initializers").hidden { return Ok(()); }

        if let Some(activity) = token.as_activity_record() {
            if let Some(task) = activity.task_for_info().map_err(crate::window_manager::display_area::ordering_failure)? {
                let transition = self.with_container(|container| container.transition_controller());
                if !transition.can_apply_dim(|| {
                    Ok(super::dimmer::DimHost::for_task(&task)?.map(|host| host.identity()))
                })? {
                    return Ok(());
                }
            }
        }

        self.fields.lock().as_mut()
            .expect("original WindowState field initializers").is_dimming = true;
        let dimmer = super::dimmer::DimHost::find(self.parent_for_ordering())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let alpha = if flags & FLAG_DIM_BEHIND != 0 {
            *self.attributes.dim_amount.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        } else {
            0.0
        };
        let radius = if blur { self.attributes.blur_behind_radius.load(Ordering::Relaxed) } else { 0 };
        dimmer.dim_below(&self.outward_reference().window, alpha, radius)
    }

    fn on_sync_reparent(&self, old_parent: Option<&WindowParentLease>,
        new_parent: Option<&WindowParentLease>) -> Result<(), CallbackFailure> {
        let syncing = self.with_container(|container| container.sync_state()) != SYNC_NONE;
        let transition = self.with_container(|container| container.transition_controller());
        if syncing {
            if let (Some(old), Some(new)) = (old_parent, new_parent) {
                if let (Some(old_display), Some(new_display)) = (old.raw_display()?, new.raw_display()?) {
                    if !Arc::ptr_eq(&old_display, &new_display) {
                        transition.set_activity_start_ready(old_display.as_ref(), true)?;
                    }
                }
            }
        }
        if new_parent.map(WindowParentLease::sync_state).transpose()?.unwrap_or(SYNC_NONE) == SYNC_NONE {
            if !syncing { return Ok(()); }
            let own_group = self.with_container(|container| container.own_sync_group());
            if new_parent.is_none() {
                let old = old_parent.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let (group, destination) = if old.sync_state()? != SYNC_NONE {
                    let group = own_group.or(old.sync_group()?)
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    (group, old.local_sync_transaction()?)
                } else {
                    let group = own_group.ok_or_else(|| native_throwable_sdk::illegal_state_message(Some(
                        &"This window is in sync mode without a sync group".encode_utf16().collect::<Vec<_>>())))?;
                    let destination = group.orphan_transaction();
                    (group, destination)
                };
                let mut transaction = PendingTransactionLease::new(destination).map_err(crate::window_manager::display_area::ordering_failure)?;
                return self.outward_reference().finish_sync(transaction.transaction(), group.as_ref(), true);
            }
            if own_group.is_none() {
                let old_group = old_parent.map(WindowParentLease::sync_group).transpose()?.flatten()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let mut transaction = PendingTransactionLease::new(self.pending_transaction_for_window()?)
                    .map_err(crate::window_manager::display_area::ordering_failure)?;
                return self.outward_reference().finish_sync(transaction.transaction(), old_group.as_ref(), true);
            }
        }
        if transition.is_shell_transitions_enabled() {
            self.with_container(WindowContainerState::restart_sync_on_reparent);
        }
        self.outward_reference().prepare_sync().map(|_| ())
    }

    pub(in crate::window_manager) fn log_unexpected_wallpaper_surface_removal(&self) -> Result<(), CallbackFailure> {
        // Only the actual wallpaper animator/removal guard calls this branch.
        // Its original Debug.getCallers(8) stack is not replaced with Rust Debug.
        Err(crate::window_manager::display_area::ordering_failure(
            "Wallpaper unexpected-surface-removal Debug.getCallers diagnostic is not paired"))
    }

    fn assign_window_child_layers(&self, transaction: &mut Transaction)
        -> Result<(), CallbackFailure> {
        // PRESERVED_SURFACE_LAYER + 1. Child count/items stay live at each Java read.
        let mut layer: i32 = 2;
        let mut index = 0;
        loop {
            let count = self.with_container(|container| container.children().len());
            if index >= count { break; }
            let child = self.configuration_child_at(index)?;
            let kind = child.window_type();
            if matches!(kind, 1001 | 1004) {
                let animator = self.window_animator()?;
                if animator.has_surface() {
                    return Err(crate::window_manager::display_area::ordering_failure(
                        "WindowState media-child relative layer receiver is not paired"));
                }
                child.assign_window_layer(transaction, if kind == 1001 { -2 } else { -1 })?;
            } else { child.assign_window_layer(transaction, layer)?; }
            child.assign_window_child_layers(transaction)?;
            layer = layer.wrapping_add(1);
            index += 1;
        }
        Ok(())
    }
    pub(in crate::window_manager) fn clear_controllable_inset_provider(&self) {
        let previous = self.controllable_inset_provider.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(previous);
    }
    pub(in crate::window_manager) fn controllable_inset_provider_for_policy(&self)
        -> Option<Arc<dyn crate::window_manager::insets_state_controller::InsetsVisibilityProvider>> {
        self.controllable_inset_provider.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    pub(in crate::window_manager) fn remove_insets_source_provider(&self, id: i32) {
        let providers = self.with_container(|container| container.insets_source_providers());
        let providers = providers.expect("an attached InsetsSourceProvider owns the same container map");
        let previous = providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&id);
        drop(previous);
    }
    pub(in crate::window_manager) fn insets_source_providers_for_policy(&self)
        -> Option<crate::window_manager::display_area::ContainerInsetsProviders> {
        self.with_container(|container| container.insets_source_providers())
    }
    pub(in crate::window_manager) fn is_self_animating(&self, _flags: i32, types: i32) -> Result<bool, CallbackFailure> {
        if self.controllable_inset_provider.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).is_some() {
            return Ok(false);
        }
        // WindowState inherits WindowContainer.isWaitingForTransitionStart=false;
        // ActivityRecord alone overrides that fact on this application branch.
        Ok(self.with_container(|container| container.is_surface_animating(types)))
    }
    pub(in crate::window_manager) fn is_animation_running_self_or_parent(&self) -> Result<bool, CallbackFailure> {
        let controller = self.with_container(|container| container.transition_controller());
        let in_transition = if controller.is_shell_transitions_enabled() {
            controller.is_container_in_transition(self)?
        } else { self.is_animating(1 | 2, 1 | 8)? };
        if in_transition { return Ok(true); }
        self.is_animating(0, 16)
    }

    pub(in crate::window_manager) fn update_frame_rate_vote(&self, rate: f32, compatibility: i32) -> bool {
        self.fields.lock().as_mut()
            .expect("original WindowState field initializers")
            .frame_rate_vote.update(rate, compatibility)
    }

    fn update_frame_rate_selection_priority_if_needed(&self) -> Result<(), CallbackFailure> {
        let policy = self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .display_policy_for_insets().map_err(crate::window_manager::display_area::ordering_failure)?
            .refresh_rate_policy_for_window()?;
        let priority = policy.calculate_priority(self)?;
        let changed = {
            let mut fields = self.fields.lock();
            let fields = fields.as_mut().expect("original WindowState field initializers");
            let changed = fields.frame_rate_selection_priority != priority;
            if changed { fields.frame_rate_selection_priority = priority; }
            changed
        };
        if changed {
            // The original field is committed before evaluating the pending
            // transaction/surface; a failure does not roll the priority back.
            let mut transaction = PendingTransactionLease::new(self.pending_transaction_for_window()?)
                .map_err(crate::window_manager::display_area::ordering_failure)?;
            let surface = self.surface_control().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let priority = self.fields.lock().as_ref()
                .expect("original WindowState field initializers").frame_rate_selection_priority;
            transaction.transaction().set_frame_rate_selection_priority(&surface, priority)?;
        }
        if policy.update_frame_rate_vote(self)? {
            let mut transaction = PendingTransactionLease::new(self.pending_transaction_for_window()?)
                .map_err(crate::window_manager::display_area::ordering_failure)?;
            let surface = self.surface_control().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let (rate, compatibility) = {
                let fields = self.fields.lock();
                let vote = &fields.as_ref().expect("original WindowState field initializers").frame_rate_vote;
                (vote.refresh_rate, vote.compatibility)
            };
            transaction.transaction().set_frame_rate(&surface, rate, compatibility, 1)?;
        }
        Ok(())
    }

    fn update_scale_if_needed(&self) -> Result<(), CallbackFailure> {
        if !(self.is_visible_requested() || self.is_wallpaper()
            && self.token.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.is_visible()) {
            return Ok(());
        }
        let mut global_scale = f32::from_bits(self.global_scale.load(Ordering::Relaxed));
        if let Some(parent) = self.parent_window() {
            global_scale *= f32::from_bits(parent.inv_global_scale.load(Ordering::Relaxed));
        }
        let (h_scale, v_scale, previous_h, previous_v) = {
            let fields = self.fields.lock();
            let fields = fields.as_ref().expect("original WindowState field initializers");
            (fields.h_scale * global_scale * fields.wallpaper_scale,
                fields.v_scale * global_scale * fields.wallpaper_scale,
                fields.last_h_scale, fields.last_v_scale)
        };
        if previous_h != h_scale || previous_v != v_scale {
            let mut transaction = PendingTransactionLease::new(self.sync_transaction_for_window()?)
                .map_err(crate::window_manager::display_area::ordering_failure)?;
            let surface = self.surface_control().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            transaction.transaction().set_diagonal_matrix(&surface, h_scale, v_scale)?;
            let mut fields = self.fields.lock();
            let fields = fields.as_mut().expect("original WindowState field initializers");
            fields.last_h_scale = h_scale;
            fields.last_v_scale = v_scale;
        }
        Ok(())
    }

    /// Original WindowState.prepareSurfaces, called by the real container tree.
    /// The changed priority/vote and scale use this window's original pending/sync
    /// transactions. Superclass traversal fetches live children outside field guards.
    fn prepare_window_surfaces(&self) -> Result<(), CallbackFailure> {
        self.fields.lock().as_mut()
            .expect("original WindowState field initializers").is_dimming = false;
        if self.has_surface() {
            self.apply_dims()?;
            self.update_surface_position_non_organized()?;
            self.update_frame_rate_selection_priority_if_needed()?;
            self.update_scale_if_needed()?;
            let mut transaction = PendingTransactionLease::new(self.sync_transaction_for_window()?)
                .map_err(crate::window_manager::display_area::ordering_failure)?;
            self.window_animator()?.prepare_surface_locked(transaction.transaction())?;
        }
        self.with_container(|container| container.commit_prepare_surfaces());
        let mut index = 0;
        while index < self.with_container(|container| container.children().len()) {
            let child = self.configuration_child_at(index)?;
            child.prepare_surfaces()?;
            index += 1;
        }
        Ok(())
    }
    pub(in crate::window_manager) fn is_attached(&self) -> Result<bool, CallbackFailure> {
        self.parent_for_ordering().map_or(Ok(false), |parent| parent.is_attached())
    }
    pub(in crate::window_manager) fn is_focusable(&self) -> Result<bool, CallbackFailure> {
        // WindowContainer evaluates its parent before the local mIsFocusable.
        if let Some(parent) = self.parent_for_ordering() {
            if !parent.is_focusable()? { return Ok(false); }
        }
        Ok(self.with_container(|container| container.local_is_focusable()))
    }
    pub(in crate::window_manager) fn surface_control(&self) -> Option<Arc<SurfaceControl>> {
        self.surface_control.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    pub(in crate::window_manager) fn window_animator(&self) -> Result<Arc<WindowStateAnimator>, CallbackFailure> {
        let animator = self.animator.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        animator.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn parent_surface_control(&self) -> Result<Option<Arc<SurfaceControl>>, CallbackFailure> {
        // Animatable.getParentSurfaceControl permits a detached container.
        // makeSurface has a separate required-parent dereference below.
        let Some(parent) = self.parent_for_ordering() else { return Ok(None); };
        let parent = WindowParentLease::retain(&parent);
        Ok(match parent {
            WindowParentLease::Activity(parent) => parent.surface_control(),
            WindowParentLease::Token(parent) => parent.surface_control(),
            WindowParentLease::Window(parent) => parent.surface_control(),
        })
    }
    pub(in crate::window_manager) fn make_surface(&self) -> Result<SurfaceControlBuilder, CallbackFailure> {
        // Original makeSurface dereferences mParent before delegating the builder
        // up to DisplayContent. Intermediate containers then replace its parent
        // with their own nullable mSurfaceControl, not an assumed nonnull layer.
        let parent = self.parent_for_ordering().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let parent = WindowParentLease::retain(&parent);
        let parent_surface = match &parent {
            WindowParentLease::Activity(parent) => parent.surface_control(),
            WindowParentLease::Token(parent) => parent.surface_control(),
            WindowParentLease::Window(parent) => parent.surface_control(),
        };
        let display = self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut builder = display.make_policy_child_surface_builder(&service)
            .map_err(CallbackFailure::new)?;
        builder.set_container_layer().set_name_utf16(&self.name()).set_parent_nullable(parent_surface);
        Ok(builder)
    }
    fn sub_layer(&self) -> i32 { self.sub_layer.load(Ordering::Relaxed) }
    /// Original secure-window decision, including the FLAG_SECURE lookup short circuit.
    pub(in crate::window_manager) fn is_secure_locked(&self) -> Result<bool, CallbackFailure> {
        if self.attributes.flags.load(Ordering::Relaxed) & 0x0000_2000 != 0 { return Ok(true); }
        let cache = native_framework::native_local_services::device_policy_cache()
            .map_err(CallbackFailure::new)?;
        match cache {
            Some(cache) => cache.is_screen_capture_allowed(self.show_user_id).map(|allowed| !allowed),
            // Only genuinely absent DPMI selects EmptyDevicePolicyCache (capture allowed).
            None => Ok(false),
        }
    }
    pub(in crate::window_manager) fn has_layout_flag_for_keyguard(&self, flag: u32) -> bool {
        self.attributes.flags.load(Ordering::Relaxed) & flag as i32 != 0
    }
    pub(in crate::window_manager) fn is_reparenting_for_window(&self) -> bool {
        self.with_container(|container| container.is_reparenting())
    }
    pub(in crate::window_manager) fn set_on_back_invoked_callback_info(&self, value: Option<Arc<
        native_framework::native_on_back_invoked_callback_info::OnBackInvokedCallbackInfo>>) {
        let previous = std::mem::replace(&mut *self.on_back_invoked_callback_info.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), value);
        drop(previous);
    }
    #[allow(dead_code)] // Original BackNavigationController reader; retain the live callback slot.
    pub(in crate::window_manager) fn on_back_invoked_callback_info(&self) -> Option<Arc<
        native_framework::native_on_back_invoked_callback_info::OnBackInvokedCallbackInfo>> {
        self.on_back_invoked_callback_info.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    fn clear_on_back_invoked_callback_info(&self) {
        self.set_on_back_invoked_callback_info(None);
    }
    pub(in crate::window_manager) fn add_child_window(self: &Arc<Self>, child: &Arc<Self>)
        -> Result<(), CallbackFailure> {
        if let Some(parent) = child.parent_for_ordering().filter(|_|
            !child.with_container(|container| container.is_reparenting())) {
            let mut message: Vec<u16> = "addChild: container=".to_utf16_vec();
            message.extend(child.name());
            message.extend(" is already a child of container=".encode_utf16());
            match &parent {
                AreaParent::WindowState(parent) => message.extend(parent.upgrade()
                    .expect("the incoming child lease preserves its original parent").name()),
                AreaParent::ActivityRecord(parent) => message.extend(parent.upgrade()
                    .expect("the incoming window lease preserves its ActivityRecord")
                    .diagnostic_string()?.encode_utf16()),
                AreaParent::WindowToken(parent) => message.extend(parent.upgrade()
                    .expect("the incoming window lease preserves its WindowToken").area_name()),
                _ => unreachable!("a WindowState has a WindowState or WindowToken parent"),
            }
            message.extend(" can't add to container=".encode_utf16());
            message.extend(self.name());
            return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
        }
        let count = self.with_container(|container| container.children().len());
        let mut position = None;
        for index in 0..count {
            let existing = self.with_container(|container| container.children().get(index).cloned())
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            let existing = existing.as_window_state().expect("WindowState children have WindowState type")
                .retained_window_reference();
            let layer = child.sub_layer();
            let other = existing.window.sub_layer();
            if layer < other || layer == other && layer < 0 {
                position = Some(index as i32);
                break;
            }
        }
        let same_child: Arc<dyn DisplayAreaObject> = child.clone();
        self.with_container(|container| {
            if let Some(position) = position { container.insert_child(same_child, position); }
            else { container.add_child(same_child); }
        });
        // Java mutates mChildren first; all child parent callbacks then observe
        // the same allocation in that live collection. Failure does not roll back.
        child.set_window_parent(Some(AreaParent::WindowState(Arc::downgrade(self))))
    }
    pub(in crate::window_manager) fn remove_child_window(self: &Arc<Self>, child: &Arc<Self>)
        -> Result<(), CallbackFailure> {
        let removed = self.with_container(|container| container.remove_child(child.as_ref()));
        let Some(removed) = removed else {
            let mut message: Vec<u16> = "removeChild: container=".to_utf16_vec();
            message.extend(child.name());
            message.extend(" is not a child of container=".encode_utf16());
            message.extend(self.name());
            return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
        };
        // Keep the removed allocation through the callbacks: removal only changes
        // mChildren here, not the child object's lifetime or its parent field.
        self.adjust_tree_weight(child.tree_weight()?.wrapping_neg())?;
        self.on_child_visible_requested_changed(None)?;
        if !child.with_container(|container| container.is_reparenting()) {
            child.set_window_parent(None)?;
        }
        drop(removed);
        Ok(())
    }
    pub(in crate::window_manager) fn set_window_parent(self: &Arc<Self>, parent: Option<AreaParent>)
        -> Result<(), CallbackFailure> {
        let old = self.parent_for_ordering();
        let old_lease = old.as_ref().map(WindowParentLease::retain);
        let new_lease = parent.as_ref().map(WindowParentLease::retain);
        let replaced = std::mem::replace(&mut *self.parent.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), parent);
        drop(replaced);
        // mWindowMap, inputMap, queued messages and linkToDeath may already hold
        // references when this parent changes. They all share the same native link;
        // publish its new root at the canonical commit, before callbacks can fail.
        // Both original parent locals stay live until all callbacks return.
        let roots = self.outward_parent_roots.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).upgrade();
        if let Some(roots) = roots {
            let retired = std::mem::replace(&mut *roots.parent.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner), new_lease.clone());
            drop(retired);
        }
        if let Some(parent) = &new_lease {
            parent.added_child(self)?;
        } else if self.with_container(|container| container.layer_state().has_animator_leash()) {
            self.cancel_animation()?;
        }
        if !self.with_container(|container| container.is_reparenting()) {
            self.on_sync_reparent(old_lease.as_ref(), new_lease.as_ref())?;
            if let Some(parent) = &new_lease {
                if let Some(display) = parent.raw_display()? {
                    let previous = self.with_container(|container| container.display_content())
                        .map_err(crate::window_manager::display_area::ordering_failure)?;
                    if !previous.as_ref().map_or(false,|previous| Arc::ptr_eq(previous, &display)) {
                        self.on_display_changed_for_window(Some(&display))?;
                    }
                }
            }
            self.on_window_parent_changed(new_lease.as_ref(), old_lease.as_ref())?;
        }
        Ok(())
    }

    fn configuration_child_at(&self, index: usize) -> Result<WindowStateReference, CallbackFailure> {
        let child = self.with_container(|container| container.children().get(index).cloned())
            .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
        Ok(child.as_window_state().expect("a WindowState child has the original WindowState type")
            .retained_window_reference())
    }

    /// SurfaceAnimator.removeLeash on this original WindowContainer allocation.
    /// All three virtual receiver reads happen before the reparent predicate.
    fn remove_animation_leash(&self, transaction: &mut Transaction,
        leash: &Arc<SurfaceControl>, destroy: bool) -> Result<bool, CallbackFailure> {
        let mut schedule = false;
        let surface = self.surface_control();
        let parent = self.parent_surface_control()?;
        let current = self.with_container(|container| container.current_animation_leash());
        let reparent = surface.is_some() && current.as_ref().map_or(true, |current|
            Arc::ptr_eq(current, leash));
        if reparent {
            let surface = surface.as_ref().expect("the original reparent predicate checked surface");
            if surface.is_valid() {
                if let Some(parent) = &parent {
                    if parent.is_valid() {
                        transaction.reparent(surface, parent)?;
                        schedule = true;
                    }
                }
            }
        }
        if destroy {
            transaction.remove(leash)?;
            schedule = true;
        }
        if reparent {
            self.on_animation_leash_lost(transaction)?;
            schedule = true;
        }
        Ok(schedule)
    }

    pub(in crate::window_manager) fn cancel_animation(&self) -> Result<(), CallbackFailure> {
        let owner = self.sync_transaction_for_window()?;
        let values = {
            let mut lease = PendingTransactionLease::new(owner.clone())
                .map_err(crate::window_manager::display_area::ordering_failure)?;
            self.reset_animation_for_cancel(lease.transaction())?
        };
        // Original virtual finish callbacks may reenter this same window and
        // Transaction. End the native mutable loan, not the WMS global monitor.
        if let Some(animation) = values.animation.as_ref() {
            DisplayAreaObject::on_animation_finished(self, values.animation_type, Some(animation.as_ref()))?;
            if let Some(finished) = values.finished.as_ref() {
                finished.on_animation_finished(values.animation_type, animation.as_ref())?;
            }
        }
        {
            let mut lease = PendingTransactionLease::new(owner)
                .map_err(crate::window_manager::display_area::ordering_failure)?;
            self.finish_animation_cancel(lease.transaction(), values, false)?;
        }
        self.service_for_surface()?.schedule_animation_locked()
    }

    fn reset_animation_for_cancel(&self, transaction: &mut Transaction)
        -> Result<crate::window_manager::display_area::AnimationCancelValues, CallbackFailure> {
        let values = self.with_container(|container| container.animation_cancel_values());
        self.reset_surface_animation(transaction, &values, false)?;
        if let Some(animation) = values.animation.as_ref() {
            if !self.with_container(|container| container.animation_start_delayed()) {
                animation.on_animation_cancelled(values.leash.as_deref())?;
                if let Some(cancelled) = values.cancelled.as_ref() { cancelled.run()?; }
            }
        }
        Ok(values)
    }
    fn reset_surface_animation(&self, transaction: &mut Transaction,
        values: &crate::window_manager::display_area::AnimationCancelValues, destroy: bool)
        -> Result<(), CallbackFailure> {
        let service = self.service_for_surface()?;
        service.remove_animation_transfer(values.animation.as_ref());
        let (animation, finished, snapshot) = self.with_container(|container| container.reset_animation_fields());
        drop(animation);
        drop(finished);
        if let Some(snapshot) = snapshot {
            crate::window_manager::display_area::AnimationSnapshot::cancel(&snapshot, transaction, !destroy)?;
        }
        let leash = self.with_container(|container| container.take_animation_leash());
        if let Some(leash) = leash {
            let schedule = self.remove_animation_leash(transaction, &leash, destroy)?;
            self.with_container(|container| container.set_animation_finished(false));
            if schedule { service.schedule_animation_locked()?; }
        }
        Ok(())
    }
    fn finish_animation_cancel(&self, transaction: &mut Transaction,
        values: crate::window_manager::display_area::AnimationCancelValues, restarting: bool) -> Result<(), CallbackFailure> {
        let service = self.service_for_surface()?;
        if let Some(snapshot) = values.snapshot {
            crate::window_manager::display_area::AnimationSnapshot::cancel(&snapshot, transaction, false)?;
        }
        if let Some(leash) = values.leash {
            transaction.remove(&leash)?;
            service.schedule_animation_locked()?;
        }
        if !restarting { self.with_container(|container| container.set_animation_start_delayed(false)); }
        Ok(())
    }

    /// WindowContainer's original Animatable callback, not WindowStateAnimator.
    fn on_animation_leash_lost(&self, transaction: &mut Transaction)
        -> Result<(), CallbackFailure> {
        self.with_container(|container| container.invalidate_animation_layer());
        let leash = self.with_container(|container| container.current_animation_leash());
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        service.surface_animation_runner_for_container()?
            .on_animation_leash_lost(leash.as_ref(), transaction)?;
        let previous = self.with_container(|container| container.take_current_animation_leash());
        drop(previous);
        self.with_container(|container| container.set_needs_z_boost(false));
        let parent = self.parent_for_ordering().as_ref().map(WindowParentLease::retain);
        if let Some(parent) = parent { parent.assign_child_layers_to(transaction)?; }
        self.update_surface_position(transaction)
    }

    /// SurfaceFreezer.unfreeze: cancel before clearing the snapshot, take the
    /// leash before removeLeash, then invoke onUnfrozen even when no leash existed.
    fn unfreeze_container(&self, transaction: &mut Transaction)
        -> Result<(), CallbackFailure> {
        let snapshot = self.with_container(|container| container.freezer_snapshot());
        if let Some(snapshot) = snapshot {
            crate::window_manager::display_area::AnimationSnapshot::cancel(&snapshot, transaction, false)?;
            let previous = self.with_container(|container| container.take_freezer_snapshot());
            drop(previous);
        }
        let leash = self.with_container(|container| container.take_freezer_leash());
        if let Some(leash) = leash {
            if self.remove_animation_leash(transaction, &leash, true)? {
                self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .schedule_animation_locked()?;
            }
        }
        let display = self.with_container(|container| container.display_content())
            .map_err(crate::window_manager::display_area::ordering_failure)?;
        if let Some(display) = display { display.container_unfrozen(self)?; }
        Ok(())
    }

    fn on_window_parent_changed(&self, new_parent: Option<&WindowParentLease>,
        _old_parent: Option<&WindowParentLease>) -> Result<(), CallbackFailure> {
        // ConfigurationContainer.onParentChanged uses the supplied new parent;
        // WindowContainer then rereads live mParent after configuration callbacks.
        if let Some(parent) = new_parent {
            let full = parent.configuration_source_for_tree(ConfigurationMember::Full);
            self.on_window_configuration_changed(&full)?;
            self.on_merged_window_configuration_changed()?;
        }
        let parent = self.parent_for_ordering().as_ref().map(WindowParentLease::retain);
        if let Some(parent) = &parent {
            if self.surface_control().is_none() {
                self.create_window_container_surface()?;
            } else {
                let owner = self.sync_transaction_for_window()?;
                let mut lease = PendingTransactionLease::new(owner)
                    .map_err(crate::window_manager::display_area::ordering_failure)?;
                let surface = self.surface_control()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let parent_surface = self.parent_surface_control()?;
                // Original WindowContainer.reparentSurfaceControl deliberately does
                // not reparent an active freezer/animator leash behind its owner.
                if !self.with_container(|container| container.surface_position_state().2) {
                    lease.transaction().reparent_nullable(&surface, parent_surface.as_deref())?;
                }
            }
            parent.assign_child_layers()?;
        }
        self.fields.lock().as_mut()
            .expect("original WindowState field initializers").drawn_state_evaluated = false;
        self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .reapply_magnification_spec()?;
        Ok(())
    }

    /// Original WindowState.onDisplayChanged around the one WindowContainer
    /// superclass body. Both displays and any IME target stay rooted to return.
    fn on_display_changed_for_window(&self, display: Option<&Arc<DisplayContent>>)
        -> Result<(), CallbackFailure> {
        let previous = self.with_container(|container| container.display_content())
            .map_err(crate::window_manager::display_area::ordering_failure)?;
        if let (Some(display), Some(previous)) = (display, previous.as_ref()) {
            if !Arc::ptr_eq(display, previous) && previous.is_ime_input_target_window(self) {
                // WindowState.getImeInputTarget reads raw mDisplayContent, not
                // the token's getDisplayContent projection.
                let target = self.with_container(|container| container.display_content())
                    .map_err(crate::window_manager::display_area::ordering_failure)?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?.ime_input_window();
                display.update_ime_input_and_control_target(target.as_ref())?;
                previous.set_ime_input_target_for_window(None)?;
            }
        }
        self.on_container_display_changed(display)?;
        if let Some(display) = display {
            let input_display_id = self.input_window_handle.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
                .expect("original WindowState input handle initialized").display_id();
            if input_display_id != display.display_id_for_root() {
                self.fields.lock().as_mut()
                    .expect("original WindowState field initializers").layout_seq =
                    display.layout_sequence_for_window().wrapping_sub(1);
                self.input_window_handle.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .as_mut().expect("same original WindowState input handle")
                    .set_display_id(display.display_id_for_root());
            }
        }
        Ok(())
    }

    fn on_container_display_changed(&self, display: Option<&Arc<DisplayContent>>)
        -> Result<(), CallbackFailure> {
        let old = self.with_container(|container| container.display_content())
            .map_err(crate::window_manager::display_area::ordering_failure)?;
        if let Some(old) = &old {
            if display.map_or(true, |display| !Arc::ptr_eq(display, old)) {
                old.remove_closing_changing_container(self)?;
                if old.remove_changing_container_for_display(self)? {
                    let owner = self.sync_transaction_for_window()?;
                    let mut transaction = PendingTransactionLease::new(owner)
                        .map_err(crate::window_manager::display_area::ordering_failure)?;
                    self.unfreeze_container(transaction.transaction())?;
                }
            }
        }
        self.with_container(|container| match display {
            Some(display) => container.set_display_content(display),
            None => container.clear_display_content(),
        });
        if let Some(display) = display {
            let owner = self.with_container(|container| container.pending_transaction());
            display.merge_local_pending_transaction(owner)?;
        }
        let sources = self.with_container(|container| container.clear_local_insets_sources());
        drop(sources);
        let count = self.with_container(|container| container.children().len());
        for index in (0..count).rev() {
            self.configuration_child_at(index)?.on_display_changed_for_window(display)?;
        }
        let count = self.container_listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        for index in (0..count).rev() {
            let listener = self.container_listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            listener.on_display_changed(display)?;
        }
        Ok(())
    }

    fn create_window_container_surface(&self) -> Result<(), CallbackFailure> {
        let mut builder = self.make_surface()?;
        let surface = builder.set_callsite("WindowContainer.setInitialSurfaceControlProperties")
            .build().map_err(SurfaceCreateError::into_callback_failure)?;
        let previous = self.surface_control.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace(Arc::clone(&surface));
        drop(previous);
        // WindowState inherits showSurfaceOnCreation=true, unlike ActivityRecord.
        let owner = self.sync_transaction_for_window()?;
        let mut lease = PendingTransactionLease::new(owner)
            .map_err(crate::window_manager::display_area::ordering_failure)?;
        lease.transaction().show(&surface)?;
        drop(lease);
        self.update_surface_position_non_organized()?;
        let specification = self.with_container(|container| container.last_magnification_spec());
        if let Some(specification) = specification {
            let owner = self.sync_transaction_for_window()?;
            let mut lease = PendingTransactionLease::new(owner)
                .map_err(crate::window_manager::display_area::ordering_failure)?;
            self.apply_magnification_spec(lease.transaction(), &specification)?;
        }
        Ok(())
    }

    /// ConfigurationContainer's merged pass reads each child's live parent again.
    /// This is separate from the full-configuration pass and does not notify listeners.
    fn on_merged_window_configuration_changed(&self) -> Result<(), CallbackFailure> {
        let parent = self.parent_for_ordering().as_ref().map(WindowParentLease::retain);
        let merged = parent.as_ref().map(|parent|
            parent.configuration_source_for_tree(ConfigurationMember::Merged));
        configuration_phase::apply_merged_parent(self,
            merged.as_ref().map(|source| source as &dyn ConfigurationFieldAccess))?;
        let count = self.with_container(|container| container.children().len());
        for index in (0..count).rev() {
            self.configuration_child_at(index)?.on_merged_window_configuration_changed()?;
        }
        Ok(())
    }

    fn on_configuration_container_changed(&self, parent_full: &dyn ConfigurationFieldAccess)
        -> Result<(), CallbackFailure> {
        configuration_phase::begin_parent_configuration(self, parent_full)?;
        self.on_merged_window_configuration_changed()?;
        if configuration_phase::resolved_override_changed(self)? {
            let count = self.with_container(|container| container.change_listener_count());
            for index in (0..count).rev() {
                let listener = self.with_container(|container| container.change_listener_at(index))
                    .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                let configuration = ConfigurationMemberFields::new(self, ConfigurationMember::Resolved);
                listener.on_requested_override_configuration_changed(&configuration)?;
            }
        }
        let count = self.with_container(|container| container.change_listener_count());
        for index in (0..count).rev() {
            let listener = self.with_container(|container| container.change_listener_at(index))
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            let configuration = ConfigurationMemberFields::new(self, ConfigurationMember::Merged);
            listener.on_merged_override_configuration_changed(&configuration)?;
        }
        let count = self.with_container(|container| container.children().len());
        for index in (0..count).rev() {
            let child = self.configuration_child_at(index)?;
            let configuration = ConfigurationMemberFields::new(self, ConfigurationMember::Full);
            child.on_window_configuration_changed(&configuration)?;
        }
        Ok(())
    }

    /// Original WindowState virtual entry captures its same inherited Full
    /// object; virtual getConfiguration below may also mutate the same mTempConfig.
    pub(in crate::window_manager) fn on_window_configuration_changed(&self, parent_full: &dyn ConfigurationFieldAccess)
        -> Result<(), CallbackFailure> {
        let current = self.full_configuration_reference_for_resolution()?;
        let temporary = WindowTemporaryConfigurationFields(self);
        set_to_fields_original(&temporary, &current)?;
        self.on_configuration_container_changed(parent_full)?;
        self.update_surface_position_non_organized()?;
        self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .schedule_animation_locked()?;
        if let Some(overlay) = self.with_container(|container| container.configuration_overlay()) {
            let configuration = self.configuration_fields_for_window()?;
            overlay.dispatch_configuration_changed(&configuration)?;
        }
        // The overlay's virtual getConfiguration can have written this same
        // scratch member. Keep the original Full loan and compare at this point.
        let diff = diff_field_sources_original(&current, &temporary, false, false)?;
        if diff != 0 {
            self.fields.lock().as_mut()
                .expect("original WindowState field initializers").last_config_reported_to_client = false;
        }
        let display = self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !display.is_ime_input_target_window(self) && !self.is_ime_layering_target()? {
            return Ok(());
        }
        if diff & 0x2000_0000 != 0 {
            let display = self.with_container(|container| container.display_content())
                .map_err(crate::window_manager::display_area::ordering_failure)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            display.update_ime_control_target(self.is_ime_layering_target()?)?;
        }
        Ok(())
    }

    /// Actual WindowState.getConfiguration source, including its process-global
    /// prefix and source fix-ups on the same independent scratch member.
    fn configuration_fields_for_window(&self) -> Result<WindowConfigurationFields<'_>, CallbackFailure> {
        let registered = {
            let parent = self.parent_window().map(|window| window.reference());
            let process = if let Some(parent) = &parent {
                parent.wpc_for_display_area_config_changes.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            } else {
                self.wpc_for_display_area_config_changes.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            };
            process.as_ref().map_or(false, |process| process.registered_for_display_area_config_changes())
        };
        if !registered {
            return Ok(WindowConfigurationFields::Full(self.full_configuration_reference_for_resolution()?));
        }
        // getProcessGlobalConfiguration deliberately obtains getParentWindow again;
        // the original parent may have changed in preceding virtual call paths.
        let global = {
            let parent = self.parent_window().map(|window| window.reference());
            let pid = parent.as_ref().map_or(self.session.pid, |parent| parent.session.pid);
            let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            service.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?
                .global_configuration_fields_for_window_pid(pid)?
        };
        let temporary = WindowTemporaryConfigurationFields(self);
        set_to_fields_original(&temporary, global.as_ref())?;
        let merged = ConfigurationMemberFields::new(self, ConfigurationMember::Merged);
        update_from_field_sources_original(&temporary, &merged, true)?;
        Ok(WindowConfigurationFields::Temporary(temporary))
    }

    /// Existing value consumers keep their DTO readout. Tree/overlay callbacks
    /// above use the actual source and never substitute this value for a member.
    pub(in crate::window_manager) fn configuration_for_window(&self) -> Result<Configuration, CallbackFailure> {
        let source = self.configuration_fields_for_window()?;
        configuration_phase::read_configuration(&source, |fields| fields.clone())
    }

    /// Original getInsetsState(bool). Fixed-rotation state bypasses enforce and
    /// the includeTransient argument, exactly as the original two-argument path.
    pub(in crate::window_manager) fn insets_state(&self, include_transient: bool)
        -> Result<Arc<Mutex<InsetsState>>, CallbackFailure> {
        let window = self.self_reference.upgrade()
            .expect("a live WindowState method retains its actual allocation").reference();
        let rotated = window.token.fixed_rotation_transform_insets_state()?;
        let display = self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let policy = display.insets_policy_for_window()?;
        if let Some(rotated) = rotated {
            return policy.adjust_insets_for_window(&window, rotated, false);
        }
        let frozen = self.fields.lock()
            .as_ref().expect("original WindowState field initializers").frozen_insets_state.clone();
        let raw = match frozen { Some(state) => state, None => self.merged_insets_state()? };
        // Original getWindowingMode and isAlwaysOnTop are independent virtual
        // Configuration reads; do not collapse them into one local snapshot.
        let mode = self.configuration_for_window()?.window.windowing_mode;
        let always_on_top = crate::window_manager::display_area::window_always_on_top(
            &self.configuration_for_window()?.window);
        let state = policy.enforce_insets_policy_for_target(&self.attributes, mode, always_on_top, raw)?;
        policy.adjust_insets_for_window(&window, state, include_transient)
    }

    /// Original getCompatInsetsState keeps the actual state at scale one,
    /// otherwise deep-copies sources before scaling the distinct returned state.
    pub(in crate::window_manager) fn compat_insets_state(&self) -> Result<Arc<Mutex<InsetsState>>, CallbackFailure> {
        let state = self.insets_state(false)?;
        if f32::from_bits(self.inv_global_scale.load(Ordering::Relaxed)) != 1.0 {
            let mut copy = InsetsState::copy_of(
                &state.lock().unwrap_or_else(std::sync::PoisonError::into_inner), true);
            copy.scale(f32::from_bits(self.inv_global_scale.load(Ordering::Relaxed)))?;
            return Ok(Arc::new(Mutex::new(copy)));
        }
        Ok(state)
    }

    fn merged_insets_state(&self) -> Result<Arc<Mutex<InsetsState>>, CallbackFailure> {
        let global = if self.attributes.receive_insets_ignoring_z_order.load(Ordering::Relaxed) {
            self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .insets_state_controller_for_policy().map_err(crate::window_manager::display_area::ordering_failure)?.raw_state()
        } else {
            Arc::clone(&self.fields.lock()
                .as_ref().expect("original WindowState field initializers").above_insets_state)
        };
        let local = self.fields.lock()
            .as_ref().expect("original WindowState field initializers").merged_local_insets_sources.clone();
        let Some(local) = local else { return Ok(global); };
        let copy = InsetsState::copy_of(&global.lock().unwrap_or_else(std::sync::PoisonError::into_inner), false);
        let state = Arc::new(Mutex::new(copy));
        let mut index = 0;
        loop {
            let source = {
                let local = local.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if index >= local.len() { break; }
                local.values().nth(index).cloned()
                    .expect("the index was checked in this same SparseArray borrow")
            };
            state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).add_source(source);
            index += 1;
        }
        Ok(state)
    }

    /// Original freezeInsetsState copies all Source objects once, after the
    /// complete live getInsetsState call has succeeded. Failure publishes nothing.
    pub(in crate::window_manager) fn freeze_insets_state(&self) -> Result<(), CallbackFailure> {
        if self.fields.lock().as_ref()
            .expect("original WindowState field initializers").frozen_insets_state.is_none() {
            let state = self.insets_state(false)?;
            let copy = InsetsState::copy_of(&state.lock().unwrap_or_else(std::sync::PoisonError::into_inner), true);
            let previous = std::mem::replace(&mut self.fields.lock().as_mut()
                .expect("original WindowState field initializers").frozen_insets_state,
                Some(Arc::new(Mutex::new(copy))));
            drop(previous);
        }
        Ok(())
    }
    pub(in crate::window_manager) fn clear_frozen_insets_state(&self) -> Result<(), CallbackFailure> {
        let previous = self.fields.lock().as_mut()
            .expect("original WindowState field initializers").frozen_insets_state.take();
        drop(previous);
        Ok(())
    }
    pub(in crate::window_manager) fn frozen_insets_state(&self) -> Option<Arc<Mutex<InsetsState>>> {
        self.fields.lock().as_ref()
            .expect("original WindowState field initializers").frozen_insets_state.clone()
    }

    pub(in crate::window_manager) fn is_ready_to_dispatch_insets_state(&self) -> bool {
        // This concrete Home class is constructed with its nonnull ActivityRecord;
        // shouldCheckTokenVisibleRequested is therefore true, not an inferred
        // display/visibility initial value. Wallpaper's separate token is unpaired.
        self.is_visible_requested() && self.frozen_insets_state().is_none()
    }

    pub(in crate::window_manager) fn set_above_insets_state_for_types(&self, raw: &Arc<Mutex<InsetsState>>, types: i32) {
        let above = Arc::clone(&self.fields.lock()
            .as_ref().expect("original WindowState field initializers").above_insets_state);
        let raw = raw.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        above.lock().unwrap_or_else(std::sync::PoisonError::into_inner).set_for_types(&raw, types);
    }

    pub(in crate::window_manager) fn notify_insets_changed(&self) -> Result<(), CallbackFailure> {
        self.fields.lock()
            .as_mut().expect("original WindowState field initializers")
            .window_frames.set_insets_changed(true);
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        service.post_insets_changed()?;
        if let Some(parent) = self.parent_for_ordering() {
            parent.update_overlay_insets_state(self)?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn notify_insets_control_changed(&self) -> Result<(), CallbackFailure> {
        if self.fields.lock()
            .as_ref().expect("original WindowState field initializers").removed { return Ok(()); }
        let display = self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let controller = display.insets_state_controller_for_policy()
            .map_err(crate::window_manager::display_area::ordering_failure)?;
        let state = self.compat_insets_state()?;
        let window = self.self_reference.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let target = window.reference();
        let controls = controller.get_controls_for_dispatch(&target)?;
        let client = native_framework::native_window_session_client::WindowClient::from_binder(
            self.client.clone())
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        match client.insets_control_changed_status(Some(state), controls) {
            Ok(()) => Ok(()),
            Err(error) => {
                let remote = native_framework::native_binder_death::is_remote_aidl_exception_status(&error);
                let failure = native_framework::native_binder_death::failure::status_to_callback_failure(error);
                if !remote { return Err(failure); }
                let mut message: Vec<u16> = "Failed to deliver inset control state change to w="
                    .to_utf16_vec();
                message.extend(self.description_utf16());
                crate::window_manager::window_surface_controller::warn_with_cause(&message, &failure)
            },
        }
    }

    pub(in crate::window_manager) fn show_bar_insets(&self, types: i32) -> Result<(), CallbackFailure> {
        self.dispatch_insets_visibility(true, types, false, None)
    }

    pub(in crate::window_manager) fn can_show_transient_bars(&self) -> bool {
        const SHOW_TRANSIENT_BARS_BY_SWIPE: i32 = 2;
        self.attributes.insets_flags.behavior.load(Ordering::Relaxed) & SHOW_TRANSIENT_BARS_BY_SWIPE != 0
    }

    pub(in crate::window_manager) fn dispatch_insets_visibility(&self, show: bool, types: i32, from_ime: bool,
        token: Option<Arc<native_framework::native_ime_tracker_token::Token>>)
        -> Result<(), CallbackFailure> {
        use native_framework::native_binder_death::failure::status_to_callback_failure;
        use native_framework::native_window_session_client::WindowClient;
        let client = WindowClient::from_binder(self.client.clone()).map_err(status_to_callback_failure)?;
        let result = if show { client.show_insets_status(types, from_ime, token) }
            else { client.hide_insets_status(types, from_ime, token) };
        let Err(error) = result else { return Ok(()); };
        let remote = native_framework::native_binder_death::is_remote_aidl_exception_status(&error);
        let failure = status_to_callback_failure(error);
        if !remote {
            return Err(failure);
        }
        let operation = if show { "showInsets" } else { "hideInsets" };
        let mut message = format!("Failed to deliver {operation} to w=").to_utf16_vec();
        message.extend(self.description_utf16());
        crate::window_manager::window_surface_controller::warn_with_cause(&message, &failure)
    }

    pub(in crate::window_manager) fn update_above_insets_state(&self, above: &Arc<Mutex<InsetsState>>,
        from_parent: Option<crate::window_manager::display_area::LocalInsetsSources>,
        changed: &mut Vec<WindowStateReference>) -> Result<(), CallbackFailure> {
        let local = self.with_container(|container| container.local_insets_sources());
        let merged = crate::window_manager::display_area::merge_local_insets_sources(from_parent, local);
        self.for_all_window_states(&mut |window| {
            let current = Arc::clone(&window.fields.lock()
                .as_ref().expect("original WindowState field initializers").above_insets_state);
            let different = if Arc::ptr_eq(&current, above) { false } else {
                let above = above.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                !current.lock().unwrap_or_else(std::sync::PoisonError::into_inner).equals(&above)?
            };
            if different {
                let above = above.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                current.lock().unwrap_or_else(std::sync::PoisonError::into_inner).set(&above, false);
                crate::window_manager::display_area::add_insets_changed_window(changed,
                    window.self_reference.upgrade().expect("the traversal holds this actual window").reference());
            }
            let previous = window.fields.lock()
                .as_ref().expect("original WindowState field initializers").merged_local_insets_sources.clone();
            if !crate::window_manager::display_area::local_insets_sources_equal(&merged, &previous) {
                let retired = std::mem::replace(&mut window.fields.lock().as_mut()
                    .expect("original WindowState field initializers").merged_local_insets_sources,
                    Some(Arc::clone(&merged)));
                drop(retired);
                crate::window_manager::display_area::add_insets_changed_window(changed,
                    window.self_reference.upgrade().expect("the traversal holds this actual window").reference());
            }
            if let Some(providers) = window.with_container(|container| container.insets_source_providers()) {
                let count = providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
                for index in (0..count).rev() {
                    let provider = providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .values().nth(index).cloned().expect("original WMS lock preserves provider size");
                    let source = provider.source();
                    above.lock().unwrap_or_else(std::sync::PoisonError::into_inner).add_source(source);
                }
            }
            Ok(false)
        }, true)?;
        Ok(())
    }

    pub(in crate::window_manager) fn is_drawn(&self) -> bool {
        let can_draw = {
            let state = self.fields.lock();
            let state = state.as_ref().expect("original WindowState field initializers");
            state.has_surface && !state.destroying
        };
        if !can_draw { return false; }
        let animator = self.animator.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().expect("original WindowStateAnimator constructor completed");
        matches!(animator.draw_state(), 3 | 4)
    }
    pub(in crate::window_manager) fn is_draw_finished_for_wallpaper(&self) -> bool {
        let drawable = {
            let fields = self.fields.lock();
            let fields = fields.as_ref().expect("original WindowState field initializers");
            fields.has_surface && !fields.destroying
        };
        drawable && matches!(self.animator.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("original WindowStateAnimator constructor completed").draw_state(), 2 | 3 | 4)
    }
    pub(in crate::window_manager) fn wallpaper_position(&self) -> (f32, f32, f32, f32, i32, i32) {
        let fields = self.fields.lock();
        let fields = fields.as_ref().expect("original WindowState field initializers");
        (fields.wallpaper_x, fields.wallpaper_y, fields.wallpaper_x_step,
            fields.wallpaper_y_step, fields.wallpaper_display_offset_x, fields.wallpaper_display_offset_y)
    }
    pub(in crate::window_manager) fn wallpaper_zoom_out(&self) -> f32 {
        self.fields.lock().as_ref()
            .expect("original WindowState field initializers").wallpaper_zoom_out
    }

    pub(in crate::window_manager) fn set_should_scale_wallpaper(&self, value: bool) -> bool {
        let mut fields = self.fields.lock();
        let fields = fields.as_mut().expect("original WindowState field initializers");
        if fields.should_scale_wallpaper == value { return false; }
        fields.should_scale_wallpaper = value;
        true
    }
    pub(in crate::window_manager) fn wallpaper_frames(&self) -> (Rect, Rect) {
        let fields = self.fields.lock();
        let fields = fields.as_ref().expect("original WindowState field initializers");
        (fields.window_frames.parent_frame, fields.window_frames.frame)
    }
    pub(in crate::window_manager) fn is_rtl_for_wallpaper(&self) -> bool {
        self.with_container(|container| container.full_configuration().screen_layout & 0xc0 == 0x80)
    }
    pub(in crate::window_manager) fn set_wallpaper_raw_position(&self, x: f32, y: f32, x_step: f32, y_step: f32) -> bool {
        let mut fields = self.fields.lock();
        let fields = fields.as_mut().expect("original WindowState field initializers");
        // Original != comparison (not Float.compare), and steps alone do not
        // change anything. Assign all four before the failable offset update.
        if fields.wallpaper_x == x && fields.wallpaper_y == y { return false; }
        fields.wallpaper_x=x; fields.wallpaper_y=y;
        fields.wallpaper_x_step=x_step; fields.wallpaper_y_step=y_step; true
    }
    pub(in crate::window_manager) fn set_computed_wallpaper_position(
        &self, x: f32, x_step: f32, y: f32, y_step: f32, zoom: f32,
    ) -> (bool, bool, f32) {
        let mut fields = self.fields.lock();
        let fields = fields.as_mut().expect("original WindowState field initializers");
        let x_changed = fields.wallpaper_x != x || fields.wallpaper_x_step != x_step;
        let y_changed = fields.wallpaper_y != y || fields.wallpaper_y_step != y_step;
        let zoom_changed = !Self::same_wallpaper_float(fields.wallpaper_zoom_out, zoom);
        if x_changed {
            fields.wallpaper_x = x;
            fields.wallpaper_x_step = x_step;
        }
        if y_changed {
            fields.wallpaper_y = y;
            fields.wallpaper_y_step = y_step;
        }
        if zoom_changed {
            fields.wallpaper_zoom_out = zoom;
        }
        (x_changed || y_changed || zoom_changed, fields.should_scale_wallpaper, fields.wallpaper_zoom_out)
    }
    pub(in crate::window_manager) fn set_wallpaper_raw_zoom(&self, zoom: f32) -> bool {
        let mut fields = self.fields.lock();
        let fields = fields.as_mut().expect("original WindowState field initializers");
        if Self::same_wallpaper_float(fields.wallpaper_zoom_out, zoom) { return false; }
        fields.wallpaper_zoom_out = zoom;
        true
    }
    fn same_wallpaper_float(left: f32, right: f32) -> bool {
        // Float.compare distinguishes signed zero and canonicalizes all NaNs.
        let bits = |value: f32| if value.is_nan() { 0x7fc0_0000 } else { value.to_bits() };
        bits(left) == bits(right)
    }
    pub(in crate::window_manager) fn set_wallpaper_offset(&self, dx: i32, dy: i32, scale: f32)
        -> Result<bool, CallbackFailure> {
        {
            let mut fields = self.fields.lock();
            let fields = fields.as_mut().expect("original WindowState field initializers");
            if fields.x_offset == dx && fields.y_offset == dy
                && Self::same_wallpaper_float(fields.wallpaper_scale, scale) { return Ok(false); }
            fields.x_offset = dx;
            fields.y_offset = dy;
            fields.wallpaper_scale = scale;
        }
        self.service_for_surface()?.schedule_animation_locked()?;
        Ok(true)
    }
    pub(in crate::window_manager) fn transition_controller_for_wallpaper(&self)
        -> Arc<crate::native_activity_task_manager::ActivityTaskTransitionController> {
        self.with_container(|container| container.transition_controller())
    }
    pub(in crate::window_manager) fn activity_for_wallpaper(&self) -> Result<Option<Arc<ActivityRecord>>, CallbackFailure> {
        self.activity_record()
    }
    pub(in crate::window_manager) fn can_show_when_locked(&self) -> Result<bool, CallbackFailure> {
        match self.activity_record()? {
            Some(activity) => activity.can_show_when_locked_for_finish(),
            None => Ok(self.attributes.flags.load(Ordering::Relaxed) & 0x0008_0000 != 0),
        }
    }
    pub(in crate::window_manager) fn can_be_hidden_by_keyguard(&self) -> Result<bool, CallbackFailure> {
        if self.activity_record()?.is_some() {
            return Ok(false);
        }
        const TYPE_NOTIFICATION_SHADE: i32 = 2040;
        const TYPE_STATUS_BAR: i32 = 2000;
        const TYPE_NAVIGATION_BAR: i32 = 2019;
        const TYPE_WALLPAPER: i32 = 2013;
        if matches!(self.window_type(), TYPE_NOTIFICATION_SHADE | TYPE_STATUS_BAR
            | TYPE_NAVIGATION_BAR | TYPE_WALLPAPER) {
            return Ok(false);
        }
        let shade_layer = self.policy.window_layer_from_type(TYPE_NOTIFICATION_SHADE, false, false);
        Ok(self.window_layer()? < shade_layer)
    }
    pub(in crate::window_manager) fn has_drawn(&self) -> bool {
        self.animator.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .expect("original WindowStateAnimator constructor completed").draw_state() == 4
    }

    fn apply_ime_windows_if_needed(&self, callback: &mut dyn FnMut(&WindowState)
        -> Result<bool, CallbackFailure>, top_to_bottom: bool) -> Result<bool, CallbackFailure> {
        if !self.is_ime_layering_target()? { return Ok(false); }
        // getImeInputTarget reads the cached superclass field, unlike
        // isImeLayeringTarget's getDisplayContent virtual projection.
        let display = self.cached_display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let target = display.ime_input_window();
        if target.as_ref().map_or(false,|target| !(target.is_drawn() || target.is_visible_requested())) {
            return Ok(false);
        }
        let display = self.cached_display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        display.for_all_ime_windows(&mut |window| callback(&window.retained_window_reference()), top_to_bottom)
    }

    fn apply_in_order_with_ime_windows(&self, callback: &mut dyn FnMut(&WindowState)
        -> Result<bool, CallbackFailure>, top_to_bottom: bool) -> Result<bool, CallbackFailure> {
        if top_to_bottom {
            if self.apply_ime_windows_if_needed(callback, true)? || callback(self)? { return Ok(true); }
        } else if callback(self)? || self.apply_ime_windows_if_needed(callback, false)? { return Ok(true); }
        Ok(false)
    }

    /// Original WindowState.forAllWindows is not recursive through sub-windows:
    /// each immediate child uses applyInOrderWithImeWindows. Counts/children and
    /// sublayers are read at their original live iteration points.
    pub(in crate::window_manager) fn for_all_window_states(&self, callback: &mut dyn FnMut(&WindowState)
        -> Result<bool, CallbackFailure>, top_to_bottom: bool) -> Result<bool, CallbackFailure> {
        let count = self.with_container(|container| container.children().len());
        if count == 0 { return self.apply_in_order_with_ime_windows(callback, top_to_bottom); }
        if top_to_bottom {
            let mut index = count as isize - 1;
            let mut child = self.configuration_child_at(index as usize)?;
            while index >= 0 && child.sub_layer() >= 0 {
                if child.apply_in_order_with_ime_windows(callback, true)? { return Ok(true); }
                index -= 1;
                if index < 0 { break; }
                child = self.configuration_child_at(index as usize)?;
            }
            if self.apply_in_order_with_ime_windows(callback, true)? { return Ok(true); }
            while index >= 0 {
                if child.apply_in_order_with_ime_windows(callback, true)? { return Ok(true); }
                index -= 1;
                if index < 0 { break; }
                child = self.configuration_child_at(index as usize)?;
            }
        } else {
            let mut index = 0;
            let mut child = self.configuration_child_at(index)?;
            while index < count && child.sub_layer() < 0 {
                if child.apply_in_order_with_ime_windows(callback, false)? { return Ok(true); }
                index += 1;
                if index >= count { break; }
                child = self.configuration_child_at(index)?;
            }
            if self.apply_in_order_with_ime_windows(callback, false)? { return Ok(true); }
            while index < count {
                if child.apply_in_order_with_ime_windows(callback, false)? { return Ok(true); }
                index += 1;
                if index >= count { break; }
                child = self.configuration_child_at(index)?;
            }
        }
        Ok(false)
    }

    pub(in crate::window_manager) fn is_ime_overlay_layering_target(&self) -> Result<bool, CallbackFailure> {
        // Preserve the virtual display/target read before the live LayoutParams
        // flag read. FLAG_ALT_FOCUSABLE_IM | FLAG_NOT_FOCUSABLE is not a cache.
        Ok(self.is_ime_layering_target()?
            && self.attributes.flags.load(Ordering::Relaxed) & (0x0002_0000 | 8) != 0)
    }

    pub(in crate::window_manager) fn in_relaunching_activity(&self) -> Result<bool, CallbackFailure> {
        Ok(self.activity_record()?.as_ref().map_or(false, |activity| activity.is_relaunching_for_window()))
    }

    pub(in crate::window_manager) fn message_object(&self) -> native_framework::native_handler_runtime::ObjectToken {
        self.message_object
    }

    pub(in crate::window_manager) fn is_ime_layering_target(&self) -> Result<bool, CallbackFailure> {
        let display = self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(display.is_ime_layering_target_window(self))
    }

    /// WindowState's bounds override is distinct from its configuration bounds:
    /// size-compatible tokens supply the token's actual virtual bounds instead.
    pub(in crate::window_manager) fn bounds_for_window(&self) -> Result<Rect, CallbackFailure> {
        let token = self.token.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if token.has_size_compat_bounds() { token.bounds_for_window() }
        else { Ok(self.configuration_for_window()?.window.bounds) }
    }

    pub(in crate::window_manager) fn requested_size_for_layout(&self) -> (i32, i32) {
        let fields = self.fields.lock();
        let fields = fields.as_ref().expect("original WindowState field initializers");
        (fields.requested_width, fields.requested_height)
    }
    pub(in crate::window_manager) fn accept_relayout_sequence(&self, sequence: i32) -> bool {
        let mut fields = self.fields.lock();
        let fields = fields.as_mut().expect("original WindowState field initializers");
        match fields.relayout_seq.cmp(&sequence) {
            std::cmp::Ordering::Less => fields.relayout_seq = sequence,
            std::cmp::Ordering::Greater => return false,
            std::cmp::Ordering::Equal => {}
        }
        true
    }
    pub(in crate::window_manager) fn cancel_and_redraw(&self) -> bool {
        self.prepare_sync_sequence() > 0
    }
    pub(in crate::window_manager) fn prepare_sync_sequence(&self) -> i32 {
        self.fields.lock().as_ref()
            .expect("original WindowState field initializers").prepare_sync_seq_id
    }
    pub(in crate::window_manager) fn sync_sequence(&self) -> i32 {
        self.fields.lock().as_ref()
            .expect("original WindowState field initializers").sync_seq_id
    }

    pub(in crate::window_manager) fn finish_drawing(&self, mut transaction: Option<&Arc<Mutex<Transaction>>>,
        sequence: i32) -> Result<bool, CallbackFailure> {
        let redraw_time = self.fields.lock()
            .as_ref().expect("original WindowState field initializers")
            .orientation_change_redraw_request_time;
        if redraw_time > 0 {
            let duration = native_framework::native_system_clock_client::elapsed_realtime()
                .wrapping_sub(redraw_time);
            let mut text: Vec<u16> = "finishDrawing of orientation change: ".to_utf16_vec();
            text.extend(self.diagnostic_string().iter().copied());
            text.extend(format!(" {duration}ms").encode_utf16());
            native_framework::native_log_output::record_utf16(native_framework::native_log_output::SYSTEM,
                4, crate::window_manager::WINDOW_MANAGER_LOG_TAG, &text);
            self.fields.lock().as_mut()
                .expect("original WindowState field initializers").orientation_change_redraw_request_time = 0;
        } else if let Some(activity) = self.activity_record()? {
            if activity.relaunch_start_time_for_drawing() != 0
                && activity.find_main_window(false)?.as_ref()
                    .map_or(false, |window| std::ptr::eq(window.window.as_ref(), self)) {
                let duration = native_framework::native_system_clock_client::elapsed_realtime()
                    .wrapping_sub(activity.relaunch_start_time_for_drawing());
                let mut text: Vec<u16> = "finishDrawing of relaunch: ".to_utf16_vec();
                text.extend(self.diagnostic_string().iter().copied());
                text.extend(format!(" {duration}ms").encode_utf16());
                native_framework::native_log_output::record_utf16(native_framework::native_log_output::SYSTEM,
                    4, crate::window_manager::WINDOW_MANAGER_LOG_TAG, &text);
                activity.finish_or_abort_replacing_window_for_removal()?;
            }
        }
        if self.window_type() == 3 {
            if let Some(activity) = self.activity_record()? { activity.notify_starting_window_drawn()?; }
        }
        let sync_active = self.prepare_sync_sequence() > 0;
        let sync_still_pending = sync_active && self.prepare_sync_sequence() > sequence;
        if sync_still_pending {
            if let Some(transaction) = transaction {
                let surface = self.window_animator()?.surface_controller()
                    .and_then(|controller| controller.surface_control());
                if let Some(surface) = surface {
                    transaction.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .unset_buffer(&surface);
                }
            }
        }
        let has_sync_handlers = self.execute_draw_handlers(transaction, sequence)?;
        let mut skip_layout = false;
        let mut layout_needed = false;
        let display = self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let controller = display.async_rotation_controller_for_drawing()?;
        let async_consumed = match controller {
            Some(controller) => controller.handle_finish_drawing(self, transaction)?,
            None => false,
        };
        if async_consumed {
            transaction = None;
            skip_layout = true;
        } else if sync_active {
            if !sync_still_pending {
                layout_needed = self.with_container(|container| container.on_sync_finished_drawing());
            }
            self.merge_post_draw_sync_transaction(transaction)?;
            transaction = None;
        } else if self.use_blast_sync() {
            layout_needed = self.with_container(|container| container.on_sync_finished_drawing());
        }
        let animator = self.window_animator()?;
        layout_needed |= match transaction {
            None => animator.finish_drawing_locked(None)?,
            Some(transaction) => animator.finish_drawing_locked(Some(
                &mut *transaction.lock().unwrap_or_else(std::sync::PoisonError::into_inner)))?,
        };
        Ok(!skip_layout && (has_sync_handlers || layout_needed))
    }

    fn merge_post_draw_sync_transaction(&self, transaction: Option<&Arc<Mutex<Transaction>>>)
        -> Result<(), CallbackFailure> {
        if let Some(transaction) = transaction {
            let mut sync = PendingTransactionLease::new(self.sync_transaction_for_window()?)
                .map_err(crate::window_manager::display_area::ordering_failure)?;
            sync.transaction().merge(&mut transaction.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        }
        Ok(())
    }

    fn execute_draw_handlers_to(&self, transaction: &mut Transaction, sequence: i32)
        -> Result<bool, CallbackFailure> {
        let mut removed = Vec::new();
        let mut index = 0;
        loop {
            let handler = self.draw_handlers.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).get(index).cloned();
            let Some(handler) = handler else { break; };
            if handler.seq_id <= sequence {
                // Do not borrow the list's storage lock across the actual consumer.
                // All removals, including earlier successful consumers, are normal-only.
                (handler.consumer)(transaction)?;
                removed.push(handler);
            }
            index += 1;
        }
        for handler in &removed {
            let removed_handler = {
                let mut handlers = self.draw_handlers.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                handlers.iter().position(|entry| Arc::ptr_eq(entry, handler))
                    .map(|index| handlers.remove(index))
            };
            drop(removed_handler);
        }
        let had_handlers = !removed.is_empty();
        if had_handlers { self.service_for_surface()?.remove_window_blast_sync_timeout(self)?; }
        Ok(had_handlers)
    }

    fn execute_draw_handlers(&self, transaction: Option<&Arc<Mutex<Transaction>>>, sequence: i32)
        -> Result<bool, CallbackFailure> {
        if let Some(transaction) = transaction {
            self.execute_draw_handlers_to(&mut transaction.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner), sequence)
        } else {
            let owner = self.fields.lock()
                .as_ref().expect("original WindowState field initializers").tmp_transaction.clone();
            let mut temporary = PendingTransactionLease::new(owner).map_err(crate::window_manager::display_area::ordering_failure)?;
            let result = self.execute_draw_handlers_to(temporary.transaction(), sequence)?;
            temporary.transaction().apply();
            Ok(result)
        }
    }

    pub(in crate::window_manager) fn immediately_notify_blast_sync(&self) -> Result<(), CallbackFailure> {
        self.finish_drawing(None, i32::MAX)?;
        self.service_for_surface()?.remove_window_blast_sync_timeout(self)?;
        Ok(())
    }
    pub(in crate::window_manager) fn set_requested_size(&self, width: i32, height: i32) {
        let mut fields = self.fields.lock();
        let fields = fields.as_mut().expect("original WindowState field initializers");
        if fields.requested_width != width || fields.requested_height != height {
            fields.layout_needed = true;
            fields.requested_width = width;
            fields.requested_height = height;
        }
    }
    pub(in crate::window_manager) fn set_window_scale(&self, width: i32, height: i32) {
        let scaled = self.attributes.flags.load(Ordering::Relaxed) & 0x4000 != 0;
        let horizontal = self.attributes.width.load(Ordering::Relaxed);
        let vertical = self.attributes.height.load(Ordering::Relaxed);
        let mut fields = self.fields.lock();
        let fields = fields.as_mut().expect("original WindowState field initializers");
        fields.h_scale = if scaled && horizontal != width { horizontal as f32 / width as f32 } else { 1.0 };
        fields.v_scale = if scaled && vertical != height { vertical as f32 / height as f32 } else { 1.0 };
    }
    pub(in crate::window_manager) fn relayout_called(&self) -> bool {
        self.fields.lock().as_ref()
            .expect("original WindowState field initializers").relayout_called
    }
    pub(in crate::window_manager) fn mark_layout_needed(&self) {
        self.fields.lock().as_mut()
            .expect("original WindowState field initializers").layout_needed = true;
    }
    pub(in crate::window_manager) fn begin_relayout(&self, visibility: i32, flags: i32) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock();
            let fields = fields.as_mut().expect("original WindowState field initializers");
            fields.relayout_called = true;
            fields.in_relayout = true;
        }
        self.view_visibility.store(visibility, Ordering::Relaxed);
        self.set_display_layout_needed()?;
        self.fields.lock().as_mut()
            .expect("original WindowState field initializers").given_insets_pending = flags & 1 != 0;
        Ok(())
    }
    pub(in crate::window_manager) fn end_relayout(&self) {
        self.fields.lock().as_mut()
            .expect("original WindowState field initializers").in_relayout = false;
    }
    pub(in crate::window_manager) fn view_visibility_for_relayout(&self) -> i32 {
        self.view_visibility.load(Ordering::Relaxed)
    }
    pub(in crate::window_manager) fn use_blast_sync(&self) -> bool {
        self.with_container(|container| container.sync_state()) != 0
            || !self.draw_handlers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty()
    }
    pub(in crate::window_manager) fn adjust_starting_window_flags(&self) -> Result<(), CallbackFailure> {
        if self.window_type() != 1 { return Ok(()); }
        let Some(activity) = self.activity_record()? else { return Ok(()); };
        if let Some(starting) = activity.starting_window_for_relayout() {
            const MASK: i32 = 0x0008_0000 | 0x0040_0000 | 1;
            let flags = (starting.attributes.flags.load(Ordering::Relaxed) & !MASK)
                | (self.attributes.flags.load(Ordering::Relaxed) & MASK);
            starting.attributes.flags.store(flags, Ordering::Relaxed);
        }
        Ok(())
    }
    pub(in crate::window_manager) fn relayout_visible_window(&self, mut result: i32) -> Result<i32, CallbackFailure> {
        let was_visible = self.is_visible();
        if !was_visible || !self.is_drawn() { result |= 1; }
        if self.is_animating_exit() {
            let mut message: Vec<u16> = "relayoutVisibleWindow: ".to_utf16_vec();
            message.extend(self.diagnostic_string());
            let (remove, destroying) = {
                let fields = self.fields.lock();
                let fields = fields.as_ref().expect("original WindowState field initializers");
                (fields.remove_on_exit, fields.destroying)
            };
            message.extend(format!(" mAnimatingExit=true, mRemoveOnExit={remove}, mDestroying={destroying}").encode_utf16());
            native_framework::native_log_output::record_utf16(3, 3,
                crate::window_manager::WINDOW_MANAGER_LOG_TAG, &message);
            if self.is_animating(0, -1)? { self.cancel_animation()?; }
            self.fields.lock().as_mut()
                .expect("original WindowState field initializers").animating_exit = false;
        }
        let destroying = self.fields.lock().as_ref()
            .expect("original WindowState field initializers").destroying;
        if destroying {
            self.set_destroying(false);
            self.service_for_surface()?.remove_destroy_surface_window(self);
        }
        let animator = self.window_animator()?;
        if !was_visible { animator.set_enter_animation_pending(true); }
        let rotation = self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.rotation_for_relayout()?;
        self.fields.lock().as_mut()
            .expect("original WindowState field initializers").last_visible_layout_rotation = rotation;
        animator.set_relayout_animation_state(None, true);
        native_framework::native_trace_client::trace_begin(1 << 5, Some("prepareToDisplay"));
        let outcome = self.prepare_window_to_display_during_relayout(was_visible);
        native_framework::native_trace_client::trace_end(1 << 5);
        outcome?;
        Ok(result)
    }
    fn prepare_window_to_display_during_relayout(&self, was_visible: bool) -> Result<(), CallbackFailure> {
        let turn = self.attributes.flags.load(Ordering::Relaxed) & 0x0020_0000 != 0
            || self.activity_record()?.map(|activity| activity.can_turn_screen_on_for_resume())
                .transpose()?.unwrap_or(false);
        if turn {
            return Err(crate::window_manager::display_area::ordering_failure(
                "WindowState theater-mode/Dream/PowerManager wake receiver is not paired"));
        }
        if was_visible { return Ok(()); }
        if self.attributes.soft_input_mode.load(Ordering::Relaxed) & 0xf0 == 0x10 {
            self.mark_layout_needed();
        }
        if self.is_drawn() && self.token.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .ok_to_animate_for_window()? {
            self.window_animator()?.apply_enter_animation_locked()?;
        }
        Ok(())
    }
    pub(in crate::window_manager) fn destroy_surface_for_relayout_exit(&self, app_stopped: bool)
        -> Result<bool, CallbackFailure> {
        self.destroy_surface(false, app_stopped)
    }

    pub(in crate::window_manager) fn destroy_surface(&self, cleanup_on_resume: bool, app_stopped: bool)
        -> Result<bool, CallbackFailure> {
        let children = self.animation_children()?;
        let mut destroyed = false;
        for child in children.iter().rev() {
            let child = child.as_window_state().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .retained_window_reference();
            destroyed |= child.destroy_surface(cleanup_on_resume, app_stopped)?;
        }
        let (allowed, destroying, remove) = {
            let fields = self.fields.lock();
            let fields = fields.as_ref().expect("original WindowState field initializers");
            (fields.removal_allowed, fields.destroying, fields.remove_on_exit)
        };
        if !app_stopped && !allowed && !cleanup_on_resume { return Ok(destroyed); }
        if destroying {
            if !cleanup_on_resume || remove { self.destroy_surface_unchecked()?; }
            if remove { self.outward_reference().window.remove_immediately()?; }
            if cleanup_on_resume { self.request_update_wallpaper_for_visibility()?; }
            self.set_destroying(false);
            destroyed = true;
            let display = self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if let Some(activity) = self.activity_record()? {
                if display.app_transition_for_launch()?.is_transition_set() && display.is_opening_activity(&activity)? {
                    self.service_for_surface()?.request_traversal_locked()?;
                }
            }
        }
        Ok(destroyed)
    }
    pub(in crate::window_manager) fn mark_redraw_for_sync_reported(&self) {
        self.fields.lock().as_mut()
            .expect("original WindowState field initializers").redraw_for_sync_reported = true;
    }
    pub(in crate::window_manager) fn clear_resized_while_gone(&self) {
        self.fields.lock().as_mut()
            .expect("original WindowState field initializers").resized_while_gone = false;
    }
    pub(in crate::window_manager) fn on_resize_handled(&self) {
        self.fields.lock().as_mut()
            .expect("original WindowState field initializers").window_frames.on_resize_handled();
    }
    pub(in crate::window_manager) fn global_scale_for_layout(&self) -> f32 {
        f32::from_bits(self.global_scale.load(Ordering::Relaxed))
    }
    pub(in crate::window_manager) fn layout_attached(&self) -> bool { self.layout_attached.load(Ordering::Relaxed) }
    pub(in crate::window_manager) fn parent_window_for_layout(&self) -> Result<Option<WindowStateReference>, CallbackFailure> {
        match self.retained_parent_for_callback()? {
            Some(WindowParentLease::Window(window)) => Ok(Some(window)),
            _ => Ok(None),
        }
    }
    fn retained_parent_for_callback(&self) -> Result<Option<WindowParentLease>, CallbackFailure> {
        let parent = self.parent_for_ordering();
        Ok(parent.as_ref().map(WindowParentLease::retain))
    }
    pub(in crate::window_manager) fn assign_parent_child_layers(&self) -> Result<(), CallbackFailure> {
        self.retained_parent_for_callback()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .assign_child_layers()
    }
    pub(in crate::window_manager) fn inverse_global_scale_for_window(&self) -> f32 {
        f32::from_bits(self.inv_global_scale.load(Ordering::Relaxed))
    }
    pub(in crate::window_manager) fn has_wallpaper_for_window(&self) -> bool {
        self.attributes.flags.load(Ordering::Relaxed) & 0x0010_0000 != 0
            || self.token.upgrade().expect("the whole-window reference retains the original token")
                .as_activity_record().map_or(false, |activity| activity.has_wallpaper_background_for_letterbox())
    }
    pub(in crate::window_manager) fn original_window_layer(&self) -> i32 {
        self.fields.lock().as_ref()
            .expect("original WindowState field initializers").layer
    }
    /// Original AnrController reads the policy layer before this same base layer.
    pub(in crate::window_manager) fn is_above_system_for_anr(&self) -> bool {
        let overlay=self.policy.window_layer_from_type(2038,self.owner_can_add_internal_system_window,false);
        self.base_layer.load(Ordering::Relaxed)>overlay
    }
    pub(in crate::window_manager) fn base_layer_for_wallpaper(&self) -> i32 {
        self.base_layer.load(Ordering::Relaxed)
    }
    pub(in crate::window_manager) fn layout_required(&self, attached: bool) -> Result<bool, CallbackFailure> {
        let visible = if attached {
            self.view_visibility.load(Ordering::Relaxed) != 8 && self.fields.lock().as_ref()
                .expect("original WindowState field initializers").relayout_called
        } else { !self.is_gone_for_layout()? };
        let fields = self.fields.lock();
        let fields = fields.as_ref().expect("original WindowState field initializers");
        Ok(visible || !fields.have_frame || fields.layout_needed)
    }
    pub(in crate::window_manager) fn prepare_layout(&self, initial: bool) -> bool {
        let mut fields = self.fields.lock();
        let fields = fields.as_mut().expect("original WindowState field initializers");
        if initial { fields.window_frames.set_content_changed(false); }
        fields.surface_placement_needed = true;
        fields.layout_needed = false;
        fields.layout_seq == -1
    }
    pub(in crate::window_manager) fn finish_layout(&self, sequence: i32, first_layout: bool) {
        let mut fields = self.fields.lock();
        let fields = fields.as_mut().expect("original WindowState field initializers");
        fields.layout_seq = sequence;
        if first_layout {
            if !fields.window_frames.frame.is_empty() {
                fields.window_frames.last_frame = fields.window_frames.frame;
                fields.window_frames.last_rel_frame = fields.window_frames.rel_frame;
            }
            fields.window_frames.on_resize_handled();
        }
    }
    pub(in crate::window_manager) fn skip_layout(&self) -> Result<bool, CallbackFailure> {
        Ok(self.activity_record()?.as_ref().map_or(false, |activity| activity.wait_for_entering_pinned_mode()))
    }
    pub(in crate::window_manager) fn set_frames(&self, frames: &native_framework::native_client_window_frames::ClientWindowFrames,
        requested_width: i32, requested_height: i32) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock();
            let fields = fields.as_mut().expect("original WindowState field initializers");
            fields.tmp_rect = fields.window_frames.parent_frame;
            fields.window_frames.display_frame = frames.display_frame;
            fields.window_frames.parent_frame = frames.parent_frame;
            fields.window_frames.frame = frames.frame;
            fields.window_frames.compat_frame = fields.window_frames.frame;
            let inverse = f32::from_bits(self.inv_global_scale.load(Ordering::Relaxed));
            if inverse != 1.0 { fields.window_frames.compat_frame.scale(inverse); }
            fields.window_frames.set_parent_frame_was_clipped_by_display_cutout(
                frames.is_parent_frame_clipped_by_display_cutout);
            fields.window_frames.rel_frame = fields.window_frames.frame;
        }
        let parent_bounds = match self.retained_parent_for_callback()? {
            Some(WindowParentLease::Window(parent)) if self.is_child_window() => parent.frame_for_policy(),
            Some(parent) => parent.bounds()?,
            None => Rect::default(),
        };
        let (frame, update_wallpaper_offset) = {
            let mut fields = self.fields.lock();
            let fields = fields.as_mut().expect("original WindowState field initializers");
            let frame = fields.window_frames.frame;
            fields.window_frames.rel_frame.offset_to(frame.left.wrapping_sub(parent_bounds.left),
                frame.top.wrapping_sub(parent_bounds.top));
            if requested_width != fields.last_requested_width || requested_height != fields.last_requested_height
                || fields.tmp_rect != fields.window_frames.parent_frame {
                fields.last_requested_width = requested_width;
                fields.last_requested_height = requested_height;
                fields.window_frames.set_content_changed(true);
            }
            if self.window_type() == 2034 && fields.window_frames.frame != fields.window_frames.last_frame {
                fields.moved_by_resize = true;
            }
            let update_wallpaper_offset = self.is_wallpaper()
                && (fields.window_frames.last_frame.width() != frame.width()
                    || fields.window_frames.last_frame.height() != frame.height());
            (frame, update_wallpaper_offset)
        };
        if update_wallpaper_offset {
            self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .wallpaper_controller_for_window()?.update_wallpaper_offset(
                    &self.retained_window_reference(), false)?;
        }
        self.update_source_frame(frame)?;
        if !self.is_child_window() {
            if let Some(activity) = self.activity_record()? { activity.layout_letterbox(self)?; }
        }
        let mut fields = self.fields.lock();
        let fields = fields.as_mut().expect("original WindowState field initializers");
        fields.surface_placement_needed = true;
        fields.have_frame = true;
        Ok(())
    }
    pub(in crate::window_manager) fn update_source_frame(&self, frame: Rect) -> Result<(), CallbackFailure> {
        let Some(providers) = self.insets_source_providers_for_policy() else { return Ok(()); };
        if self.fields.lock().as_ref()
            .expect("original WindowState field initializers").given_insets_pending { return Ok(()); }
        let count = providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        for index in (0..count).rev() {
            let provider = providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .values().nth(index).cloned().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
                    "WindowContainer insets provider SparseArray index exception is not paired"))?;
            provider.update_source_frame(frame)?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn given_insets_pending(&self) -> bool {
        self.fields.lock().as_ref()
            .expect("original WindowState field initializers").given_insets_pending
    }

    pub(in crate::window_manager) fn is_closing_ime_target(&self) -> Result<bool, CallbackFailure> {
        if self.is_animating_exit() { return Ok(true); }
        let Some(activity) = self.activity_record()? else { return Ok(false); };
        Ok(activity.is_in_transition_for_input_sink()? && !activity.is_visible_requested()
            || activity.will_close_or_enter_pip())
    }

    pub(in crate::window_manager) fn is_ime_layering_child_of(&self, parent: &WindowState) -> bool {
        self.parent_window().is_some_and(|window| std::ptr::eq(window.as_ref(), parent))
            && self.sub_layer() > parent.sub_layer()
    }

    /// Original WMS setInsetsWindow's writes to this same WindowState. Nullable
    /// arguments throw only at their original dereference, after earlier writes.
    pub(in crate::window_manager) fn apply_given_insets(&self, content: Option<Rect>, visible: Option<Rect>,
        region: Option<&Arc<Mutex<Region>>>, mode: i32) -> Result<(), CallbackFailure> {
        self.fields.lock().as_mut()
            .expect("original WindowState field initializers").given_insets_pending = false;
        let content = content.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.fields.lock().as_mut()
            .expect("original WindowState field initializers").given_content_insets = content;
        let visible = visible.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.fields.lock().as_mut()
            .expect("original WindowState field initializers").given_visible_insets = visible;
        {
            let region = region.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            self.fields.lock().as_mut()
                .expect("original WindowState field initializers").given_touchable_region.set(&region);
        }
        self.fields.lock().as_mut()
            .expect("original WindowState field initializers").touchable_insets = mode;
        let scale = f32::from_bits(self.global_scale.load(Ordering::Relaxed));
        if scale != 1.0 {
            let mut fields = self.fields.lock();
            let fields = fields.as_mut().expect("original WindowState field initializers");
            fields.given_content_insets.scale(scale);
            fields.given_visible_insets.scale(scale);
            fields.given_touchable_region.scale(scale);
        }
        Ok(())
    }

    fn transform_surface_insets_position(&self, insets: Rect) {
        let scale = f32::from_bits(self.global_scale.load(Ordering::Relaxed));
        let position = if scale == 1.0 || self.is_child_window.load(Ordering::Relaxed) {
            (insets.left, insets.top)
        } else {
            (((insets.left as f32) * f32::from_bits(self.global_scale.load(Ordering::Relaxed)) + 0.5) as i32,
                ((insets.top as f32) * f32::from_bits(self.global_scale.load(Ordering::Relaxed)) + 0.5) as i32)
        };
        self.fields.lock().as_mut()
            .expect("original WindowState field initializers").tmp_point = position;
    }

    /// Original getTransformationMatrix. The shared Matrix is caller scratch;
    /// position/insets and parent bounds are still read from this same window.
    pub(in crate::window_manager) fn transformation_matrix(&self, values: &mut [f32; 9], matrix: &mut Matrix)
        -> Result<(), CallbackFailure> {
        values[0] = f32::from_bits(self.global_scale.load(Ordering::Relaxed));
        values[3] = 0.0; values[1] = 0.0;
        values[4] = f32::from_bits(self.global_scale.load(Ordering::Relaxed));
        let insets = *self.attributes.surface_insets.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        self.transform_surface_insets_position(insets);
        let (mut x, mut y) = {
            let fields = self.fields.lock();
            let fields = fields.as_ref().expect("original WindowState field initializers");
            (fields.surface_position.0.wrapping_add(fields.tmp_point.0),
                fields.surface_position.1.wrapping_add(fields.tmp_point.1))
        };
        let parent = self.parent_for_ordering().as_ref().map(WindowParentLease::retain);
        if self.is_child_window() {
            let parent = self.parent_window().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let frame = parent.frame_for_policy();
            let insets = *parent.attributes.surface_insets.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            x = x.wrapping_add(frame.left.wrapping_sub(insets.left));
            y = y.wrapping_add(frame.top.wrapping_sub(insets.top));
        } else if let Some(parent) = parent {
            let bounds = parent.bounds()?;
            x = x.wrapping_add(bounds.left); y = y.wrapping_add(bounds.top);
        }
        values[2] = x as f32; values[5] = y as f32;
        values[6] = 0.0; values[7] = 0.0; values[8] = 1.0;
        matrix.set_values(values);
        Ok(())
    }

    pub(in crate::window_manager) fn get_keep_clear_areas(&self, matrix: &mut Matrix, values: &mut [f32; 9])
        -> Result<(Vec<native_framework::native_window_session_client::KeepClearRect>,
            Vec<native_framework::native_window_session_client::KeepClearRect>), CallbackFailure> {
        let mut transformed = |unrestricted: bool|
            -> Result<Vec<native_framework::native_window_session_client::KeepClearRect>, CallbackFailure> {
            self.transformation_matrix(values, matrix)?;
            let mut result = Vec::new();
            let mut index = 0;
            loop {
                let rectangle = {
                    let fields = self.fields.lock();
                    let fields = fields.as_ref().expect("original WindowState field initializers");
                    let list = if unrestricted {
                        fields.unrestricted_keep_clear_areas.as_slice()
                    } else {
                        fields.keep_clear_areas.as_slice()
                    };
                    if index >= list.len() { break; }
                    list[index].clone()
                }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let rectangle = *rectangle.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let mut mapped = native_framework::native_graphics_matrix_client::RectF {
                    left: rectangle.left as f32, top: rectangle.top as f32,
                    right: rectangle.right as f32, bottom: rectangle.bottom as f32,
                };
                matrix.map_rect(&mut mapped);
                // Original RectF.roundOut is Math.floor/ceil followed by the
                // Java narrowing float/double -> int conversion, including NaN.
                result.push(Arc::new(Mutex::new(Rect { left: (mapped.left as f64).floor() as i32,
                    top: (mapped.top as f64).floor() as i32,
                    right: (mapped.right as f64).ceil() as i32,
                    bottom: (mapped.bottom as f64).ceil() as i32 })));
                index += 1;
            }
            Ok(result)
        };
        let restricted = transformed(false)?;
        let unrestricted = transformed(true)?;
        Ok((restricted, unrestricted))
    }

    /// Original setter copies list membership, not the mutable Rect objects.
    /// A null incoming List clears the changed slot before addAll's NPE.
    pub(in crate::window_manager) fn set_system_gesture_exclusion(&self,
        rects: Option<&KeepClearRectList>)
        -> Result<bool, CallbackFailure> {
        let current = self.fields.lock()
            .as_ref().expect("original WindowState field initializers").exclusion_rects.clone();
        if current.equals(rects)? { return Ok(false); }
        let retired = std::mem::take(&mut self.fields.lock().as_mut()
            .expect("original WindowState field initializers").exclusion_rects);
        drop(retired);
        // Original clear precedes addAll(null)'s NPE. A failure leaves the same
        // owner list cleared; it neither rolls back nor dispatches the DC tail.
        let members = rects.ok_or_else(native_throwable_sdk::null_pointer_failure)?.elements();
        self.fields.lock().as_mut()
            .expect("original WindowState field initializers").exclusion_rects.append(members);
        Ok(true)
    }

    pub(in crate::window_manager) fn set_keep_clear_areas(&self,
        restricted: Option<&KeepClearRectList>,
        unrestricted: Option<&KeepClearRectList>)
        -> Result<bool, CallbackFailure> {
        let restricted_members = self.fields.lock()
            .as_ref().expect("original WindowState field initializers").keep_clear_areas.clone();
        let new_restricted = !restricted_members.equals(restricted)?;
        drop(restricted_members);
        let unrestricted_members = self.fields.lock()
            .as_ref().expect("original WindowState field initializers").unrestricted_keep_clear_areas.clone();
        let new_unrestricted = !unrestricted_members.equals(unrestricted)?;
        drop(unrestricted_members);
        if !new_restricted && !new_unrestricted { return Ok(false); }
        if new_restricted {
            let retired = std::mem::take(&mut self.fields.lock()
                .as_mut().expect("original WindowState field initializers").keep_clear_areas);
            drop(retired);
            let restricted = restricted.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let members = restricted.elements();
            self.fields.lock()
                .as_mut().expect("original WindowState field initializers").keep_clear_areas.append(members);
        }
        if new_unrestricted {
            let retired = std::mem::take(&mut self.fields.lock()
                .as_mut().expect("original WindowState field initializers").unrestricted_keep_clear_areas);
            drop(retired);
            let unrestricted = unrestricted.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let members = unrestricted.elements();
            self.fields.lock()
                .as_mut().expect("original WindowState field initializers").unrestricted_keep_clear_areas.append(members);
        }
        Ok(true)
    }

    /// Mutates the original output Point at each Java assignment, so a failed
    /// parent/bounds lookup does not erase coordinates already committed.
    fn transform_frame_to_surface_position(&self, left: i32, top: i32)
        -> Result<(), CallbackFailure> {
        self.fields.lock().as_mut()
            .expect("original WindowState field initializers").surface_position = (left, top);
        let parent = self.parent_for_ordering().as_ref().map(WindowParentLease::retain);
        if self.is_child_window.load(Ordering::Relaxed) {
            let parent_window = self.parent_window().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .reference();
            let frame = parent_window.fields.lock()
                .as_ref().expect("original WindowState field initializers").window_frames.frame;
            {
                let mut state = self.fields.lock();
                let state = state.as_mut().expect("original WindowState field initializers");
                state.surface_position.0 = state.surface_position.0.wrapping_sub(frame.left);
                state.surface_position.1 = state.surface_position.1.wrapping_sub(frame.top);
            }
            if f32::from_bits(self.inv_global_scale.load(Ordering::Relaxed)) != 1.0 {
                let mut state = self.fields.lock();
                let state = state.as_mut().expect("original WindowState field initializers");
                state.surface_position.0 = ((state.surface_position.0 as f32)
                    * f32::from_bits(self.inv_global_scale.load(Ordering::Relaxed)) + 0.5) as i32;
                state.surface_position.1 = ((state.surface_position.1 as f32)
                    * f32::from_bits(self.inv_global_scale.load(Ordering::Relaxed)) + 0.5) as i32;
            }
            let insets = *parent_window.attributes.surface_insets.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            self.transform_surface_insets_position(insets);
            let mut state = self.fields.lock();
            let state = state.as_mut().expect("original WindowState field initializers");
            state.surface_position.0 = state.surface_position.0.wrapping_add(state.tmp_point.0);
            state.surface_position.1 = state.surface_position.1.wrapping_add(state.tmp_point.1);
        } else if let Some(parent) = &parent {
            let starting = self.fields.lock()
                .as_ref().expect("original WindowState field initializers").starting_data.clone();
            let associated = starting.as_ref().and_then(|data| data.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).associated_task.clone());
            let bounds = if associated.is_some() {
                // The original expression rereads mStartingData after the predicate.
                let starting = self.fields.lock()
                    .as_ref().expect("original WindowState field initializers").starting_data.clone()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let task = starting.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .associated_task.as_ref().and_then(Weak::upgrade)
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                task.window_configuration_for_ordering()?.bounds
            } else { parent.bounds()? };
            let mut state = self.fields.lock();
            let state = state.as_mut().expect("original WindowState field initializers");
            state.surface_position.0 = state.surface_position.0.wrapping_sub(bounds.left);
            state.surface_position.1 = state.surface_position.1.wrapping_sub(bounds.top);
        }
        let insets = *self.attributes.surface_insets.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.transform_surface_insets_position(insets);
        let mut state = self.fields.lock();
        let state = state.as_mut().expect("original WindowState field initializers");
        state.surface_position.0 = state.surface_position.0.wrapping_sub(state.tmp_point.0);
        state.surface_position.1 = state.surface_position.1.wrapping_sub(state.tmp_point.1)
            .wrapping_add(state.surface_translation_y);
        Ok(())
    }

    pub(in crate::window_manager) fn is_gone_for_layout(&self) -> Result<bool, CallbackFailure> {
        let activity = self.activity_record()?;
        if self.view_visibility.load(Ordering::Relaxed) == 8 { return Ok(true); }
        if !self.fields.lock()
            .as_ref().expect("original WindowState field initializers").relayout_called {
            return Ok(true);
        }
        if activity.is_none() && !(self.would_be_visible_if_policy_ignored() && self.visible_by_policy()) {
            return Ok(true);
        }
        if activity.as_ref().map_or(false, |activity| !activity.is_visible_requested()) { return Ok(true); }
        if let Some(parent) = self.parent_window() {
            if parent.reference().is_gone_for_layout()? { return Ok(true); }
        }
        if self.is_animating_exit() && !self.is_animating(1 | 2, 1 | 8)? { return Ok(true); }
        Ok(self.fields.lock()
            .as_ref().expect("original WindowState field initializers").destroying)
    }

    pub(in crate::window_manager) fn orientation_changing(&self) -> Result<bool, CallbackFailure> {
        if self.with_container(|container| container.transition_controller())
            .is_shell_transitions_enabled() { return Ok(false); }
        let explicitly_changing = self.fields.lock().as_ref()
            .expect("original WindowState field initializers").orientation_changing;
        let changing = explicitly_changing || (self.is_visible()
            && self.configuration_for_window()?.orientation != self.fields.lock().as_ref()
                .expect("original WindowState field initializers")
                .last_reported_configuration.merged_configuration().orientation);
        if !changing { return Ok(false); }
        let fields = self.fields.lock();
        let fields = fields.as_ref().expect("original WindowState field initializers");
        Ok(!fields.seamlessly_rotated && !fields.orientation_change_timed_out)
    }

    pub(in crate::window_manager) fn set_orientation_changing(&self, changing: bool)
        -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock();
            let fields = fields.as_mut().expect("original WindowState field initializers");
            fields.orientation_change_timed_out = false;
            if fields.orientation_changing == changing { return Ok(()); }
            fields.orientation_changing = changing;
            if changing { fields.last_freeze_duration = 0; }
        }
        if changing {
            let root = self.service_for_surface()?.root_for_animator()
                .map_err(crate::window_manager::display_area::ordering_failure)?;
            if root.orientation_change_complete_for_animator()
                && self.cached_display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .should_sync_rotation_change(self)? {
                root.mark_orientation_change_incomplete_for_window();
            }
        } else {
            let token = self.token.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            self.cached_display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .finish_async_rotation_for_token(&token)?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn orientation_change_timed_out(&self) {
        self.fields.lock().as_mut()
            .expect("original WindowState field initializers").orientation_change_timed_out = true;
    }

    pub(in crate::window_manager) fn set_last_freeze_duration(&self, duration: i32) {
        self.fields.lock().as_mut()
            .expect("original WindowState field initializers").last_freeze_duration = duration;
    }

    pub(in crate::window_manager) fn fill_client_window_frames_and_configuration(&self,
        output: &Arc<Mutex<native_framework::native_client_window_frames::ClientWindowFrames>>,
        configuration: &Arc<MergedConfiguration>, use_latest_config: bool, relayout_visible: bool)
        -> Result<(), CallbackFailure> {
        self.fill_client_window_frames_and_configuration_output(WindowFramesOutput::Shared(output),
            configuration, use_latest_config, relayout_visible)
    }

    pub(in crate::window_manager) fn fill_relayout_window_frames_and_configuration(&self,
        output: &mut native_framework::native_client_window_frames::ClientWindowFrames,
        configuration: &MergedConfiguration, use_latest_config: bool, relayout_visible: bool)
        -> Result<(), CallbackFailure> {
        self.fill_client_window_frames_and_configuration_output(WindowFramesOutput::Direct(output),
            configuration, use_latest_config, relayout_visible)
    }

    fn fill_client_window_frames_and_configuration_output(&self, mut output: WindowFramesOutput<'_>,
        configuration: &MergedConfiguration, use_latest_config: bool, relayout_visible: bool)
        -> Result<(), CallbackFailure> {
        {
            let frame = self.fields.lock()
                .as_ref().expect("original WindowState field initializers").window_frames.compat_frame;
            output.with_fields(|output| output.frame = frame);
        }
        {
            let frame = self.fields.lock()
                .as_ref().expect("original WindowState field initializers").window_frames.display_frame;
            let scale = f32::from_bits(self.inv_global_scale.load(Ordering::Relaxed));
            output.with_fields(|output| {
                output.display_frame = frame;
                if scale != 1.0 { output.display_frame.scale(scale); }
            });
        }
        if self.layout_attached.load(Ordering::Relaxed) {
            // The allocation of the original nullable output rectangle precedes
            // the live parent dereference, so a failing parent leaves it allocated.
            output.with_fields(|output| { output.attached_frame.get_or_insert_with(Rect::default); });
            let parent = self.parent_window().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let frame = parent.fields.lock()
                .as_ref().expect("original WindowState field initializers").window_frames.frame;
            let scale = f32::from_bits(self.inv_global_scale.load(Ordering::Relaxed));
            output.with_fields(|output| {
                let attached = output.attached_frame.as_mut().expect("original output rectangle assigned");
                *attached = frame;
                if scale != 1.0 { attached.scale(scale); }
            });
        }
        let scale = self.compat_scale_for_client()?;
        output.with_fields(|output| output.compat_scale = scale);
        let activity = self.activity_record()?;
        let last = self.fields.lock()
            .as_ref().expect("original WindowState field initializers").last_reported_configuration.clone();
        if use_latest_config || (relayout_visible && activity.as_ref().map_or(true, |activity| activity.is_visible_requested())) {
            let pid = self.parent_window().as_ref().map_or(self.session.pid, |parent| parent.session.pid);
            let global = self.service_for_surface()?.activity_task_manager_for_display_window_settings()
                .map_err(CallbackFailure::new)?.global_configuration_for_window_pid(pid)?;
            let override_configuration = self.with_container(|container| container.merged_override_configuration().clone());
            configuration.set_configuration_owned(&global, &override_configuration, true)?;
            if !std::ptr::eq(configuration, last.as_ref()) { last.set_to_owned(configuration, true)?; }
        } else {
            configuration.set_to_owned(&last, true)?;
        }
        self.fields.lock().as_mut()
            .expect("original WindowState field initializers").last_config_reported_to_client = true;
        Ok(())
    }

    pub(in crate::window_manager) fn should_sync_with_buffers(&self) -> Result<bool, CallbackFailure> {
        if !self.draw_handlers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty() {
            return Ok(true);
        }
        Ok(self.sync_method()? == METHOD_BLAST)
    }

    pub(in crate::window_manager) fn report_resized(&self) -> Result<(), CallbackFailure> {
        if self.in_relaunching_activity()? { return Ok(()); }
        let token = self.token.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if self.should_check_token_visible_requested(&token) && !token.is_visible_requested() { return Ok(()); }
        const TRACE_TAG: u64 = 1 << 5;
        if native_framework::native_trace_client::is_tag_enabled(TRACE_TAG) {
            let mut trace_name: Vec<u16> = "wm.reportResized_".to_utf16_vec();
            match self.window_tag() {
                Some(title) => trace_name.extend_from_slice(&title),
                None => trace_name.extend("null".encode_utf16()),
            }
            native_framework::native_trace_client::trace_begin_enabled_utf16(TRACE_TAG, Some(&trace_name));
        }
        let draw_pending = self.window_animator()?.draw_state() == 1;
        let (frames, merged) = {
            let mut fields = self.fields.lock();
            let fields = fields.as_mut().expect("original WindowState field initializers");
            fields.drag_resizing_change_reported = true;
            fields.window_frames.clear_report_resize_hints();
            fields.window_frames.last_frame = fields.window_frames.frame;
            fields.window_frames.last_rel_frame = fields.window_frames.rel_frame;
            (fields.client_window_frames.clone(), fields.last_reported_configuration.clone())
        };
        let previous_rotation = merged.merged_configuration().window.rotation;
        self.fill_client_window_frames_and_configuration(&frames, &merged, true, false)?;
        let sync_redraw = self.should_send_redraw_for_sync()?;
        let sync_with_buffers = sync_redraw && self.should_sync_with_buffers()?;
        let report_draw = sync_redraw || draw_pending;
        let drag_changed = self.is_drag_resize_changed()?;
        let force_relayout = sync_with_buffers || drag_changed;
        let display = self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let always_consume_bars = display.display_policy_for_window_add()?.are_system_bars_forced_consumed();
        let display_id = display.display_id_for_root();
        if drag_changed {
            let resizing = self.compute_drag_resizing()?;
            self.fields.lock().as_mut()
                .expect("original WindowState field initializers").drag_resizing = resizing;
        }
        let drag_resizing = self.fields.lock()
            .as_ref().expect("original WindowState field initializers").drag_resizing;
        self.fields.lock().as_mut()
            .expect("original WindowState field initializers").redraw_for_sync_reported = true;
        let client = native_framework::native_window_session_client::WindowClient::from_binder(self.client.clone())
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        // The original try begins at the IWindow call, after all preceding
        // partial field commits. Runtime failures do not execute traceEnd.
        let result = (|| -> Result<(), CallbackFailure> {
            let state = self.compat_insets_state()?;
            let sync_sequence = if sync_with_buffers { self.sync_sequence() } else { -1 };
            client.resized_status(native_framework::native_window_session_client::WindowResizeRequest {
                frames: Some(frames), report_draw, merged: Some(merged.clone()), state: Some(state),
                force_layout: force_relayout, always_consume_system_bars: always_consume_bars,
                display_id, sync_seq_id: sync_sequence, drag_resizing,
            })
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
            if draw_pending && previous_rotation >= 0
                && previous_rotation != merged.merged_configuration().window.rotation {
                self.fields.lock().as_mut()
                    .expect("original WindowState field initializers").orientation_change_redraw_request_time =
                    native_framework::native_system_clock_client::elapsed_realtime();
            }
            self.notify_accessibility_window_geometry()?;
            Ok(())
        })();
        match result {
            Ok(()) => {},
            Err(failure) => {
                if !native_framework::native_binder_death::is_remote_callback_failure(&failure) {
                    return Err(failure);
                }
                self.set_orientation_changing(false)?;
                self.set_last_freeze_duration(native_framework::native_system_clock_client::elapsed_realtime()
                    .wrapping_sub(self.service_for_surface()?.display_freeze_time_for_window()) as i32);
                let mut message: Vec<u16> = "Failed to report 'resized' to ".to_utf16_vec();
                message.extend(self.diagnostic_string());
                message.extend(" due to ".encode_utf16());
                message.extend(native_throwable_sdk::callback_failure_to_string(&failure)?);
                native_framework::native_log_output::record_utf16(native_framework::native_log_output::SYSTEM,
                    5, crate::window_manager::WINDOW_MANAGER_LOG_TAG, &message);
            },
        }
        native_framework::native_trace_client::trace_end(TRACE_TAG);
        Ok(())
    }

    pub(in crate::window_manager) fn destroy_surface_unchecked(&self) -> Result<(), CallbackFailure> {
        let owner = self.fields.lock()
            .as_ref().expect("original WindowState field initializers").tmp_transaction.clone();
        let mut transaction = PendingTransactionLease::new(owner).map_err(crate::window_manager::display_area::ordering_failure)?;
        self.window_animator()?.destroy_surface_locked(transaction.transaction())?;
        transaction.transaction().apply();
        drop(transaction);
        self.fields.lock().as_mut()
            .expect("original WindowState field initializers").animating_exit = false;
        if self.use_blast_sync() {
            self.finish_drawing(None, i32::MAX)?;
            self.service_for_surface()?.remove_window_blast_sync_timeout(self)?;
        }
        Ok(())
    }
    pub(in crate::window_manager) fn set_destroying(&self, value: bool) {
        self.fields.lock().as_mut()
            .expect("original WindowState field initializers").destroying = value;
    }
    pub(in crate::window_manager) fn is_app_freezing(&self) -> bool {
        self.fields.lock().as_ref()
            .expect("original WindowState field initializers").app_freezing
    }

    pub(in crate::window_manager) fn is_drag_resize_changed(&self) -> Result<bool, CallbackFailure> {
        let previous = self.fields.lock()
            .as_ref().expect("original WindowState field initializers").drag_resizing;
        Ok(previous != self.compute_drag_resizing()?)
    }

    fn compute_drag_resizing(&self) -> Result<bool, CallbackFailure> {
        let Some(token) = self.activity_record()? else { return Ok(false); };
        let Some(task) = token.task_for_info().map_err(crate::window_manager::display_area::ordering_failure)?
            else { return Ok(false); };
        if self.configuration_for_window()?.window.windowing_mode != 5
            && !task.root_task_for_launch_ticks().map_err(crate::window_manager::display_area::ordering_failure)?
                .created_by_organizer()? { return Ok(false); }
        if task.activity_type_for_launch() == 2 { return Ok(false); }
        if self.attributes.width.load(Ordering::Relaxed) != -1
            || self.attributes.height.load(Ordering::Relaxed) != -1 { return Ok(false); }
        task.is_drag_resizing()
    }

    pub(in crate::window_manager) fn is_on_screen(&self) -> Result<bool, CallbackFailure> {
        if !self.has_surface() || self.fields.lock().as_ref()
            .expect("original WindowState field initializers").destroying
            || !self.visible_by_policy() { return Ok(false); }
        let token = self.token.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if let Some(activity) = token.as_activity_record() {
            return Ok((!self.is_parent_window_hidden() && activity.is_visible())
                || self.is_animation_running_self_or_parent()?);
        }
        if token.as_non_activity().map_or(false, |token| token.is_wallpaper_token()) {
            return Ok(!self.is_parent_window_hidden() && token.is_visible());
        }
        Ok(!self.is_parent_window_hidden() || self.is_animating(1 | 2, -1)?)
    }

    fn can_play_move_animation(&self) -> Result<bool, CallbackFailure> {
        let activity = self.activity_record()?;
        let task = activity.as_ref().map(|activity| activity.task_for_info())
            .transpose().map_err(crate::window_manager::display_area::ordering_failure)?.flatten();
        let has_movement_animation = if task.is_none() {
            self.configuration_for_window()?.window.windowing_mode != 2
        } else {
            activity.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .task_for_info().map_err(crate::window_manager::display_area::ordering_failure)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .window_configuration_for_ordering()?
                .windowing_mode != 2
        };
        if !self.token.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .ok_to_animate_for_window()? { return Ok(false); }
        if self.attributes.private_flags.load(Ordering::Relaxed) & 0x40 != 0 { return Ok(false); }
        if self.fields.lock()
            .as_ref().expect("original WindowState field initializers").drag_resizing {
            return Ok(false);
        }
        if !has_movement_animation { return Ok(false); }
        let animator = self.animator.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if animator.last_hidden() { return Ok(false); }
        Ok(!self.fields.lock()
            .as_ref().expect("original WindowState field initializers").seamlessly_rotated)
    }

    fn has_moved(&self) -> Result<bool, CallbackFailure> {
        {
            let fields = self.fields.lock();
            let fields = fields.as_ref().expect("original WindowState field initializers");
            if !fields.has_surface
                || !(fields.window_frames.has_content_changed() || fields.moved_by_resize)
                || fields.animating_exit
                || (fields.window_frames.rel_frame.top == fields.window_frames.last_rel_frame.top
                    && fields.window_frames.rel_frame.left == fields.window_frames.last_rel_frame.left) {
                return Ok(false);
            }
        }
        if self.is_child_window() && self.parent_window_for_layout()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.has_moved()? { return Ok(false); }
        Ok(!self.with_container(|container| container.transition_controller()).is_collecting())
    }

    pub(in crate::window_manager) fn handle_window_moved_if_needed(&self) -> Result<(), CallbackFailure> {
        if !self.has_moved()? { return Ok(()); }
        let (left, top) = {
            let fields = self.fields.lock();
            let frame = fields.as_ref().expect("original WindowState field initializers").window_frames.frame;
            (frame.left, frame.top)
        };
        if self.can_play_move_animation()? {
            self.start_move_animation(left, top)?;
        }
        self.notify_accessibility_window_geometry()?;
        let client = native_framework::native_window_session_client::WindowClient::from_binder(self.client.clone())
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        if let Err(status) = client.moved_status(left, top) {
            let remote = native_framework::native_binder_death::is_remote_aidl_exception_status(&status);
            let failure = native_framework::native_binder_death::failure::status_to_callback_failure(status);
            if !remote { return Err(failure); }
        }
        self.fields.lock().as_mut()
            .expect("original WindowState field initializers").moved_by_resize = false;
        Ok(())
    }

    pub(in crate::window_manager) fn should_send_redraw_for_sync(&self) -> Result<bool, CallbackFailure> {
        let (reported, in_relayout, sequence) = {
            let fields = self.fields.lock();
            let fields = fields.as_ref().expect("original WindowState field initializers");
            (fields.redraw_for_sync_reported, fields.in_relayout, fields.prepare_sync_seq_id)
        };
        if reported { return Ok(false); }
        if in_relayout && (sequence > 0 || (self.view_visibility.load(Ordering::Relaxed) == 0
            && self.window_animator()?.draw_state() == 1)) { return Ok(false); }
        Ok(self.with_container(|container| container.sync_state()) != 0
            || !self.draw_handlers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty())
    }

    pub(in crate::window_manager) fn update_resizing_window_if_needed(&self) -> Result<(), CallbackFailure> {
        let insets_changed = self.fields.lock()
            .as_ref().expect("original WindowState field initializers").window_frames.has_insets_changed();
        if (!self.has_surface()
            || self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.layout_sequence_for_window()
                != self.fields.lock().as_ref()
                    .expect("original WindowState field initializers").layout_seq
            || self.is_gone_for_layout()?) && !insets_changed { return Ok(()); }
        let animator = self.window_animator()?;
        let (frame_insets_changed, config_changed) = {
            let mut fields = self.fields.lock();
            let fields = fields.as_mut().expect("original WindowState field initializers");
            (fields.window_frames.set_report_resize_hints(),
                !fields.in_relayout && !fields.last_config_reported_to_client)
        };
        let attached_frame_changed = if self.layout_attached() {
            let parent = self.parent_window_for_layout()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let fields = parent.fields.lock();
            let fields = fields.as_ref().expect("original parent WindowState field initializers");
            fields.window_frames.frame != fields.window_frames.last_frame
        } else { false };
        if frame_insets_changed || config_changed || insets_changed
            || self.should_send_redraw_for_sync()? || attached_frame_changed {
            let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if insets_changed {
                self.fields.lock().as_mut()
                    .expect("original WindowState field initializers").window_frames.set_insets_changed(false);
                service.decrement_windows_insets_changed_for_resize();
            }
            self.fields.lock().as_mut()
                .expect("original WindowState field initializers").window_frames.on_resize_handled();
            service.make_window_freezing_screen_if_needed(self)?;
            if (config_changed || self.orientation_changing()?) && self.is_visible_requested() {
                animator.set_draw_pending_for_resize();
                if let Some(activity) = self.activity_record()? {
                    activity.clear_all_drawn();
                    if self.window_type() == 3 { activity.clear_starting_displayed_for_resize(); }
                }
            }
            let window = self.self_reference.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.reference();
            service.add_resizing_window(window);
        } else if self.orientation_changing()? && self.is_drawn() {
            self.set_orientation_changing(false)?;
            let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            self.set_last_freeze_duration(native_framework::native_system_clock_client::elapsed_realtime()
                .wrapping_sub(service.display_freeze_time_for_window()) as i32);
        }
        Ok(())
    }

    fn update_surface_position_non_organized(&self) -> Result<(), CallbackFailure> {
        // WindowState inherits isOrganized=false. getSyncTransaction is evaluated
        // before the update's null-surface/layout guards, as in WindowContainer.
        let owner = self.sync_transaction_for_window()?;
        let mut transaction = PendingTransactionLease::new(owner)
            .map_err(crate::window_manager::display_area::ordering_failure)?;
        self.update_surface_position(transaction.transaction())
    }

    fn update_surface_position(&self, transaction: &mut Transaction) -> Result<(), CallbackFailure> {
        if self.surface_control().is_none() { return Ok(()); }
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if (service.is_layout_deferred_for_window()? || self.is_gone_for_layout()?)
            && !self.fields.lock()
                .as_ref().expect("original WindowState field initializers").surface_placement_needed {
            return Ok(());
        }
        let frame = {
            let mut state = self.fields.lock();
            let state = state.as_mut().expect("original WindowState field initializers");
            state.surface_placement_needed = false;
            state.window_frames.frame
        };
        self.transform_frame_to_surface_position(frame.left, frame.top)?;
        {
            let mut state = self.fields.lock();
            let state = state.as_mut().expect("original WindowState field initializers");
            let offset = if state.wallpaper_scale != 1.0 {
                let bounds = state.window_frames.parent_frame;
                let matrix = state.wallpaper_offset_matrix.get_or_insert_with(Matrix::new);
                matrix.set_translate(state.x_offset as f32, state.y_offset as f32);
                matrix.post_scale(state.wallpaper_scale, state.wallpaper_scale,
                    bounds.left.wrapping_add(bounds.right) as f32 * 0.5,
                    bounds.top.wrapping_add(bounds.bottom) as f32 * 0.5);
                let mut values = [0.0; 9];
                matrix.get_values(&mut values);
                (round_float(values[2]), round_float(values[5]))
            } else { (state.x_offset, state.y_offset) };
            state.surface_position.0 = state.surface_position.0.wrapping_add(offset.0);
            state.surface_position.1 = state.surface_position.1.wrapping_add(offset.1);
        }
        if self.with_container(|container| container.layer_state().has_animator_leash()) { return Ok(()); }
        if self.fields.lock()
            .as_ref().expect("original WindowState field initializers").pending_seamless_rotate.is_some() {
            return Ok(());
        }
        let surface_size_changed = {
            let mut state = self.fields.lock();
            let state = state.as_mut().expect("original WindowState field initializers");
            if state.container.surface_position_state().0 == state.surface_position { return Ok(()); }
            let frame_size_changed = state.window_frames.is_frame_size_change_reported();
            let insets = *self.attributes.surface_insets.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let surface_insets_changed = state.last_surface_insets != insets;
            state.container.commit_surface_position(state.surface_position.0, state.surface_position.1);
            if surface_insets_changed { state.last_surface_insets = insets; }
            frame_size_changed || surface_insets_changed
        };
        let resized_without_move_animation = if surface_size_changed {
            let animator = self.animator.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            animator.get_shown()? && !self.can_play_move_animation()?
                && self.display()?.map(|display| display.ok_to_display_for_launch(false, false))
                    .transpose()?.unwrap_or(false)
                && self.with_container(|container| container.sync_state()) == 0
        } else { false };
        let letterboxed_and_relaunching = self.are_app_window_bounds_letterboxed()?
            && self.activity_record()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .relaunching_after_requested_orientation_changed_for_window()?;
        if resized_without_move_animation || letterboxed_and_relaunching {
            self.apply_surface_position_with_next_draw()?;
        } else { self.apply_surface_position(transaction)?; }
        Ok(())
    }

    fn apply_surface_position(&self, transaction: &mut Transaction) -> Result<(), CallbackFailure> {
        if let Some(surface) = self.surface_control() {
            if surface.is_valid()
                && !self.with_container(|container| container.layer_state().has_animator_leash()) {
                let position = self.fields.lock()
                    .as_ref().expect("original WindowState field initializers").surface_position;
                transaction.set_position(&surface, position.0 as f32, position.1 as f32)?;
            }
        }
        Ok(())
    }

    fn apply_surface_position_with_next_draw(&self) -> Result<(), CallbackFailure> {
        // The position consumer is owned by this WindowState. Its inward
        // reference stays weak while the timeout Message retains the window.
        let window = self.self_reference.clone();
        self.apply_with_next_draw(Arc::new(move |transaction| {
            window.upgrade().ok_or_else(|| crate::window_manager::display_area::ordering_failure(
                "WindowState draw consumer source retired"))?.apply_surface_position(transaction)
        }))
    }

    #[inline(never)]
    pub(in crate::window_manager) fn apply_with_next_draw(&self,
        consumer: Arc<dyn Fn(&mut Transaction) -> Result<(), CallbackFailure> + Send + Sync>,
    ) -> Result<(), CallbackFailure> {
        let sync_state = self.with_container(|container| container.sync_state());
        if sync_state != 0 {
            let mut message: Vec<u16> = format!("applyWithNextDraw with mSyncState={sync_state}, ").encode_utf16().collect();
            message.extend(self.diagnostic_string());
            if let Ok(callers) = native_framework::native_debug_callers::get_callers(8) {
                message.extend(", ".encode_utf16());
                message.extend(callers);
            }
            native_framework::native_log_output::record_utf16(native_framework::native_log_output::SYSTEM,
                5, crate::window_manager::WINDOW_MANAGER_LOG_TAG, &message);
        }
        let sequence = {
            let mut fields = self.fields.lock();
            let fields = fields.as_mut().expect("original WindowState field initializers");
            fields.sync_seq_id = fields.sync_seq_id.wrapping_add(1);
            fields.sync_seq_id
        };
        self.draw_handlers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(Arc::new(DrawHandler { seq_id: sequence, consumer }));
        self.fields.lock().as_mut()
            .expect("original WindowState field initializers").redraw_for_sync_reported = false;
        self.service_for_surface()?.schedule_window_blast_sync_timeout(self.outward_reference())
    }
    pub(in crate::window_manager) fn on_descendant_orientation_changed(&self,
        requesting: Option<&Arc<ActivityRecord>>) -> Result<bool, CallbackFailure> {
        // WindowState inherits WindowContainer's parent dispatch, not the DisplayArea
        // ignore-orientation policy and not a cached token/Display lookup.
        self.parent_for_ordering().map_or(Ok(false), |parent|
            parent.on_descendant_orientation_changed(requesting))
    }
    pub(in crate::window_manager) fn position_window_child(self: &Arc<Self>, child: Arc<dyn DisplayAreaObject>,
        position: i32, including_parents: bool) -> Result<(), CallbackFailure> {
        let (_, parent_position) = self.with_container(|container|
            container.position_child(&child, position))?;
        // Neither WindowState nor WindowToken overrides onChildPositionChanged.
        if including_parents {
            if let (Some(parent), Some(position)) = (self.parent_for_ordering(), parent_position) {
                parent.position_child(self.clone(), position, true)?;
            }
        }
        Ok(())
    }
    pub(in crate::window_manager) fn on_child_visible_requested_changed(&self, child: Option<&dyn DisplayAreaObject>)
        -> Result<(), CallbackFailure> {
        let visible = crate::window_manager::display_area::visibility_after_child_change(child, |read| {
            self.with_container(|container| read(container));
            Ok(())
        })?;
        if !self.with_container(|container| container.set_visible_requested(visible)) {
            return Ok(());
        }
        if let Some(parent) = self.parent_for_ordering() {
            parent.on_child_visible_requested_changed(Some(self))?;
        }
        let count = self.container_listeners.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).len();
        for index in (0..count).rev() {
            let listener = self.container_listeners.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            let visible = self.with_container(|container| container.visible_requested());
            listener.on_visible_requested_changed(visible)?;
        }
        Ok(())
    }
    pub(in crate::window_manager) fn display(&self) -> Result<Option<Arc<DisplayContent>>, CallbackFailure> {
        self.token.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .display()
    }
    /// Original inherited mDisplayContent field, distinct from WindowState's
    /// getDisplayContent override above. onContainerDisplayChanged is its sole
    /// display-change writer; raw-field readers may observe it between updates
    /// of the token and this child, including during removal.
    pub(in crate::window_manager) fn cached_display(&self) -> Result<Option<Arc<DisplayContent>>, CallbackFailure> {
        self.with_container(|container| container.display_content())
            .map_err(crate::window_manager::display_area::ordering_failure)
    }
    pub(in crate::window_manager) fn is_descendant_of_activity(&self, activity: &ActivityRecord) -> Result<bool, CallbackFailure> {
        match self.parent_for_ordering() {
            Some(AreaParent::ActivityRecord(parent)) => Ok(std::ptr::eq(parent.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.as_ref(), activity)),
            Some(AreaParent::WindowState(parent)) => parent.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.is_descendant_of_activity(activity),
            _ => Ok(false),
        }
    }
    pub(in crate::window_manager) fn input_channel_token(&self) -> Option<SpIBinder> {
        self.input_channel_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    /// Original serialized observer notification. The selected constructor
    /// has the genuine null mFocusCallbacks branch; a later nonnull list
    /// requires its actual WindowId/observer Binder protocol, never no-op.
    pub(in crate::window_manager) fn report_focus_changed_serialized(&self, _focused: bool)
        -> Result<(), CallbackFailure> {
        let callbacks = self.focus_callbacks.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if callbacks.is_some() {
            return Err(crate::window_manager::display_area::ordering_failure(
                "WindowState WindowId focus-observer protocol is not paired"));
        }
        Ok(())
    }
    pub(in crate::window_manager) fn removed_for_input(&self) -> bool {
        self.fields.lock().as_ref()
            .expect("original WindowState field initializers").removed
    }
    pub(in crate::window_manager) fn touchable_insets_for_input(&self) -> i32 {
        self.fields.lock().as_ref()
            .expect("original WindowState field initializers").touchable_insets
    }
    pub(in crate::window_manager) fn animator_for_input(&self) -> Result<Arc<WindowStateAnimator>, CallbackFailure> {
        self.animator.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(in crate::window_manager) fn can_receive_touch_input(&self) -> Result<bool, CallbackFailure> {
        let Some(activity) = self.activity_record()? else { return Ok(true); };
        if activity.task_for_info().map_err(crate::window_manager::display_area::ordering_failure)?.is_none() { return Ok(true); }
        let controller = self.with_container(|container| container.transition_controller());
        if controller.should_keep_focus(activity.as_ref())? { return Ok(true); }
        let task = activity.task_for_info().map_err(crate::window_manager::display_area::ordering_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(!task.root_task_for_launch_ticks().map_err(crate::window_manager::display_area::ordering_failure)?
            .should_ignore_input_for_window()? && activity.is_visible_requested())
    }
    pub(in crate::window_manager) fn touch_occlusion_mode(&self) -> Result<i32, CallbackFailure> {
        if matches!(self.window_type(), 2002 | 2003 | 2006 | 2007 | 2010 | 2038) { return Ok(1); }
        if self.is_animating(1 | 2, -1)? { return Ok(1); }
        if self.with_container(|container| container.transition_controller()).is_container_in_transition(self)? {
            return Ok(1);
        }
        Ok(0)
    }
    fn window_tag(&self) -> Option<Arc<[u16]>> {
        let title = self.attributes.title.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(title) = title.as_ref().filter(|title| !title.is_empty()) {
            return Some(title.clone());
        }
        drop(title);
        let package = self.attributes.package_name.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        package.clone()
    }
    pub(in crate::window_manager) fn key_interception_info(&self)
        -> Result<Arc<native_framework::native_key_interception_info::KeyInterceptionInfo>, CallbackFailure> {
        let current = self.key_interception_info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let needs_update = match current {
            None => true,
            Some(info) => info.layout_params_private_flags != self.attributes.private_flags.load(Ordering::Relaxed)
                || info.layout_params_type != self.window_type() || !match (&info.window_title, self.window_tag()) {
                    (Some(old), Some(current)) => Arc::ptr_eq(old, &current),
                    (None, None) => true,
                    _ => false,
                },
        };
        if needs_update {
            let kind = self.window_type();
            let private_flags = self.attributes.private_flags.load(Ordering::Relaxed);
            let title = self.window_tag().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let info = Arc::new(native_framework::native_key_interception_info::KeyInterceptionInfo::new(
                kind, private_flags, Some(title)));
            let retired = self.key_interception_info.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .replace(info);
            drop(retired);
        }
        Ok(self.key_interception_info.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("original getKeyInterceptionInfo assignment").clone())
    }

    fn adjust_input_region_for_freeform(&self, rect: &mut Rect) -> Result<(), CallbackFailure> {
        if self.windowing_mode_for_policy()? != 5 { return Ok(()); }
        let display = self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let density = display.display_metrics_for_input()?.density;
        let delta = (30.0 * density) as i32;
        rect.left = rect.left.wrapping_sub(delta); rect.top = rect.top.wrapping_sub(delta);
        rect.right = rect.right.wrapping_add(delta); rect.bottom = rect.bottom.wrapping_add(delta);
        Ok(())
    }
    fn crop_input_region_to_root_task(&self, region: &mut Region) -> Result<(), CallbackFailure> {
        let Some(activity) = self.activity_record()? else { return Ok(()); };
        let Some(task) = activity.task_for_info().map_err(crate::window_manager::display_area::ordering_failure)? else { return Ok(()); };
        if !task.crop_windows_to_root_task_bounds()? { return Ok(()); }
        let root = task.root_task_for_launch_ticks().map_err(crate::window_manager::display_area::ordering_failure)?;
        if root.created_by_organizer()? { return Ok(()); }
        let mut bounds = root.dim_bounds_for_input()?;
        self.adjust_input_region_for_freeform(&mut bounds)?;
        self.fields.lock().as_mut()
            .expect("original WindowState field initializers").tmp_rect = bounds;
        region.op_rect(bounds.left, bounds.top, bounds.right, bounds.bottom, 1);
        Ok(())
    }
    fn subtract_input_exclude_region(&self, region: &mut Region) {
        let mut fields = self.fields.lock();
        let fields = fields.as_mut().expect("original WindowState field initializers");
        if fields.tap_exclude_region.is_empty() { return; }
        let mut excluded = Region::new();
        let frame = fields.window_frames.frame;
        fields.tmp_rect = frame;
        fields.tmp_rect.offset_to(0, 0);
        excluded.set(&fields.tap_exclude_region);
        excluded.op_rect(fields.tmp_rect.left, fields.tmp_rect.top, fields.tmp_rect.right, fields.tmp_rect.bottom, 1);
        excluded.translate(frame.left, frame.top);
        if !excluded.is_empty() { region.op_region(&excluded, 0); }
    }
    pub(in crate::window_manager) fn surface_touchable_region(&self, region: &mut Region) -> Result<(), CallbackFailure> {
        let modal = self.attributes.flags.load(Ordering::Relaxed) & (8 | 0x20) == 0;
        if modal {
            if let Some(activity) = self.activity_record()? {
                let mut bounds = activity.letterbox_inner_bounds_for_input()?;
                if bounds.is_empty() {
                    let fixed = activity.fixed_rotation_transform_state()?.and_then(|fixed| {
                        let fixed = fixed.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                        if fixed.is_transforming { Some(fixed.rotated_override_configuration.window.bounds) } else { None }
                    });
                    if let Some(fixed) = fixed { bounds = fixed; }
                    else if let Some(task) = activity.task_for_info().map_err(crate::window_manager::display_area::ordering_failure)? {
                        // The selected original parent TaskFragment is represented by
                        // that same Task; getDimBounds remains with its original owner.
                        bounds = task.dim_bounds_for_input()?;
                    }
                }
                self.adjust_input_region_for_freeform(&mut bounds)?;
                self.fields.lock().as_mut()
                    .expect("original WindowState field initializers").tmp_rect = bounds;
                region.set_rect(bounds.left, bounds.top, bounds.right, bounds.bottom);
                self.crop_input_region_to_root_task(region)?;
            } else {
                // Original system-window modal region is deliberately larger
                // than the display; moving this window must not uncover it.
                let bounds = self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .configuration_pair_for_child().map_err(crate::window_manager::display_area::ordering_failure)?.0.window.bounds;
                self.fields.lock().as_mut()
                    .expect("original WindowState field initializers").tmp_rect = bounds;
                let width = bounds.width();
                let height = bounds.height();
                region.set_rect(width.wrapping_neg(), height.wrapping_neg(),
                    width.wrapping_add(width), height.wrapping_add(height));
            }
            self.subtract_input_exclude_region(region);
        } else {
            let fields = self.fields.lock();
            let fields = fields.as_ref().expect("original WindowState field initializers");
            let frame = fields.window_frames.frame;
            match fields.touchable_insets {
                1 | 2 => {
                    let insets = if fields.touchable_insets == 1 { fields.given_content_insets } else { fields.given_visible_insets };
                    region.set_rect(frame.left.wrapping_add(insets.left), frame.top.wrapping_add(insets.top),
                        frame.right.wrapping_sub(insets.right), frame.bottom.wrapping_sub(insets.bottom));
                },
                3 => { region.set(&fields.given_touchable_region); region.translate(frame.left, frame.top); },
                _ => { region.set_rect(frame.left, frame.top, frame.right, frame.bottom); },
            }
            // This block ends its private field guard before owner reads below.
        }
        if !modal { self.crop_input_region_to_root_task(region)?; self.subtract_input_exclude_region(region); }
        let frame = self.frame_for_policy();
        if frame.left != 0 || frame.top != 0 { region.translate(frame.left.wrapping_neg(), frame.top.wrapping_neg()); }
        if modal && self.touchable_insets_for_input() == 3 {
            let mut fields = self.fields.lock();
            let fields = fields.as_mut().expect("original WindowState field initializers");
            let exclusion = fields.touch_exclusion_scratch.get_or_insert_with(Region::new);
            exclusion.set_rect(0, 0, frame.right, frame.bottom);
            exclusion.op_region(&fields.given_touchable_region, 0);
            region.op_region(exclusion, 0);
        }
        let inverse_scale = f32::from_bits(self.inv_global_scale.load(Ordering::Relaxed));
        if inverse_scale != 1.0 { region.scale(inverse_scale); }
        Ok(())
    }
    /// Original getTouchableRegion, independent of touch modality.
    pub(in crate::window_manager) fn touchable_region(&self, region: &mut Region) -> Result<(), CallbackFailure> {
        {
            let fields = self.fields.lock();
            let fields = fields.as_ref().expect("original WindowState field initializers");
            let frame = fields.window_frames.frame;
            match fields.touchable_insets {
                1 | 2 => {
                    let insets = if fields.touchable_insets == 1 { fields.given_content_insets }
                        else { fields.given_visible_insets };
                    region.set_rect(frame.left.wrapping_add(insets.left), frame.top.wrapping_add(insets.top),
                        frame.right.wrapping_sub(insets.right), frame.bottom.wrapping_sub(insets.bottom));
                }
                3 => {
                    region.set(&fields.given_touchable_region);
                    if frame.left != 0 || frame.top != 0 { region.translate(frame.left, frame.top); }
                }
                _ => { region.set_rect(frame.left, frame.top, frame.right, frame.bottom); }
            }
        }
        self.crop_input_region_to_root_task(region)?;
        self.subtract_input_exclude_region(region);
        Ok(())
    }
    pub(in crate::window_manager) fn tap_exclude_region(&self, region: &mut Region) {
        let mut fields = self.fields.lock();
        let fields = fields.as_mut().expect("original WindowState field initializers");
        fields.tmp_rect = fields.window_frames.frame;
        fields.tmp_rect.offset_to(0, 0);
        region.set(&fields.tap_exclude_region);
        region.op_rect(fields.tmp_rect.left, fields.tmp_rect.top, fields.tmp_rect.right, fields.tmp_rect.bottom, 1);
        region.translate(fields.window_frames.frame.left, fields.window_frames.frame.top);
    }
    pub(in crate::window_manager) fn has_death_recipient(&self) -> bool {
        self.death_recipient.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
    }
    /// Original isAlive uses this window's IWindow Binder, not Session or process PID.
    pub(in crate::window_manager) fn is_alive(&self) -> bool { self.client.is_binder_alive() }
    pub(in crate::window_manager) fn is_wallpaper(&self) -> bool { self.is_wallpaper.load(Ordering::Relaxed) }
    pub(in crate::window_manager) fn is_im_window(&self) -> bool { self.is_im_window.load(Ordering::Relaxed) }
    pub(in crate::window_manager) fn is_child_window(&self) -> bool { self.is_child_window.load(Ordering::Relaxed) }
    pub(in crate::window_manager) fn force_seamlessly_rotate(&self) -> bool { self.force_seamlessly_rotate }
    pub(in crate::window_manager) fn seamlessly_rotated(&self) -> bool {
        self.fields.lock().as_ref()
            .expect("original WindowState field initializers").seamlessly_rotated
    }
    pub(in crate::window_manager) fn set_seamlessly_rotated(&self, value: bool) {
        self.fields.lock().as_mut()
            .expect("original WindowState field initializers").seamlessly_rotated = value;
    }
    /// WindowState's InsetsControlTarget read of the same requested-types field.
    pub(in crate::window_manager) fn is_requested_visible(&self, types: i32) -> bool {
        self.requested_visible_types.load(Ordering::Relaxed) & types != 0
    }
    pub(in crate::window_manager) fn requested_visible_types(&self) -> i32 {
        self.requested_visible_types.load(Ordering::Relaxed)
    }
    pub(in crate::window_manager) fn disable_flags(&self) -> i32 { self.disable_flags.load(Ordering::Relaxed) }
    pub(in crate::window_manager) fn set_disable_flags(&self, flags: i32) { self.disable_flags.store(flags, Ordering::Relaxed); }
    pub(in crate::window_manager) fn frame_for_policy(&self) -> Rect {
        self.fields.lock().as_ref()
            .expect("original WindowState field initializers").window_frames.frame
    }
    pub(in crate::window_manager) fn parent_frame_for_ime_snapshot(&self) -> Rect {
        let mut fields = self.fields.lock();
        let frame = &mut fields.as_mut().expect("original WindowState field initializers")
            .window_frames.parent_frame;
        frame.offset_to(0, 0);
        *frame
    }
    pub(in crate::window_manager) fn ime_snapshot_transit_flags(&self) -> i32 {
        self.fields.lock().as_ref().expect("original WindowState field initializers")
            .container.app_animation_transit().1
    }
    pub(in crate::window_manager) fn flags_for_snapshot(&self) -> (i32, i32, i32) {
        (self.attributes.flags.load(Ordering::Relaxed),
            self.attributes.private_flags.load(Ordering::Relaxed),
            self.attributes.insets_flags.appearance.load(Ordering::Relaxed))
    }

    pub(in crate::window_manager) fn contains_touchable_point(&self, x: i32, y: i32) -> Result<bool, CallbackFailure> {
        let flags = self.attributes.flags.load(Ordering::Relaxed);
        if flags & 0x10 != 0 || !self.is_visible() || !self.visible_bounds()?.contains_point(x, y) {
            return Ok(false);
        }
        let mut region = Region::new();
        self.touchable_region(&mut region)?;
        Ok(region.contains(x, y) || flags & (0x08 | 0x20) == 0)
    }

    pub(in crate::window_manager) fn update_pointer_icon(&self, x: f32, y: f32) {
        let scale = f32::from_bits(self.inv_global_scale.load(Ordering::Relaxed));
        let frame = self.frame_for_policy();
        let result = native_framework::native_window_session_client::WindowClient::from_binder(self.client.clone()).and_then(|client| {
            client.update_pointer_icon((x - frame.left as f32) * scale, (y - frame.top as f32) * scale)
        });
        if result.is_err() {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                "WindowManager", "unable to restore pointer icon");
        }
    }

    pub(in crate::window_manager) fn frame_with_visible_insets(&self) -> Result<Rect, CallbackFailure> {
        let mut bounds = self.frame_for_policy();
        let insets = self.insets_state_with_requested_visibility()?.calculate_visible_insets(
            bounds, self.window_type(), self.windowing_mode_for_policy()?,
            self.attributes.soft_input_mode.load(Ordering::Relaxed),
            self.attributes.flags.load(Ordering::Relaxed));
        bounds.left = bounds.left.wrapping_add(insets.left);
        bounds.top = bounds.top.wrapping_add(insets.top);
        bounds.right = bounds.right.wrapping_sub(insets.right);
        bounds.bottom = bounds.bottom.wrapping_sub(insets.bottom);
        Ok(bounds)
    }

    fn visible_bounds(&self) -> Result<Rect, CallbackFailure> {
        let mut bounds = self.frame_with_visible_insets()?;
        if let Some(activity) = self.activity_record()? {
            if let Some(task) = activity.task_for_info().map_err(crate::window_manager::display_area::ordering_failure)? {
                if task.crop_windows_to_root_task_bounds()? {
                    let root = task.root_task_for_launch_ticks()
                        .map_err(crate::window_manager::display_area::ordering_failure)?;
                    bounds.intersect(root.dim_bounds_for_input()?);
                }
            }
        }
        Ok(bounds)
    }
    pub(in crate::window_manager) fn is_fullscreen_for_snapshot(&self) -> bool {
        self.attributes.width.load(Ordering::Relaxed) == -1
            && self.attributes.height.load(Ordering::Relaxed) == -1
            && self.attributes.x.load(Ordering::Relaxed) == 0
            && self.attributes.y.load(Ordering::Relaxed) == 0
    }
    pub(in crate::window_manager) fn is_transparent_for_snapshot(&self) -> bool {
        *self.attributes.alpha.lock().unwrap_or_else(std::sync::PoisonError::into_inner) == 0.0
    }
    pub(in crate::window_manager) fn is_translucent_for_snapshot(&self) -> bool {
        self.attributes.format.load(Ordering::Relaxed) != -1
    }
    pub(in crate::window_manager) fn insets_state_with_requested_visibility(&self) -> Result<InsetsState, CallbackFailure> {
        let original = self.insets_state(false)?;
        let state = InsetsState::copy_of(&original.lock().unwrap_or_else(std::sync::PoisonError::into_inner), true);
        for index in (0..state.source_size()).rev() {
            let source = state.source_at(index);
            let requested = self.is_requested_visible(source.source_type());
            unsafe {
                if native_framework::native_insets_source::source_is_visible(source.as_handle()) != requested {
                    native_framework::native_insets_source::source_set_visible(source.as_handle(), requested);
                }
            }
        }
        Ok(state)
    }
    pub(in crate::window_manager) fn app_animation_frames(&self, frame: &mut Rect, insets: &mut Rect,
        stable: &mut Rect, surface: &mut Rect) -> Result<(), CallbackFailure> {
        if self.windowing_mode_for_policy()? == 5 {
            *frame = self.frame_for_policy();
        } else if self.are_app_window_bounds_letterboxed()?
            || self.token.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .fixed_rotation_transform_state()?.is_some() {
            let activity = self.activity_record()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let task = activity.task_for_info().map_err(crate::window_manager::display_area::ordering_failure)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            *frame = task.bounds_for_metrics()?;
        } else {
            *frame = self.fields.lock().as_ref()
                .expect("original WindowState field initializers").window_frames.parent_frame;
        }
        *surface = *self.attributes.surface_insets.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let state = self.insets_state_with_requested_visibility()?;
        let [left, top, right, bottom] = state.calculate_insets(*frame, 1 | 2 | 4, false);
        *insets = Rect { left, top, right, bottom };
        let [left, top, right, bottom] = state.calculate_insets(*frame, 1 | 2 | 4, true);
        *stable = Rect { left, top, right, bottom };
        Ok(())
    }
    pub(in crate::window_manager) fn is_dimming(&self) -> bool {
        self.fields.lock().as_ref()
            .expect("original WindowState field initializers").is_dimming
    }
    pub(in crate::window_manager) fn can_affect_system_ui_flags(&self) -> Result<bool, CallbackFailure> {
        if *self.attributes.alpha.lock().unwrap_or_else(std::sync::PoisonError::into_inner) == 0.0 { return Ok(false); }
        let Some(activity) = self.activity_record()? else {
            let shown = self.window_animator()?.get_shown()?;
            let fields = self.fields.lock();
            let fields = fields.as_ref().expect("original WindowState field initializers");
            return Ok(shown && !(fields.animating_exit || fields.destroying));
        };
        // Only SplashScreenStartingData is produced, never the SnapshotStartingData
        // subclass that the original excludes from controlling the bars.
        activity.can_affect_system_ui_flags()
    }
    pub(in crate::window_manager) fn is_dream_window(&self) -> Result<bool, CallbackFailure> {
        Ok(self.activity_record()?.as_ref().map_or(false, |activity| activity.activity_type_for_task() == 5))
    }
    pub(in crate::window_manager) fn is_fully_transparent_bar_allowed(&self, rect: Rect)
        -> Result<bool, CallbackFailure> {
        self.activity_record()?.map_or(Ok(true), |activity| activity.is_fully_transparent_bar_allowed(rect))
    }
    pub(in crate::window_manager) fn layout_in_display_cutout_mode(&self) -> i32 {
        self.attributes.layout_in_display_cutout_mode.load(Ordering::Relaxed)
    }

    pub(in crate::window_manager) fn is_letterboxed_for_display_cutout(&self) -> Result<bool, CallbackFailure> {
        let Some(activity) = self.activity_record()? else { return Ok(false); };
        if !self.fields.lock().as_ref()
            .expect("original WindowState field initializers").window_frames.parent_frame_was_clipped_by_display_cutout()
            || self.layout_in_display_cutout_mode() == 3
            || !self.attributes.is_fullscreen() { return Ok(false); }
        let bounds = activity.bounds_for_window()?;
        let frame = self.frame_for_policy();
        let mut clipped = bounds;
        clipped.left = clipped.left.max(frame.left);
        clipped.top = clipped.top.max(frame.top);
        clipped.right = clipped.right.min(frame.right);
        clipped.bottom = clipped.bottom.min(frame.bottom);
        self.fields.lock().as_mut()
            .expect("original WindowState field initializers").tmp_rect = clipped;
        Ok(activity.bounds_for_window()? != clipped)
    }
    pub(in crate::window_manager) fn are_app_window_bounds_letterboxed(&self) -> Result<bool, CallbackFailure> {
        match self.activity_record()? {
            Some(activity) => Ok(activity.are_bounds_letterboxed_for_window()?
                || self.is_letterboxed_for_display_cutout()?),
            None => Ok(false),
        }
    }
    pub(in crate::window_manager) fn bar_display_geometry(&self, original: &Arc<Mutex<crate::window_manager::display_frames::DisplayFrames>>)
        -> Result<(Arc<Mutex<InsetsState>>, Rect, Rect), CallbackFailure> {
        let transformed = self.token.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .with_active_fixed_rotation(|fields| fields.display_frames.bar_geometry())?;
        Ok(transformed.unwrap_or_else(|| original.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .bar_geometry()))
    }
    pub(in crate::window_manager) fn layout_display_geometry(&self, original: &Arc<Mutex<crate::window_manager::display_frames::DisplayFrames>>)
        -> Result<(i32, Rect), CallbackFailure> {
        let transformed = self.token.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .with_active_fixed_rotation(|fields| {
                (fields.display_frames.rotation(), fields.display_frames.display_cutout_safe())
            })?;
        Ok(transformed.unwrap_or_else(|| {
            let fields = original.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.rotation(), fields.display_cutout_safe())
        }))
    }
    pub(in crate::window_manager) fn windowing_mode_for_policy(&self) -> Result<i32, CallbackFailure> {
        Ok(self.window_configuration_for_ordering()?.windowing_mode)
    }
    pub(in crate::window_manager) fn should_control_ime(&self) -> Result<bool, CallbackFailure> {
        Ok(!native_framework::WindowConfiguration::in_multi_window_mode(
            self.windowing_mode_for_policy()?))
    }
    pub(in crate::window_manager) fn matches_display_area_bounds(&self) -> Result<bool, CallbackFailure> {
        let token = self.token.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if let Some(state) = token.fixed_rotation_transform_state()? {
            let bounds = {
                let state = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                state.is_transforming.then_some(state.rotated_override_configuration.window.bounds)
            };
            if let Some(bounds) = bounds {
                return Ok(bounds == self.bounds_for_window()?);
            }
        }
        let area = self.parent_for_ordering().map_or(Ok(None), |parent| parent.display_area_bounds())?;
        let bounds = match area {
            Some(bounds) => bounds,
            None => self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .configuration_pair_for_child().map_err(crate::window_manager::display_area::ordering_failure)?.0.window.bounds,
        };
        Ok(bounds == self.bounds_for_window()?)
    }
    pub(in crate::window_manager) fn display_content_for_ime_focus(&self) -> Result<Arc<DisplayContent>, CallbackFailure> {
        self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(in crate::window_manager) fn can_be_ime_target(&self) -> Result<bool, CallbackFailure> {
        if self.is_im_window() || self.windowing_mode_for_policy()? == 2 || self.window_type() == 2036 {
            return Ok(false);
        }
        let activity = self.activity_record()?;
        if let Some(activity) = activity.as_ref() {
            if !activity.windows_are_focusable_for_window(false)? { return Ok(false); }
        }
        let root = activity.as_ref().map(|activity| activity.task_for_info())
            .transpose().map_err(crate::window_manager::display_area::ordering_failure)?.flatten()
            .map(|task| task.root_task_for_launch_ticks()).transpose().map_err(crate::window_manager::display_area::ordering_failure)?;
        if let Some(root) = root.as_ref() {
            if !DisplayAreaObject::is_focusable(root.as_ref())? { return Ok(false); }
        }
        if self.window_type() != 3 {
            let flags = self.attributes.flags.load(Ordering::Relaxed) & (8 | 0x20000);
            if flags != 0 && flags != (8 | 0x20000) { return Ok(false); }
        }
        if root.is_some() {
            if let Some(activity) = activity.as_ref() {
                if self.with_container(|container| container.transition_controller())
                    .is_transient_launch(activity.as_ref())? { return Ok(false); }
            }
        }
        Ok(self.is_visible_requested_or_adding() || (self.is_visible()
            && activity.as_ref().map_or(false, |activity| activity.is_visible())))
    }
    pub(in crate::window_manager) fn activity_type_for_policy(&self) -> Result<i32, CallbackFailure> {
        Ok(self.window_configuration_for_ordering()?.activity_type)
    }
    /// Original setter; no IME visibility, control-target or layout side effect is
    /// inserted here. Those belong to the actual caller after this field mutation.
    pub(in crate::window_manager) fn set_requested_visible_types(&self, types: i32) {
        if self.requested_visible_types.load(Ordering::Relaxed) != types {
            self.requested_visible_types.store(types, Ordering::Relaxed);
        }
    }
    /// Original getParentWindow reads the live WindowContainer.mParent. The
    /// constructor's parent argument is not retained as an independent relationship.
    pub(in crate::window_manager) fn parent_window(&self) -> Option<Arc<WindowState>> {
        if !self.is_child_window.load(Ordering::Relaxed) { return None; }
        match self.parent_for_ordering() {
            Some(AreaParent::WindowState(parent)) => Some(parent.upgrade()
                .expect("a live child traversal retains the original parent window")),
            None => None,
            _ => unreachable!("a child WindowState's original parent has WindowState type"),
        }
    }
    fn is_parent_window_hidden(&self) -> bool {
        self.parent_window().map_or(false,|parent| parent.fields.lock().as_ref()
            .expect("original WindowState field initializers").hidden)
    }
    /// Original WindowState.mStartingData assignment by ActivityRecord.attachStartingWindow.
    pub(in crate::window_manager) fn set_starting_data_for_starting_window(&self,
        data: Option<Arc<Mutex<crate::window_manager::activity_record::ActivityStartingData>>>) {
        self.fields.lock()
            .as_mut().expect("original WindowState field initializers").starting_data = data;
    }
    /// Original isVisibleByPolicy for removeStartingWindowAnimation.
    pub(in crate::window_manager) fn visible_by_policy_for_starting_window(&self) -> bool { self.visible_by_policy() }
    fn visible_by_policy(&self) -> bool {
        self.fields.lock()
            .as_ref().expect("original WindowState field initializers").policy_visibility & 3 == 3
    }
    fn visible_by_policy_or_insets(&self) -> bool {
        if !self.visible_by_policy() { return false; }
        let provider = self.controllable_inset_provider.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        provider.as_ref().map_or(true, |provider| provider.is_client_visible())
    }
    fn would_be_visible_if_policy_ignored(&self) -> bool {
        if !self.fields.lock()
            .as_ref().expect("original WindowState field initializers").has_surface {
            return false;
        }
        if self.is_parent_window_hidden() { return false; }
        let exiting_or_destroying = {
            let state = self.fields.lock();
            let state = state.as_ref().expect("original WindowState field initializers");
            state.animating_exit || state.destroying
        };
        if exiting_or_destroying { return false; }
        let token = self.token.upgrade().expect("the whole-window reference retains its original token");
        !token.as_non_activity().map_or(false, |token| token.is_wallpaper_token()) || token.is_visible()
    }
    pub(in crate::window_manager) fn is_visible(&self) -> bool {
        self.would_be_visible_if_policy_ignored() && self.visible_by_policy_or_insets()
    }
    fn should_check_token_visible_requested(&self, token: &WindowTokenReference) -> bool {
        token.as_activity_record().is_some()
            || token.as_non_activity().map_or(false, |token| token.is_wallpaper_token())
    }
    pub(in crate::window_manager) fn is_visible_requested(&self) -> bool {
        if self.parent_window().map_or(false,|parent| !parent.is_visible_requested()) {
            return false;
        }
        let exiting_or_destroying = {
            let state = self.fields.lock();
            let state = state.as_ref().expect("original WindowState field initializers");
            state.animating_exit || state.destroying
        };
        if exiting_or_destroying { return false; }
        let token = self.token.upgrade().expect("the whole-window reference retains its original token");
        if token.as_non_activity().map_or(false, |token| token.is_wallpaper_token())
            && !token.is_visible_requested() { return false; }
        if !self.visible_by_policy_or_insets() { return false; }
        !self.should_check_token_visible_requested(&token) || token.is_visible_requested()
    }
    pub(in crate::window_manager) fn is_visible_requested_or_adding(&self) -> bool {
        let has_surface_or_adding = {
            let state = self.fields.lock();
            let state = state.as_ref().expect("original WindowState field initializers");
            state.has_surface || !state.relayout_called && self.view_visibility.load(Ordering::Relaxed) == 0
        };
        if !has_surface_or_adding || !self.visible_by_policy() || self.is_parent_window_hidden() {
            return false;
        }
        if self.token.upgrade().expect("the whole-window reference retains its original token")
            .as_activity_record().map_or(false, |activity| !activity.is_visible_requested()) { return false; }
        let state = self.fields.lock();
        let state = state.as_ref().expect("original WindowState field initializers");
        !state.animating_exit && !state.destroying
    }

    pub(in crate::window_manager) fn poke_draw_lock(&self, timeout: i64) -> Result<(), CallbackFailure> {
        if !self.is_visible_requested_or_adding() { return Ok(()); }
        use native_framework::native_binder_death::failure::status_to_callback_failure;
        let existing = self.draw_lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let wake_lock = match existing {
            Some(wake_lock) => wake_lock,
            None => {
                let mut tag: Vec<u16> = "Window:".to_utf16_vec();
                match self.window_tag() {
                    Some(title) => tag.extend_from_slice(&title),
                    None => tag.extend("null".encode_utf16()),
                }
                // The selected Home tag is a real UTF-16 String. An unpaired
                // surrogate needs the existing Power String codec, not lossy text.
                let tag = String::from_utf16(&tag).map_err(CallbackFailure::new)?;
                let wake_lock = Arc::new(self.service_for_surface()?
                    .power_manager_for_display_content().map_err(CallbackFailure::new)?
                    .new_wake_lock(128, &tag).map_err(status_to_callback_failure)?);
                // Publish mDrawLock before either setter, retaining Java's partial
                // state if WorkSource/package or Binder construction fails.
                *self.draw_lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(wake_lock.clone());
                wake_lock.set_reference_counted(false);
                let package = self.attributes.package_name.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let package = String::from_utf16(&package).map_err(CallbackFailure::new)?;
                let source = native_framework::native_power_manager_interface::WorkSource::from_uid_and_package(
                    self.owner_uid, &package);
                wake_lock.set_work_source(Some(&source)).map_err(status_to_callback_failure)?;
                wake_lock
            }
        };
        wake_lock.acquire_with_timeout(timeout).map_err(status_to_callback_failure)
    }

    /// Original WindowContainer reverse-live child dispatch, followed by this
    /// WindowState's own IWindow callback. Keep the token visibility read after
    /// the children: a synchronous local child callback can change that field.
    fn send_window_app_visibility_to_clients(&self) -> Result<(), CallbackFailure> {
        let count = self.with_container(|container| container.children().len());
        for index in (0..count).rev() {
            let child = self.configuration_child_at(index)?;
            child.send_window_app_visibility_to_clients()?;
        }
        let visible = self.token.upgrade()
            .expect("the outward WindowState lease retains its original WindowToken")
            .is_client_visible()?;
        if self.attributes.window_type.load(Ordering::Relaxed) == 3 && !visible {
            return Ok(());
        }
        let client = native_framework::native_window_session_client::WindowClient::from_binder(
            self.client.clone())
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        match client.dispatch_app_visibility_status(visible) {
            Ok(()) => Ok(()),
            Err(error) => {
                let remote_exception =
                    native_framework::native_binder_death::is_remote_aidl_exception_status(&error);
                let failure =
                    native_framework::native_binder_death::failure::status_to_callback_failure(error);
                if !remote_exception { return Err(failure); }
                let mut message: Vec<u16> =
                    "Exception thrown during dispatchAppVisibility ".to_utf16_vec();
                message.extend(self.description_utf16());
                crate::window_manager::window_surface_controller::warn_with_cause(&message, &failure)?;
                native_framework::native_process_signal_client::kill_process(self.session.pid);
                Ok(())
            }
        }
    }

    /// Original WindowState.canReceiveKeys, on this same Window/Record/Display.
    /// The display and task reads are deliberately at their original short-circuit points.
    pub(in crate::window_manager) fn can_receive_keys(&self, from_user_touch: bool) -> Result<bool, CallbackFailure> {
        let activity = self.activity_record()?;
        if let Some(activity) = activity.as_ref() {
            let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if service.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?
                .get_transition_controller().should_keep_focus(activity.as_ref())? { return Ok(true); }
        }
        if !self.is_visible_requested_or_adding() { return Ok(false); }
        if self.view_visibility.load(Ordering::Relaxed) != 0 { return Ok(false); }
        if self.fields.lock().as_ref()
            .expect("original WindowState field initializers").remove_on_exit { return Ok(false); }
        if self.attributes.flags.load(Ordering::Relaxed) & 8 != 0 { return Ok(false); }
        if let Some(activity) = activity.as_ref() {
            if !activity.windows_are_focusable_for_window(from_user_touch)? { return Ok(false); }
            if activity.task_for_info().map_err(crate::window_manager::display_area::ordering_failure)?.is_some() {
                // Original second getTask is not replaced by the first result snapshot.
                let task = activity.task_for_info().map_err(crate::window_manager::display_area::ordering_failure)?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if task.root_task_for_launch_ticks().map_err(crate::window_manager::display_area::ordering_failure)?
                    .should_ignore_input_for_window()? { return Ok(false); }
            }
        }
        if from_user_touch { return Ok(true); }
        if self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .is_on_top_for_ordering()? { return Ok(true); }
        self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .is_trusted().map_err(crate::window_manager::display_area::ordering_failure)
    }
    pub(in crate::window_manager) fn is_animating_exit(&self) -> bool {
        self.fields.lock()
            .as_ref().expect("original WindowState field initializers").animating_exit
    }
    fn should_finish_animating_exit(&self) -> Result<bool, CallbackFailure> {
        if self.with_container(|container| container.transition_controller())
            .is_container_in_transition(self)? { return Ok(false); }
        if !self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .ok_to_animate_for_activity(false, false)? { return Ok(true); }
        if self.is_animation_running_self_or_parent()? { return Ok(false); }
        if self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .wallpaper_controller_for_window()?.is_wallpaper_target(self) { return Ok(false); }
        Ok(true)
    }
    pub(in crate::window_manager) fn cleanup_animating_exit_window(&self) -> Result<(), CallbackFailure> {
        if self.is_animating_exit() && self.should_finish_animating_exit()? {
            // The caller's original enabled WM_DEBUG_APP_TRANSITIONS ingress
            // is still explicitly unpaired; disabled logging reaches this body.
            self.on_exit_animation_done()?;
        }
        Ok(())
    }
    pub(in crate::window_manager) fn on_exit_animation_done(&self) -> Result<(), CallbackFailure> {
        if native_protolog_owner::wm_debug_anim_enabled() {
            let animation = self.with_container(|container| container.animation_for_finished_log());
            if animation.is_some() {
                return Err(crate::window_manager::display_area::ordering_failure(
                    "WindowState positive animation-adapter dump receiver is not paired"));
            }
            let name = self.description_utf16();
            let exit = self.is_animating_exit().to_string().to_utf16_vec();
            let remove = self.fields.lock()
                .as_ref().expect("original WindowState field initializers").remove_on_exit
                .to_string().to_utf16_vec();
            let animate = self.is_animating(0, -1)?.to_string().to_utf16_vec();
            native_protolog_owner::verbose_wm_debug_anim_strings(1164325516,
                &[Some(&name), Some(&exit), Some(&remove), Some(&animate), Some(&[])])?;
        }
        // Original copy, reverse iteration: child removal cannot invalidate it.
        let children = self.animation_children()?;
        for child in children.into_iter().rev() {
            child.as_window_state().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .retained_window_reference().on_exit_animation_done()?;
        }
        if self.window_animator()?.finish_entering_animation() {
            self.service_for_surface()?.request_traversal_locked()?;
            if self.activity_record()?.is_none() {
                let result = native_framework::native_window_session_client::WindowClient::from_binder(self.client.clone())
                    .and_then(|client| client.dispatch_window_shown_status())
                    .map_err(native_framework::native_binder_death::failure::status_to_callback_failure);
                match result {
                    Err(original) if native_framework::native_binder_death::is_remote_callback_failure(&original) => {},
                    other => other?,
                }
            }
        }
        if self.is_animating(0, -1)? { return Ok(()); }
        let mut exiting = self.is_animating_exit();
        let mut parent = self.parent_window();
        while !exiting {
            let Some(window) = parent else { break; };
            exiting = window.is_animating_exit();
            parent = window.parent_window();
        }
        if !exiting { return Ok(()); }
        if native_protolog_owner::wm_debug_add_remove_enabled() {
            let name = self.description_utf16();
            let remove = self.fields.lock()
                .as_ref().expect("original WindowState field initializers").remove_on_exit
                .to_string().to_utf16_vec();
            native_protolog_owner::verbose_wm_debug_add_remove_strings(1051545910,
                &[Some(&name), Some(&remove)])?;
        }
        self.set_destroying(true);
        let animator = self.window_animator()?;
        let _has_surface = animator.has_surface();
        {
            let owner = self.pending_transaction_for_window()?;
            let mut transaction = PendingTransactionLease::new(owner).map_err(crate::window_manager::display_area::ordering_failure)?;
            animator.hide(transaction.transaction())?;
        }
        if let Some(activity) = self.activity_record()? {
            if self.attributes.window_type.load(Ordering::Relaxed) == 1 {
                activity.destroy_surfaces_for_animation()?;
            } else {
                self.destroy_surface_for_relayout_exit(activity.is_app_stopped_for_window())?;
            }
        } else if animator.has_surface() {
            self.service_for_surface()?.add_destroy_surface_window(self.outward_reference());
        }
        self.set_animating_exit(false);
        if native_protolog_owner::wm_debug_anim_enabled() {
            let name = self.description_utf16();
            native_protolog_owner::debug_wm_debug_anim_strings(283489582, &[Some(&name)])?;
        }
        self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .wallpaper_controller_for_window()?.hide_wallpapers(self)
    }
    pub(in crate::window_manager) fn set_animating_exit(&self, value: bool) {
        self.fields.lock().as_mut()
            .expect("original WindowState field initializers").animating_exit = value;
    }
    pub(in crate::window_manager) fn clear_animating_flags_for_app_transition(&self) -> Result<bool, CallbackFailure> {
        let mut changed = false;
        if !self.remove_on_exit() {
            if self.is_animating_exit() {
                self.set_animating_exit(false);
                if native_protolog_owner::wm_debug_anim_enabled() {
                    let name = self.description_utf16();
                    native_protolog_owner::debug_wm_debug_anim_strings(-1209252064, &[Some(&name)])?;
                }
                changed = true;
            }
            let destroying = self.fields.lock()
                .as_ref().expect("original WindowState field initializers").destroying;
            if destroying {
                self.set_destroying(false);
                self.service_for_surface()?.remove_destroy_surface_window(self);
                changed = true;
            }
        }
        let count = self.animation_children()?.len();
        for index in (0..count).rev() {
            let child = self.animation_children()?.get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            changed |= child.as_window_state().expect("original WindowState child")
                .retained_window_reference().window.clear_animating_flags_for_app_transition()?;
        }
        Ok(changed)
    }
    pub(in crate::window_manager) fn set_hidden(&self, hidden: bool) {
        self.fields.lock()
            .as_mut().expect("original WindowState field initializers").hidden = hidden;
    }
    pub(in crate::window_manager) fn set_has_surface(&self, has_surface: bool) {
        self.fields.lock()
            .as_mut().expect("original WindowState field initializers").has_surface = has_surface;
    }
    pub(in crate::window_manager) fn has_surface(&self) -> bool {
        self.fields.lock().as_ref()
            .expect("original WindowState field initializers").has_surface
    }
    pub(in crate::window_manager) fn removal_allowed(&self) -> bool {
        self.fields.lock()
            .as_ref().expect("original WindowState field initializers").removal_allowed
    }
    pub(in crate::window_manager) fn remove_on_exit(&self) -> bool {
        self.fields.lock()
            .as_ref().expect("original WindowState field initializers").remove_on_exit
    }
    pub(in crate::window_manager) fn window_type(&self) -> i32 {
        self.attributes.window_type.load(Ordering::Relaxed)
    }
    /// WindowState.hasCompatScale's private flag and starting-window short circuits
    /// precede the live ActivityRecord bound read, followed by the override comparison.
    pub(in crate::window_manager) fn has_compat_scale(&self) -> Result<bool, CallbackFailure> {
        if self.attributes.private_flags.load(Ordering::Relaxed) & 0x0080 != 0 {
            return Ok(true);
        }
        if self.window_type() == 3 { return Ok(false); }
        if let Some(activity) = self.token.upgrade() {
            if activity.has_size_compat_bounds() { return Ok(true); }
        }
        Ok(f32::from_bits(self.override_scale.load(Ordering::Relaxed)) != 1.0)
    }
    pub(in crate::window_manager) fn update_global_scale(&self) -> Result<(), CallbackFailure> {
        if self.has_compat_scale()? {
            let override_scale = f32::from_bits(self.override_scale.load(Ordering::Relaxed));
            let token = self.token.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let compat = if override_scale == 1.0 || token.has_size_compat_bounds() {
                token.compat_scale_for_window()?
            } else { 1.0 };
            self.compat_scale.store(compat.to_bits(), Ordering::Relaxed);
            let global = compat * override_scale;
            self.global_scale.store(global.to_bits(), Ordering::Relaxed);
            self.inv_global_scale.store((1.0 / global).to_bits(), Ordering::Relaxed);
        } else {
            self.global_scale.store(1.0_f32.to_bits(), Ordering::Relaxed);
            self.inv_global_scale.store(1.0_f32.to_bits(), Ordering::Relaxed);
            self.compat_scale.store(1.0_f32.to_bits(), Ordering::Relaxed);
        }
        Ok(())
    }
    pub(in crate::window_manager) fn compat_scale_for_client(&self) -> Result<f32, CallbackFailure> {
        let token = self.token.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(if token.has_size_compat_bounds() { 1.0 }
            else { f32::from_bits(self.compat_scale.load(Ordering::Relaxed)) })
    }
    pub(in crate::window_manager) fn outward_reference(&self) -> WindowStateReference {
        self.self_reference.upgrade().expect("a live WindowState allocation retains its self identity").reference()
    }
    pub(in crate::window_manager) fn reference(self: &Arc<Self>) -> WindowStateReference {
        let token = self.token.upgrade()
            .expect("a live WindowState caller holds its original token root");
        let live = self.outward_parent_roots.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).upgrade();
        let roots = match live {
            Some(live) => live,
            None => {
                // All original tree mutations and retained-window readers run
                // under the same WMS global monitor. Do not hold this native
                // field guard while recursively retaining an actual parent.
                let parent = self.parent_for_ordering().as_ref().map(WindowParentLease::retain);
                let candidate = Arc::new(WindowParentRoots { parent: Mutex::new(parent) });
                let roots = {
                    let mut slot = self.outward_parent_roots.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    match slot.upgrade() {
                        Some(live) => live,
                        None => {
                            *slot = Arc::downgrade(&candidate);
                            Arc::clone(&candidate)
                        }
                    }
                };
                // An unused candidate can retire parent roots only outside the
                // cache guard; it never replaces a live outward association.
                drop(candidate);
                roots
            }
        };
        WindowStateReference { window: Arc::clone(self), token, _parent_roots: roots }
    }
    pub(in crate::window_manager) fn diagnostic_string(&self) -> Vec<u16> {
        self.string_name().to_vec()
    }
    fn binder_died(self: &Arc<Self>, service: &Arc<WindowManagerService>)
        -> Result<(), CallbackFailure> {
        let global = service.global_lock_for_animator()?;
        let result = global.with_lock(|| {
            let window = service.window_for_client_locked(&self.session, Some(&self.client))?;
            let mut message: Vec<u16> = "WIN DEATH: ".to_utf16_vec();
            match window.as_ref() {
                Some(window) => message.extend(window.window.diagnostic_string()),
                None => message.extend("null".encode_utf16()),
            }
            native_framework::native_log_println::println_buffer(3, 4,
                crate::window_manager::WINDOW_MANAGER_LOG_TAG, &message);
            if let Some(window) = window {
                if let Some(activity) = window.token.as_activity_record() {
                    if activity.find_main_window(true)?.as_ref().map_or(false,|main|
                        Arc::ptr_eq(&main.window, &window.window)) {
                        service.snapshot_controller_for_activity()?.on_app_died(activity);
                    }
                }
                window.window.remove_if_possible()?;
            } else if self.fields.lock()
                .as_ref().expect("WindowState field initializers").has_surface {
                native_framework::native_log_output::error_record(3, "WindowManager",
                    "!!! LEAK !!! Window removed but surface still valid.");
                self.remove_if_possible()?;
            }
            Ok(())
        });
        match result {
            Err(error) if matches!(native_throwable_sdk::catch_membership(&error),
                Some(native_throwable_sdk::CatchMembership::IllegalArgument)) => Ok(()),
            result => result,
        }
    }
    pub(in crate::window_manager) fn should_window_handle_be_trusted(&self) -> bool {
        let window_type = self.attributes.window_type.load(Ordering::Relaxed);
        let private = self.attributes.private_flags.load(Ordering::Relaxed);
        crate::window_manager::input_monitor::InputMonitor::is_trusted_overlay(window_type)
            || private & 0x2000_0000 != 0 && self.session.can_add_internal_system_window
            || private & (1 << 3) != 0 && self.session.can_create_system_application_overlay
    }
    fn window_layer(&self) -> Result<i32, CallbackFailure> {
        let mut current = self.self_reference.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        while current.is_child_window.load(Ordering::Relaxed) {
            let Some(parent) = current.parent_window() else { break; };
            current = parent;
        }
        Ok(self.policy.window_layer_from_type(current.attributes.window_type.load(Ordering::Relaxed),
            self.owner_can_add_internal_system_window, false))
    }
    pub(in crate::window_manager) fn attach(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.session.window_added_locked()
    }

    /// Unwinds a system bar that failed before publication in Session and the window map.
    pub(in crate::window_manager) fn discard_unpublished_window(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let window = self.reference();
        let decorations = (|| {
            if let Some(display) = self.display()? {
                display.record_window_removed_since_null_focus(&window);
                display.remove_tap_excluded_window(self);
            }
            if self.parent_for_ordering().is_some() {
                self.remove_container_immediately()?;
            }
            Ok(())
        })();
        let input = self.dispose_input_channel();
        let death = if self.has_death_recipient() {
            self.unlink_death_for_removal()
        } else {
            Ok(())
        };
        decorations.and(input).and(death)
    }

    /// Original WindowState.removeImmediately, called while holding WMS.mGlobalLock.
    /// The actual window/token lease covers child and parent callbacks, Session
    /// removal, unlink and post-cleanup even after mParent and maps stop rooting it.
    pub(in crate::window_manager) fn remove_immediately(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let window = self.reference();
        {
            let mut fields = self.fields.lock();
            let fields = fields.as_mut().expect("original WindowState field initializers");
            if fields.removed { return Ok(()); }
            fields.removed = true;
        }
        crate::window_manager::release_check::removed("WindowState", self,
            || self.window_tag().map(|tag| String::from_utf16_lossy(&tag)).unwrap_or_default());
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let animator = self.window_animator()?;
        {
            let owner = self.sync_transaction_for_window()?;
            let mut transaction = PendingTransactionLease::new(owner)
                .map_err(crate::window_manager::display_area::ordering_failure)?;
            animator.destroy_surface_locked(transaction.transaction())?;
        }
        if !self.draw_handlers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty() {
            service.remove_window_blast_sync_timeout(self)?;
        }
        self.remove_container_immediately()?;
        if self.is_ime_overlay_layering_target()? {
            service.dispatch_ime_target_overlay_visibility_changed(Some(&self.client),
                self.window_type(), false, true)?;
        }
        let display = self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if self.is_ime_layering_target()? {
            display.remove_ime_surface_by_target_window(self)?;
            display.set_ime_layering_target(None);
            display.compute_ime_target(true)?;
        }
        if display.is_ime_input_target_window(self) && !self.in_relaunching_activity()? {
            service.dispatch_ime_input_target_visibility_changed(Some(&self.client), false, true)?;
            display.update_ime_input_and_control_target(None)?;
        }
        let window_type = self.window_type();
        if WindowManagerService::exclude_window_type_from_tap_out_task(window_type) {
            display.remove_tap_excluded_window(self);
        }
        display.remove_tap_exclude_providing_window(self);
        display.display_policy_for_insets().map_err(crate::window_manager::display_area::ordering_failure)?
            .remove_window(self)?;
        self.dispose_input_channel()?;
        self.clear_on_back_invoked_callback_info();
        self.session.window_removed_locked()?;
        self.unlink_death_for_removal()?;
        service.post_window_remove_cleanup_locked(&window)
    }

    /// Original WindowState.removeIfPossible. The Session/WMS caller holds the
    /// original global monitor; only its inner removal body clears Binder identity.
    pub(in crate::window_manager) fn remove_if_possible(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let rooted = self.reference();
        self.fields.lock().as_mut()
            .expect("original WindowState field initializers").removal_allowed = true;
        let starting = self.window_type() == 3;
        if starting {
            rooted.token.for_all_windows_top_to_bottom(&mut |window| {
                let window = window.retained_window_reference();
                if window.is_self_animating(0, 128)? {
                    window.window.cancel_animation()?;
                    return Ok(true);
                }
                Ok(false)
            })?;
        } else if self.window_type() == 1 && self.is_self_animating(0, 128)? {
            self.cancel_animation()?;
        }
        // The original virtual display read precedes clearCallingIdentity.
        let display = self.display()?;
        let identity = native_framework::native_binder_process::clear_calling_identity();
        let outcome = (|| {
            self.dispose_input_channel()?;
            self.clear_on_back_invoked_callback_info();
            let mut was_visible = false;
            let has_surface = self.fields.lock()
                .as_ref().expect("original WindowState field initializers").has_surface;
            if has_surface && rooted.token.ok_to_animate_for_window()? {
                was_visible = self.is_visible();
                let display = display.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let allow_exit = !display.in_transition_for_window()? && !self.in_relaunching_activity()?;
                if was_visible && self.is_displayed()? {
                    let transit = if starting { 5 } else { 2 };
                    if allow_exit && self.window_animator()?.apply_animation_locked(transit, false)? {
                        self.fields.lock().as_mut()
                            .expect("original WindowState field initializers").animating_exit = true;
                        self.set_display_layout_needed()?;
                        self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                            .request_traversal_locked()?;
                    }
                    let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    if service.accessibility_has_callbacks_for_animator()
                        .map_err(crate::window_manager::display_area::ordering_failure)? {
                        service.on_accessibility_window_transition(self, transit)?;
                    }
                }
                let exiting = self.fields.lock()
                    .as_ref().expect("original WindowState field initializers").animating_exit;
                let animating = allow_exit && (exiting || self.is_animation_running_self_or_parent()?);
                let last_starting = starting && rooted.token.as_activity_record()
                    .map(|activity| activity.is_last_window(self)).transpose()?.unwrap_or(false);
                if self.window_animator()?.get_shown()? && !last_starting && animating {
                    self.fields.lock().as_mut()
                        .expect("original WindowState field initializers").animating_exit = true;
                    self.setup_window_for_remove_on_exit()?;
                    if let Some(activity) = rooted.token.as_activity_record() {
                        activity.update_reported_visibility_for_removal()?;
                    }
                    return Ok(());
                }
            }
            // Providers are read before removeImmediately clears their registration.
            let provides_decor = self.provides_display_decor_insets()?;
            self.remove_immediately()?;
            let display = display.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let mut send_config = was_visible && display.update_orientation_for_window()?;
            if provides_decor {
                send_config |= display.display_policy_for_insets()
                    .map_err(crate::window_manager::display_area::ordering_failure)?.update_decor_insets_info()?;
            }
            if send_config { display.send_new_configuration_for_window()?; }
            self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .update_focused_window_locked(if self.is_focused()? { 4 } else { 0 }, true)?;
            Ok(())
        })();
        native_framework::native_binder_process::restore_calling_identity(identity);
        outcome
    }

    fn setup_window_for_remove_on_exit(&self) -> Result<(), CallbackFailure> {
        self.fields.lock().as_mut()
            .expect("original WindowState field initializers").remove_on_exit = true;
        self.set_display_layout_needed()?;
        self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .display_policy_for_insets().map_err(crate::window_manager::display_area::ordering_failure)?
            .remove_window(self)?;
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let changed = service.update_focused_window_locked(3, false)?;
        service.perform_surface_placement_locked()?;
        if changed {
            self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .input_monitor_for_activity().map_err(crate::window_manager::display_area::ordering_failure)?
                .update_input_windows_lw(false)?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn set_display_layout_needed(&self) -> Result<(), CallbackFailure> {
        if let Some(display) = self.display()? { display.set_layout_needed_for_policy(); }
        Ok(())
    }

    pub(in crate::window_manager) fn force_reporting_resized_for_visibility(&self) {
        self.fields.lock().as_mut()
            .expect("original WindowState field initializers").window_frames.force_reporting_resized();
    }

    /// Original requestDrawIfNeeded. The caller appends this same window only after
    /// DRAW_PENDING and forceReportingResized have committed, never an Activity snapshot.
    pub(in crate::window_manager) fn request_draw_if_needed(&self) -> Result<bool, CallbackFailure> {
        if !self.is_visible() { return Ok(false); }
        let activity = self.activity_record()?;
        if let Some(activity) = activity {
            if !activity.is_visible_requested() { return Ok(false); }
            if activity.all_drawn_for_app_transition() { return Ok(false); }
            if self.window_type() == 3 {
                if self.is_drawn() { return Ok(false); }
            } else if activity.starting_window_for_relayout().is_some() { return Ok(false); }
        } else {
            let service = self.service_for_surface()?;
            if !service.policy_for_display_content().map_err(CallbackFailure::new)?
                .is_keyguard_host_window(self.window_type()) { return Ok(false); }
        }
        self.window_animator()?.set_draw_pending_for_resize();
        self.force_reporting_resized_for_visibility();
        Ok(true)
    }

    pub(in crate::window_manager) fn visible_by_policy_for_drawn_wait(&self) -> bool { self.visible_by_policy() }

    /// Original trace-name substring operates on UTF-16 before the Trace owner conversion.
    pub(in crate::window_manager) fn drawn_wait_trace_name(&self) -> Vec<u16> {
        let mut name = "waitForAllWindowsDrawn#".to_utf16_vec();
        match self.window_tag() { Some(tag) => name.extend_from_slice(&tag),
            None => name.extend("null".encode_utf16()) }
        name.truncate(127);
        name
    }

    /// Original WindowState.onSetAppExiting, also used by non-Activity tokens.
    pub(in crate::window_manager) fn on_set_app_exiting(&self, animate_exit: bool)
        -> Result<bool, CallbackFailure> {
        let display = self.display()?;
        let mut changed = false;
        if !animate_exit {
            self.fields.lock().as_mut()
                .expect("original WindowState field initializers").permanently_hidden = true;
            self.hide(false, false)?;
        }
        if self.is_visible_now()? && animate_exit {
            self.window_animator()?.apply_animation_locked(2, false)?;
            let service = self.service_for_surface()?;
            if service.accessibility_has_callbacks_for_animator()
                .map_err(crate::window_manager::display_area::ordering_failure)? {
                service.on_accessibility_window_transition(self, 2)?;
            }
            changed = true;
            if let Some(display) = display { display.set_layout_needed_for_policy(); }
        }
        let count = self.animation_children()?.len();
        for index in (0..count).rev() {
            let child = self.animation_children()?.get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            changed |= child.as_window_state().expect("original WindowState child type")
                .retained_window_reference().window.on_set_app_exiting(animate_exit)?;
        }
        Ok(changed)
    }

    pub(in crate::window_manager) fn is_visible_now(&self) -> Result<bool, CallbackFailure> {
        let token = self.token.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok((token.is_visible() || self.window_type() == 3) && self.is_visible())
    }

    pub(in crate::window_manager) fn on_app_visibility_changed(&self, visible: bool, running_app_animation: bool)
        -> Result<(), CallbackFailure> {
        let count = self.animation_children()?.len();
        for index in (0..count).rev() {
            let child = self.animation_children()?.get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            child.as_window_state().expect("original WindowState child type")
                .retained_window_reference().window
                .on_app_visibility_changed(visible, running_app_animation)?;
        }
        let activity = self.token.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let visible_now = (activity.is_visible() || self.window_type() == 3) && self.is_visible();
        if self.window_type() == 3 {
            if !visible && visible_now && activity.is_animating(2 | 8, -1)? {
                // Original diagnostic precedes these three writes. The enabled
                // formatting branch must not silently become a successful exit.
                if native_framework::native_protolog_client::wm_debug_anim_enabled() {
                    return Err(crate::window_manager::display_area::ordering_failure(
                        "WindowState onAppVisibilityChanged enabled animation ProtoLog is not paired"));
                }
                let mut fields = self.fields.lock();
                let fields = fields.as_mut().expect("original WindowState field initializers");
                fields.animating_exit = true;
                fields.remove_on_exit = true;
                fields.removal_allowed = true;
            }
        } else if visible != visible_now {
            if !running_app_animation && visible_now {
                let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                self.window_animator()?.apply_animation_locked(2, false)?;
                if service.accessibility_has_callbacks_for_animator()
                    .map_err(crate::window_manager::display_area::ordering_failure)? {
                    service.on_accessibility_window_transition(self, 2)?;
                }
            }
            self.set_display_layout_needed()?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn hide_starting_window_policy_for_visibility(&self) -> Result<(), CallbackFailure> {
        self.set_policy_visibility_flag(1, false)?;
        self.fields.lock().as_mut()
            .expect("original WindowState field initializers").legacy_policy_visibility_after_animation = false;
        Ok(())
    }

    pub(in crate::window_manager) fn request_update_wallpaper_for_visibility(&self) -> Result<(), CallbackFailure> {
        let display = self.display()?;
        let reported = self.fields.lock().as_ref()
            .expect("original WindowState field initializers").last_config_reported_to_client;
        if let Some(display) = display {
            if (self.is_wallpaper() && !reported) || self.has_wallpaper_for_window() {
                display.add_pending_layout_changes(4);
                display.set_layout_needed_for_policy();
                self.service_for_surface()?.request_traversal_locked()?;
            }
        }
        let count = self.animation_children()?.len();
        for index in (0..count).rev() {
            let child = self.animation_children()?.get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            child.as_window_state().expect("original WindowState child")
                .retained_window_reference().window.request_update_wallpaper_for_visibility()?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn is_displayed(&self) -> Result<bool, CallbackFailure> {
        if !self.is_drawn() || !self.visible_by_policy() { return Ok(false); }
        let activity = self.activity_record()?;
        Ok((!self.is_parent_window_hidden() && activity.as_ref().map_or(true, |activity| activity.is_visible_requested()))
            || self.is_animation_running_self_or_parent()?)
    }

    pub(in crate::window_manager) fn is_obscuring_display(&self) -> Result<bool, CallbackFailure> {
        if let Some(activity) = self.activity_record()? {
            if let Some(task) = activity.task_for_info().map_err(crate::window_manager::display_area::ordering_failure)? {
                if task.windowing_mode_for_launch()? != 1 && !task.match_parent_bounds()? { return Ok(false); }
            }
        }
        let token = self.token.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let wallpaper = token.as_non_activity().map_or(false, |token| token.is_wallpaper_token());
        if !((!wallpaper && self.attributes.format.load(Ordering::Relaxed) == -1)
            || (wallpaper && token.is_visible())) || !self.is_drawn()
            || self.is_animating(1 | 2, -1)? { return Ok(false); }
        let display = self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let info = display.display_info_for_policy().map_err(crate::window_manager::display_area::ordering_failure)?;
        let frame = self.frame_for_policy();
        Ok(frame.left <= 0 && frame.top <= 0 && frame.right >= info.app_width && frame.bottom >= info.app_height)
    }
    pub(in crate::window_manager) fn set_obscured_for_placement(&self, value: bool) -> bool {
        let mut fields = self.fields.lock();
        let fields = fields.as_mut().expect("original WindowState field initializers");
        let changed = fields.obscured != value;
        fields.obscured = value;
        changed
    }
    pub(in crate::window_manager) fn is_obscured_for_boot(&self) -> bool {
        self.fields.lock()
            .as_ref().expect("original WindowState field initializers").obscured
    }
    pub(in crate::window_manager) fn reset_content_changed(&self) {
        self.fields.lock().as_mut()
            .expect("original WindowState field initializers").window_frames.set_content_changed(false);
    }

    pub(in crate::window_manager) fn might_affect_all_drawn(&self) -> Result<bool, CallbackFailure> {
        let kind = self.animator_for_input()?.attribute_type();
        if !(self.is_on_screen()? || kind == 1 || kind == 4) { return Ok(false); }
        let fields = self.fields.lock();
        let fields = fields.as_ref().expect("original WindowState field initializers");
        Ok(!fields.animating_exit && !fields.destroying)
    }
    pub(in crate::window_manager) fn drawn_state_evaluated(&self) -> bool {
        self.fields.lock().as_ref()
            .expect("original WindowState field initializers").drawn_state_evaluated
    }
    pub(in crate::window_manager) fn set_drawn_state_evaluated(&self, value: bool) {
        self.fields.lock().as_mut()
            .expect("original WindowState field initializers").drawn_state_evaluated = value;
    }
    pub(in crate::window_manager) fn is_interesting_for_all_drawn(&self) -> Result<bool, CallbackFailure> {
        let controller = self.service_for_surface()?.recents_animation_controller_for_keep_clear();
        let Some(activity) = self.activity_record()? else { return Ok(false); };
        if activity.is_freezing_screen_for_window() && self.fields.lock().as_ref()
            .expect("original WindowState field initializers").app_freezing { return Ok(false); }
        if self.view_visibility.load(Ordering::Relaxed) != 0 { return Ok(false); }
        match controller { None => Ok(true), Some(controller) => controller.is_interesting_for_all_drawn(self) }
    }

    pub(in crate::window_manager) fn provides_display_decor_insets(&self) -> Result<bool, CallbackFailure> {
        let Some(providers) = self.with_container(|container| container.insets_source_providers())
            else { return Ok(false); };
        let count = providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        for index in (0..count).rev() {
            let provider = providers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .values().nth(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            if provider.source().source_type() & (1 | 2) != 0 { return Ok(true); }
        }
        Ok(false)
    }

    /// The one inherited WindowContainer remove body for a WindowState, including
    /// live child reads after each removal and the final original parent/listeners.
    fn remove_container_immediately(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let display = self.display()?;
        if let Some(display) = display {
            display.remove_closing_changing_container(self.as_ref())?;
            let owner = self.sync_transaction_for_window()?;
            let mut transaction = PendingTransactionLease::new(owner)
                .map_err(crate::window_manager::display_area::ordering_failure)?;
            self.unfreeze_container(transaction.transaction())?;
        }
        loop {
            let child = self.with_container(|container| container.children().last().cloned());
            let Some(child) = child else { break; };
            let window = child.as_window_state()
                .expect("the original WindowState child list contains WindowStates")
                .retained_window_reference();
            window.window.remove_immediately()?;
            let removed = self.with_container(|container| container.remove_child(child.as_ref()));
            if removed.is_some() {
                self.adjust_tree_weight(child.tree_weight()?.wrapping_neg())?;
                self.on_child_visible_requested_changed(None)?;
                // WindowState inherits the empty onChildPositionChanged callback.
            }
            drop(removed);
        }
        if let Some(surface) = self.surface_control() {
            {
                let owner = self.sync_transaction_for_window()?;
                let mut transaction = PendingTransactionLease::new(owner)
                    .map_err(crate::window_manager::display_area::ordering_failure)?;
                transaction.transaction().remove(&surface)?;
            }
            let previous = self.surface_control.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).take();
            drop(previous);
            self.with_container(|container| container.reset_removed_surface_position());
            self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .schedule_animation_locked()?;
        }
        let overlay = self.with_container(|container| container.configuration_overlay());
        if let Some(overlay) = overlay {
            overlay.release()?;
            let previous = self.with_container(|container| container.take_overlay());
            drop(previous);
        }
        let parent = self.parent_for_ordering().as_ref().map(WindowParentLease::retain);
        if let Some(parent) = parent { parent.remove_window(self)?; }
        let count = self.container_listeners.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).len();
        for index in (0..count).rev() {
            let listener = self.container_listeners.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            listener.on_removed()?;
        }
        Ok(())
    }

    fn unlink_death_for_removal(&self) -> Result<(), CallbackFailure> {
        let recipient = self.death_recipient.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let outcome = match recipient {
            Some(recipient) => recipient.unlink_registration(&self.client).map_err(|error|
                native_framework::native_binder_death::failure::status_to_callback_failure(
                    error.unlink_exception_status())),
            None => Err(native_throwable_sdk::null_pointer_failure()),
        };
        match outcome {
            Ok(outcome) if outcome.registration_cleared() => {
                let callback = self.death_callback.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
                if let Some(callback) = callback { callback.release_registration_root(); }
            }
            Ok(_) => {}
            Err(error) => {
                // RuntimeException only: the original NoSuchElement failure is
                // ignored, but does not clear an obituary's registered root.
                if !crate::window_manager::window_surface_controller::is_runtime_exception(&error) {
                    return Err(error);
                }
            }
        }
        // Keep the original final recipient. DEAD_OBJECT succeeds without
        // clearReference: deliver retains its registration until callback return.
        Ok(())
    }

    pub(in crate::window_manager) fn on_surface_shown_changed(&self, shown: bool) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock();
            let fields = fields.as_mut().expect("original WindowState field initializers");
            if fields.last_shown_changed_reported == shown { return Ok(()); }
            fields.last_shown_changed_reported = shown;
        }
        if shown {
            let now = native_framework::native_handler_runtime::uptime_millis() as i64;
            self.fields.lock()
                .as_mut().expect("original WindowState field initializers")
                .last_exclusion_log_uptime_millis = [now; 2];
        } else {
            self.log_exclusion_restrictions(0)?;
            self.log_exclusion_restrictions(1)?;
            self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .remove_ime_surface_by_target_window(self)?;
        }
        let kind = self.attributes.window_type.load(Ordering::Relaxed);
        if kind >= 2000 && kind != 2005 && kind != 2030
            && !(kind == 2037 && self.is_on_virtual_display()?) {
            let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            service.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?
                .on_non_app_surface_visibility_changed(self.owner_uid, shown);
        }
        Ok(())
    }

    fn is_on_virtual_display(&self) -> Result<bool, CallbackFailure> {
        self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .is_virtual_display_for_window()
    }

    fn log_exclusion_restrictions(&self, side: usize) -> Result<(), CallbackFailure> {
        if !self.logs_gesture_exclusion_restrictions()? { return Ok(()); }
        let now = native_framework::native_handler_runtime::uptime_millis() as i64;
        let last = self.fields.lock()
            .as_ref().expect("original WindowState field initializers")
            .last_exclusion_log_uptime_millis[side];
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if now < last.wrapping_add(service.system_gesture_exclusion_log_debounce_millis()) {
            return Ok(());
        }
        // The second clock read and the committed timestamp precede all StatsLog
        // operands. A subsequent configuration/encoder failure does not roll it back.
        let now = native_framework::native_handler_runtime::uptime_millis() as i64;
        let (duration, requested, granted) = {
            let mut fields = self.fields.lock();
            let fields = fields.as_mut().expect("original WindowState field initializers");
            let duration = now.wrapping_sub(fields.last_exclusion_log_uptime_millis[side]);
            fields.last_exclusion_log_uptime_millis[side] = now;
            (duration, fields.last_requested_exclusion_height[side], fields.last_granted_exclusion_height[side])
        };
        let package = self.attributes.package_name.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let landscape = self.configuration_for_window()?.orientation == 2;
        native_framework::native_framework_stats_log_activity::exclusion_rect_state_changed(
            package.as_deref(), requested, requested.wrapping_sub(granted), side as i32 + 1,
            landscape, false, duration as i32);
        Ok(())
    }

    fn logs_gesture_exclusion_restrictions(&self) -> Result<bool, CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if service.system_gesture_exclusion_log_debounce_millis() <= 0 { return Ok(false); }
        let kind = self.attributes.window_type.load(Ordering::Relaxed);
        if matches!(kind, 2013 | 3 | 2019)
            || self.attributes.flags.load(Ordering::Relaxed) & 0x10 != 0 { return Ok(false); }
        if !self.needs_gesture_exclusion_restrictions(true) { return Ok(false); }
        Ok(self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .display_policy_for_insets().map_err(crate::window_manager::display_area::ordering_failure)?.has_side_gestures())
    }

    fn needs_gesture_exclusion_restrictions(&self, ignore_request: bool) -> bool {
        let kind = self.attributes.window_type.load(Ordering::Relaxed);
        let private_flags = self.attributes.private_flags.load(Ordering::Relaxed);
        // The Java helper evaluates stickyHideNav even for ignoreRequest=true.
        let sticky_hide_nav = self.requested_visible_types.load(Ordering::Relaxed) & 2 == 0
            && self.attributes.insets_flags.behavior.load(Ordering::Relaxed) == 2;
        (!sticky_hide_nav || ignore_request) && kind != 2011 && kind != 2040
            && self.with_container(|container| container.full_configuration().window.activity_type) != 2
            && private_flags & (1 << 5) == 0
    }

    /// Original WindowState.getWindow, including its nonrecursive sub-window
    /// override (positive sublayers, self, negative sublayers). The result roots
    /// this same Window/Record through the caller's IME detach decision.
    pub(in crate::window_manager) fn get_window_matching(&self, predicate: &mut dyn FnMut(&WindowState) -> bool)
        -> Result<Option<WindowStateReference>, CallbackFailure> {
        let count = self.with_container(|container| container.children().len());
        if count == 0 {
            return if predicate(self) { Ok(Some(self.self_reference.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.reference())) }
                else { Ok(None) };
        }
        let mut index = count as i32 - 1;
        let mut child = self.configuration_child_at(index as usize)?;
        while index >= 0 && child.sub_layer() >= 0 {
            if predicate(&child) { return Ok(Some(child)); }
            index -= 1;
            if index < 0 { break; }
            child = self.configuration_child_at(index as usize)?;
        }
        if predicate(self) { return Ok(Some(self.self_reference.upgrade()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.reference())); }
        while index >= 0 {
            if predicate(&child) { return Ok(Some(child)); }
            index -= 1;
            if index < 0 { break; }
            child = self.configuration_child_at(index as usize)?;
        }
        Ok(None)
    }

    pub(in crate::window_manager) fn hide_non_system_overlay_windows_when_visible(&self) -> bool {
        self.attributes.private_flags.load(Ordering::Relaxed) & (1 << 19) != 0
            && self.session.can_hide_non_system_overlay_windows
    }

    pub(in crate::window_manager) fn init_app_ops_state(&self) -> Result<(), CallbackFailure> {
        if self.app_op == -1 || !self.is_app_op_visible() {
            return Ok(());
        }
        let service = self.service_for_surface()?;
        let app_ops = service.app_ops_for_window()?;
        let package = self.app_op_package()?;
        let mode = self.start_app_op(&service, &app_ops, package.as_deref(), "init-default-visibility")?;
        if !matches!(mode, MODE_ALLOWED | MODE_DEFAULT) {
            self.set_app_op_visibility(false)?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn reset_app_ops_state(&self) -> Result<(), CallbackFailure> {
        if self.app_op == -1 || !self.is_app_op_visible() {
            return Ok(());
        }
        let app_ops = self.service_for_surface()?.app_ops_for_window()?;
        let package = self.app_op_package()?;
        app_ops.finish_op(self.app_op, self.owner_uid, package.as_deref(), None)
            .map_err(|error| status_to_callback_failure(error.into_status()))
    }

    fn update_app_ops_state_for_window(&self) -> Result<(), CallbackFailure> {
        if self.app_op == -1 { return Ok(()); }
        let service = self.service_for_surface()?;
        let app_ops = service.app_ops_for_window()?;
        let package = self.app_op_package()?;
        let package = package.as_deref();
        if self.is_app_op_visible() {
            let package = package.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let mode = app_ops.unsafe_check_op_no_throw(self.app_op, self.owner_uid, package)
                .map_err(|error| status_to_callback_failure(error.into_status()))?;
            if !matches!(mode, MODE_ALLOWED | MODE_DEFAULT) {
                app_ops.finish_op(self.app_op, self.owner_uid, Some(package), None)
                    .map_err(|error| status_to_callback_failure(error.into_status()))?;
                self.set_app_op_visibility(false)?;
            }
        } else {
            let mode = self.start_app_op(&service, &app_ops, package, "attempt-to-be-visible")?;
            if matches!(mode, MODE_ALLOWED | MODE_DEFAULT) {
                self.set_app_op_visibility(true)?;
            }
        }
        Ok(())
    }

    fn app_op_package(&self) -> Result<Option<String>, CallbackFailure> {
        let package = self.attributes.package_name.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        package.as_deref().map(String::from_utf16).transpose().map_err(CallbackFailure::new)
    }

    fn start_app_op(&self, service: &WindowManagerService, app_ops: &NativeContextAppOpsManager,
        package: Option<&str>, message: &str) -> Result<i32, CallbackFailure> {
        let token = service.context_for_display_content().map_err(CallbackFailure::new)?
            .attribution_source_token();
        app_ops.start_op_no_throw_with_token(&token, self.app_op, self.owner_uid, package,
            true, None, Some(message), 0, -1).map_err(status_to_callback_failure)
    }

    fn is_app_op_visible(&self) -> bool {
        self.fields.lock().as_ref()
            .expect("original WindowState field initializers").app_op_visibility
    }

    fn set_app_op_visibility(&self, visible: bool) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock();
            let fields = fields.as_mut().expect("original WindowState field initializers");
            if fields.app_op_visibility == visible { return Ok(()); }
            fields.app_op_visibility = visible;
        }
        if visible { self.show(true, true)?; } else { self.hide(true, true)?; }
        Ok(())
    }

    pub(in crate::window_manager) fn set_force_hide_non_system_overlay_window_if_needed(&self, hide: bool)
        -> Result<(), CallbackFailure> {
        if self.session.can_add_internal_system_window { return Ok(()); }
        if !crate::window_manager::session::is_system_alert_window_type(self.window_type())
            && self.window_type() != 2005 { return Ok(()); }
        if self.window_type() == 2038
            && self.attributes.private_flags.load(Ordering::Relaxed) & (1 << 3) != 0
            && self.session.can_create_system_application_overlay { return Ok(()); }
        {
            let mut fields = self.fields.lock();
            let fields = fields.as_mut().expect("original WindowState field initializers");
            if fields.force_hide_non_system_overlay_window == hide { return Ok(()); }
            fields.force_hide_non_system_overlay_window = hide;
        }
        if hide { self.hide(true, true)?; } else { self.show(true, true)?; }
        Ok(())
    }

    pub(in crate::window_manager) fn set_hidden_while_suspended(&self, hide: bool)
        -> Result<(), CallbackFailure> {
        if self.owner_can_add_internal_system_window { return Ok(()); }
        if !crate::window_manager::session::is_system_alert_window_type(self.window_type())
            && self.window_type() != 2005 { return Ok(()); }
        {
            let mut fields = self.fields.lock();
            let fields = fields.as_mut().expect("original WindowState field initializers");
            if fields.hidden_while_suspended == hide { return Ok(()); }
            fields.hidden_while_suspended = hide;
        }
        if hide { self.hide(true, true)?; } else { self.show(true, true)?; }
        Ok(())
    }

    fn is_legacy_policy_visible(&self) -> bool {
        self.fields.lock().as_ref()
            .expect("original WindowState field initializers").policy_visibility & 1 != 0
    }

    fn set_policy_visibility_flag(&self, flag: i32, enabled: bool)
        -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock();
            let fields = fields.as_mut().expect("original WindowState field initializers");
            if enabled { fields.policy_visibility |= flag; }
            else { fields.policy_visibility &= !flag; }
        }
        self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .schedule_animation_locked()
    }

    fn show_for_all_users(&self) -> bool {
        if !matches!(self.window_type(), 2039 | 3 | 2021 | 2026 | 2022 | 2009 | 2027
            | 2019 | 2024 | 2002 | 2018 | 2007 | 2001 | 2000 | 2040 | 2041 | 2017
            | 2008 | 2020 | 2037 | 2030 | 2034)
            && self.attributes.private_flags.load(Ordering::Relaxed) & (1 << 4) == 0 {
            return false;
        }
        self.owner_can_add_internal_system_window
    }

    pub(in crate::window_manager) fn show_to_current_user(&self) -> Result<bool, CallbackFailure> {
        let mut top = self.self_reference.upgrade()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.reference();
        while let Some(parent) = top.parent_window() { top = parent.reference(); }
        if top.window_type() < 2000 && top.token.as_activity_record()
            .map(|activity| activity.show_for_all_users_for_task()).transpose()?.unwrap_or(false) {
            let (frame, display) = {
                let fields = top.fields.lock();
                let frames = &fields.as_ref().expect("original WindowState field initializers").window_frames;
                (frames.frame, frames.display_frame)
            };
            if frame.left <= display.left && frame.top <= display.top
                && frame.right >= display.right && frame.bottom >= display.bottom { return Ok(true); }
        }
        if top.show_for_all_users() { return Ok(true); }
        self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .is_user_visible(top.show_user_id)
    }

    pub(in crate::window_manager) fn is_focused(&self) -> Result<bool, CallbackFailure> {
        let display = self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(crate::window_manager::root_window_container::RootDisplayChild::current_focused_window(display.as_ref())
            .as_ref().map_or(false,|current| std::ptr::eq(current.window.as_ref(), self)))
    }

    fn notify_accessibility_window_geometry(&self) -> Result<(), CallbackFailure> {
        let service = self.service_for_surface()?;
        let controller = service.accessibility_controller_for_windows()?;
        if controller.has_callbacks_for_animator() {
            let display = self.display()?.map_or(-1, |display| display.display_id_for_root());
            controller.on_some_window_resized_or_moved_with_calling_uid(
                binder::ThreadState::get_calling_uid() as i32, display)?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn show(&self, mut animate: bool, request_animation: bool)
        -> Result<bool, CallbackFailure> {
        if self.is_legacy_policy_visible() && self.fields.lock().as_ref()
            .expect("original WindowState field initializers").legacy_policy_visibility_after_animation {
            return Ok(false);
        }
        if !self.show_to_current_user()? { return Ok(false); }
        if !self.fields.lock().as_ref()
            .expect("original WindowState field initializers").app_op_visibility { return Ok(false); }
        if self.fields.lock().as_ref()
            .expect("original WindowState field initializers").permanently_hidden { return Ok(false); }
        if self.fields.lock().as_ref()
            .expect("original WindowState field initializers").hidden_while_suspended { return Ok(false); }
        if self.fields.lock().as_ref()
            .expect("original WindowState field initializers").force_hide_non_system_overlay_window { return Ok(false); }
        if animate {
            // Keep the original separate condition scopes and token temporary lifetime.
            #[allow(clippy::if_same_then_else)]
            if !self.token.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .ok_to_animate_for_window()? { animate = false; }
            else if self.is_legacy_policy_visible() && !self.is_animating(1 | 2, -1)? {
                animate = false;
            }
        }
        self.set_policy_visibility_flag(1, true)?;
        self.fields.lock().as_mut()
            .expect("original WindowState field initializers").legacy_policy_visibility_after_animation = true;
        if animate { self.window_animator()?.apply_animation_locked(1, true)?; }
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if request_animation { service.schedule_animation_locked()?; }
        if self.attributes.flags.load(Ordering::Relaxed) & 8 == 0 {
            service.update_focused_window_locked(0, false)?;
        }
        Ok(true)
    }

    fn is_ready_for_display(&self) -> Result<bool, CallbackFailure> {
        let activity = self.token.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if activity.waiting_to_show_for_window()
            && self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .app_transition_is_set_for_record()? { return Ok(false); }
        let parent_and_client_visible = !self.is_parent_window_hidden()
            && self.view_visibility.load(Ordering::Relaxed) == 0 && activity.is_visible();
        let destroying = self.fields.lock()
            .as_ref().expect("original WindowState field initializers").destroying;
        Ok(self.has_surface() && self.visible_by_policy() && !destroying
            && (parent_and_client_visible || self.is_animating(1 | 2, -1)?))
    }

    pub(in crate::window_manager) fn perform_show_locked(&self) -> Result<bool, CallbackFailure> {
        if !self.show_to_current_user()? {
            self.set_policy_visibility_flag(2, false)?;
            return Ok(false);
        }
        let animator = self.window_animator()?;
        if matches!(animator.draw_state(), 3 | 4) {
            if let Some(activity) = self.activity_record()? {
                if self.window_type() != 3 { activity.on_first_window_drawn(self)?; }
                else { activity.on_starting_window_drawn()?; }
            }
        }
        // onFirstWindowDrawn may recurse and change the same animator state.
        if animator.draw_state() != 3 || !self.is_ready_for_display()? { return Ok(false); }
        let service = self.service_for_surface()?;
        service.enable_screen_if_needed_for_placement()?;
        animator.apply_enter_animation_locked()?;
        animator.set_drawn_for_show();
        service.schedule_animation_locked()?;
        let hidden = {
            let mut fields = self.fields.lock();
            let fields = fields.as_mut().expect("original WindowState field initializers");
            let hidden = fields.hidden;
            if hidden { fields.hidden = false; }
            hidden
        };
        if hidden {
            let display = self.display()?;
            let count = self.with_container(|container| container.children().len());
            for index in (0..count).rev() {
                let child = self.configuration_child_at(index)?;
                if child.window_animator()?.has_surface_controller() {
                    child.perform_show_locked()?;
                    if let Some(display) = &display { display.set_layout_needed_for_policy(); }
                }
            }
        }
        Ok(true)
    }

    pub(in crate::window_manager) fn update_reported_visibility(&self,
        results: &Mutex<crate::window_manager::activity_record::UpdateReportedVisibilityResults>)
        -> Result<(), CallbackFailure> {
        let count = self.with_container(|container| container.children().len());
        for index in (0..count).rev() {
            self.configuration_child_at(index)?.update_reported_visibility(results)?;
        }
        let (freezing, destroying) = {
            let fields = self.fields.lock();
            let fields = fields.as_ref().expect("original WindowState field initializers");
            (fields.app_freezing, fields.destroying)
        };
        if freezing || self.view_visibility.load(Ordering::Relaxed) != 0
            || self.window_type() == 3 || destroying { return Ok(()); }
        {
            let mut results = results.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            results.num_interesting = results.num_interesting.wrapping_add(1);
        }
        if self.is_drawn() {
            {
                let mut results = results.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                results.num_drawn = results.num_drawn.wrapping_add(1);
            }
            if !self.is_animating(1 | 2, -1)? {
                let mut results = results.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                results.num_visible = results.num_visible.wrapping_add(1);
            }
            results.lock().unwrap_or_else(std::sync::PoisonError::into_inner).now_gone = false;
        } else if self.is_animating(1 | 2, -1)? {
            results.lock().unwrap_or_else(std::sync::PoisonError::into_inner).now_gone = false;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn hide(&self, mut animate: bool, request_animation: bool)
        -> Result<bool, CallbackFailure> {
        if animate && !self.token.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .ok_to_animate_for_window()? { animate = false; }
        let current = if animate {
            self.fields.lock().as_ref()
                .expect("original WindowState field initializers").legacy_policy_visibility_after_animation
        } else { self.is_legacy_policy_visible() };
        if !current { return Ok(false); }
        if animate {
            self.window_animator()?.apply_animation_locked(2, false)?;
            if !self.is_animating(1 | 2, -1)? { animate = false; }
        }
        self.fields.lock().as_mut()
            .expect("original WindowState field initializers").legacy_policy_visibility_after_animation = false;
        let focused = self.is_focused()?;
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !animate {
            self.set_policy_visibility_flag(1, false)?;
            service.enable_screen_if_needed_for_placement()?;
            if focused { service.set_focus_may_change(true); }
        }
        if request_animation { service.schedule_animation_locked()?; }
        if focused { service.update_focused_window_locked(0, false)?; }
        Ok(true)
    }
    pub(in crate::window_manager) fn hide_permanently(&self) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock();
            let fields = fields.as_mut().expect("original WindowState field initializers");
            if fields.permanently_hidden { return Ok(()); }
            fields.permanently_hidden = true;
        }
        self.hide(true, true)?;
        Ok(())
    }
    pub(in crate::window_manager) fn open_input_channel(self: &Arc<Self>, output: Option<&InputChannel>)
        -> Result<(), CallbackFailure> {
        if self.input_channel.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some() {
            return Err(native_throwable_sdk::illegal_state_message(Some(&
                "Window already has an input channel.".to_utf16_vec())));
        }
        let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let input = service.input_manager_for_display_content().map_err(CallbackFailure::new)?;
        let channel = Arc::new(input.create_input_channel(&self.name())?);
        let previous = self.input_channel.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace(Arc::clone(&channel));
        drop(previous);
        let token = channel.token();
        let previous = std::mem::replace(&mut *self.input_channel_token.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), token.clone());
        drop(previous);
        let previous = self.input_window_handle.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().expect("WindowState input handle initialized before death registration")
            .set_token(token.clone());
        drop(previous);
        service.put_input_window(token, self)?;
        // A copy failure does not undo the preceding channel/map/handle assignments.
        channel.copy_to(output)
    }
    pub(in crate::window_manager) fn dispose_input_channel(&self) -> Result<(), CallbackFailure> {
        let token = self.input_channel_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(token) = token {
            let service = self.service.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            service.input_manager_for_display_content().map_err(CallbackFailure::new)?
                .remove_input_channel(Some(&token))?;
            service.remove_key_interception_info(&token);
            service.remove_input_window(&token);
            let previous = self.input_channel_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
            drop(previous);
        }
        let channel = self.input_channel.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(channel) = channel {
            channel.dispose();
            let previous = self.input_channel.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
            drop(previous);
        }
        let previous = self.input_window_handle.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().expect("same WindowState input handle") .set_token(None);
        drop(previous);
        Ok(())
    }
}

/// java.lang.Math.round(float), folded into this caller with the original bit
/// algorithm (not a double-precision floor or `(a + .5)` approximation).
fn round_float(value: f32) -> i32 {
    let bits = value.to_bits() as i32;
    let exponent = (bits & 0x7f80_0000) >> 23;
    let shift = 149_i32 - exponent;
    if shift & -32 == 0 {
        let mut significand = (bits & 0x007f_ffff) | 0x0080_0000;
        if bits < 0 { significand = -significand; }
        ((significand >> shift) + 1) >> 1
    } else { value as i32 }
}
impl crate::window_manager::root_window_container::RootWindowState for WindowState {
    fn close_system_dialogs_if_surfaced(&self, reason: &[u16]) -> Result<(), CallbackFailure> {
        if !self.has_surface() {
            return Ok(());
        }
        use native_framework::native_binder_death::{failure::status_to_callback_failure,
            is_remote_aidl_exception_status};
        let client = native_framework::native_window_session_client::WindowClient::from_binder(
            self.client.clone()).map_err(status_to_callback_failure)?;
        match client.close_system_dialogs(Some(reason.to_vec())) {
            Ok(()) => Ok(()),
            Err(error) if is_remote_aidl_exception_status(&error) => Ok(()),
            Err(error) => Err(status_to_callback_failure(error)),
        }
    }
    fn can_be_touched_at(&self, x: i32, y: i32, region: &mut Region) -> Result<bool, CallbackFailure> {
        const FLAG_NOT_FOCUSABLE: i32 = 0x08;
        const FLAG_NOT_TOUCHABLE: i32 = 0x10;
        const FLAG_NOT_TOUCH_MODAL: i32 = 0x20;
        let flags = self.attributes.flags.load(Ordering::Relaxed);
        if !self.is_visible() || flags & FLAG_NOT_TOUCHABLE != 0
            || !self.visible_bounds()?.contains_point(x, y) {
            return Ok(false);
        }
        self.touchable_region(region)?;
        Ok(region.contains(x, y) || flags & (FLAG_NOT_FOCUSABLE | FLAG_NOT_TOUCH_MODAL) == 0)
    }

    fn refresh_secure_surface_for_policy(&self) -> Result<(), CallbackFailure> {
        if self.has_surface() {
            self.window_animator()?.set_secure_locked(self.is_secure_locked()?)?;
        }
        Ok(())
    }
    fn retained_window_reference(&self) -> WindowStateReference {
        self.self_reference.upgrade().expect("an actual WindowState visitor retains its allocation")
            .reference()
    }
    fn orientation_container_reference(&self) -> Arc<dyn DisplayAreaObject> {
        self.self_reference.upgrade().expect("an actual WindowState visitor retains its allocation")
    }
    fn legacy_policy_visibility_after_animation(&self) -> bool {
        self.fields.lock().as_ref()
            .expect("original WindowState field initializers").legacy_policy_visibility_after_animation
    }
    fn requested_screen_orientation(&self) -> i32 {
        self.attributes.screen_orientation.load(Ordering::Relaxed)
    }
    fn color_mode(&self) -> i32 { self.attributes.color_mode.load(Ordering::Relaxed) }
    fn has_wallpaper(&self) -> bool {
        self.has_wallpaper_for_window()
    }
    fn can_receive_keys(&self) -> Result<bool, CallbackFailure> {
        WindowState::can_receive_keys(self, false)
    }
    fn session_pid_for_focus(&self) -> i32 { self.session.pid }
    fn activity_for_focus(&self) -> Option<Arc<ActivityRecord>> {
        self.token.upgrade().as_ref().and_then(WindowTokenReference::as_activity_record).cloned()
    }
    fn non_activity_token_for_transition(&self) -> Result<Arc<crate::window_manager::window_token::WindowToken>, CallbackFailure> {
        self.token.upgrade().as_ref().and_then(WindowTokenReference::as_non_activity).cloned()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn session_for_client_lookup(&self) -> &Arc<Session> { &self.session }
    fn remove_if_possible(&self) -> Result<(), CallbackFailure> {
        self.self_reference.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .remove_if_possible()
    }
    fn owning_uid(&self) -> i32 { self.owner_uid }
    fn is_visible(&self) -> bool { WindowState::is_visible(self) }
    fn is_visible_now(&self) -> Result<bool, CallbackFailure> { WindowState::is_visible_now(self) }
    fn window_type(&self) -> i32 { WindowState::window_type(self) }
    fn update_app_ops_state(&self) -> binder::Result<()> {
        self.update_app_ops_state_for_window()
            .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }
    fn owning_package(&self) -> Option<Vec<u16>> {
        self.attributes.package_name.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_deref().map(<[u16]>::to_vec)
    }
    fn set_hidden_while_suspended(&self, hidden: bool) -> binder::Result<()> {
        WindowState::set_hidden_while_suspended(self, hidden)
            .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }
    fn update_for_animator(&self) -> Result<(), CallbackFailure> {
        let animator = self.window_animator()?;
        if animator.draw_state() == 3 {
            let activity = self.activity_record()?;
            if activity.map(|activity| activity.can_show_windows()).transpose()?.unwrap_or(true)
                && self.perform_show_locked()? {
                self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .add_pending_layout_changes(8);
            }
        }
        Ok(())
    }
    fn belongs_to_activity_token(&self, activity: &ActivityRecord) -> bool {
        self.token.upgrade().as_ref().and_then(WindowTokenReference::as_activity_record)
            .map_or(false,|token| std::ptr::eq(token.as_ref(), activity))
    }
    fn freeze_insets_state(&self) -> Result<(), CallbackFailure> {
        WindowState::freeze_insets_state(self)
    }
    fn clear_frozen_insets_state(&self) -> Result<(), CallbackFailure> {
        WindowState::clear_frozen_insets_state(self)
    }
}

impl MagnificationContainer for WindowState {
    fn surface_for_magnification(&self) -> Option<Arc<SurfaceControl>> { self.surface_control() }
    fn magnification_children(&self) -> Result<Vec<Arc<dyn DisplayAreaObject>>, CallbackFailure> {
        self.animation_children()
    }
    fn magnification_state(&self)
        -> Result<((i32, i32), Option<Arc<native_framework::native_magnification_spec::MagnificationSpec>>), CallbackFailure> {
        Ok(self.with_container(|container| container.magnification_state()))
    }
    fn replace_magnification_spec(&self,
        specification: Option<Arc<native_framework::native_magnification_spec::MagnificationSpec>>)
        -> Result<Option<Arc<native_framework::native_magnification_spec::MagnificationSpec>>, CallbackFailure> {
        Ok(self.with_container(|container| container.replace_magnification_spec(specification)))
    }
    fn should_magnify(&self) -> Result<bool, CallbackFailure> {
        if matches!(self.window_type(), 2039 | 2011 | 2012 | 2027 | 2019 | 2024) {
            return Ok(false);
        }
        Ok(self.attributes.private_flags.load(Ordering::Relaxed) & (1 << 22) == 0)
    }
}
impl DisplayAreaObject for WindowState {
    fn on_animation_finished(&self, kind: i32,
        animation: Option<&dyn crate::window_manager::display_area::SurfaceAnimationAdapter>) -> Result<(), CallbackFailure> {
        let mut index = 0;
        loop {
            let source = self.with_container(|container| container.animation_source_at(index));
            let Some(source) = source else { break; };
            source.on_animation_finished(kind, animation)?;
            index += 1;
        }
        let retired = self.with_container(|container| container.clear_animation_sources());
        drop(retired);
        if let Some(display) = self.display()? { display.on_container_animation_finished(self, kind)?; }
        self.service_for_surface()?.on_container_animation_finished()?;
        self.with_container(|container| container.set_needs_z_boost(false));
        self.window_animator()?.on_animation_finished()
    }
    fn on_merged_configuration_for_parent(&self) -> Result<(), CallbackFailure> {
        self.on_merged_window_configuration_changed()
    }
    fn has_content_to_display(&self) -> Result<bool, CallbackFailure> {
        let freezing = self.fields.lock()
            .as_ref().expect("original WindowState field initializers").app_freezing;
        if !freezing && self.is_drawn() && (self.view_visibility.load(Ordering::Relaxed) == 0
            || (self.is_animating(1 | 2, -1)? && !self.display()?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .app_transition_for_launch()?.is_transition_set())) { return Ok(true); }
        crate::window_manager::display_area::container_has_content_to_display(self)
    }
    fn reset_drag_resizing_change_reported(&self) -> Result<(), CallbackFailure> {
        self.fields.lock().as_mut()
            .expect("original WindowState field initializers").drag_resizing_change_reported = false;
        let count = self.with_container(|container| container.children().len());
        for index in (0..count).rev() {
            self.configuration_child_at(index)?.reset_drag_resizing_change_reported()?;
        }
        Ok(())
    }
    fn local_insets_sources(&self)
        -> Result<Option<crate::window_manager::display_area::LocalInsetsSources>, CallbackFailure> {
        Ok(self.with_container(|container| container.local_insets_sources()))
    }
    fn update_above_insets_state(&self, above: &Arc<Mutex<InsetsState>>,
        from_parent: Option<crate::window_manager::display_area::LocalInsetsSources>,
        changed: &mut Vec<WindowStateReference>) -> Result<(), CallbackFailure> {
        WindowState::update_above_insets_state(self, above, from_parent, changed)
    }
    fn tree_weight(&self) -> Result<i32, CallbackFailure> { WindowState::tree_weight(self) }
    fn adjust_local_tree_weight(&self, delta: i32) -> Result<(), CallbackFailure> {
        WindowState::adjust_local_tree_weight(self, delta)
    }
    fn layer_state(&self) -> Result<crate::window_manager::display_area::ContainerLayerState, CallbackFailure> {
        Ok(self.with_container(|container| container.layer_state()))
    }
    fn commit_layer(&self, layer: i32) -> Result<Option<Arc<SurfaceControl>>, CallbackFailure> {
        Ok(self.with_container(|container| container.commit_layer(layer)))
    }
    fn needs_z_boost(&self) -> Result<bool, CallbackFailure> {
        self.needs_z_boost_for_window()
    }
    fn assign_layer(&self, transaction: &mut Transaction, layer: i32)
        -> Result<(), CallbackFailure> {
        self.assign_window_layer(transaction, layer)
    }
    fn assign_child_layers(&self, transaction: &mut Transaction) -> Result<(), CallbackFailure> {
        self.assign_window_child_layers(transaction)
    }
    fn is_self_animating(&self, flags: i32, types: i32) -> Result<bool, CallbackFailure> {
        WindowState::is_self_animating(self, flags, types)
    }
    // Original override: a window kept for its exit animation (mRemoveOnExit) is removed
    // once no window animation (ANIMATION_TYPE_WINDOW_ANIMATION) runs on it.
    fn handle_complete_deferred_removal(self: Arc<Self>) -> Result<bool, CallbackFailure> {
        let remove_on_exit = self.fields.lock()
            .as_ref().expect("original WindowState field initializers").remove_on_exit;
        if remove_on_exit && !WindowState::is_self_animating(&self, 0, 16)? {
            self.fields.lock()
                .as_mut().expect("original WindowState field initializers").remove_on_exit = false;
            self.remove_immediately()?;
        }
        crate::window_manager::display_area::complete_children_deferred_removal(&|index| self.animation_child_at(index))
    }
    fn animation_children(&self) -> Result<Vec<Arc<dyn DisplayAreaObject>>, CallbackFailure> {
        WindowState::animation_children(self)
    }
    fn animation_child_at(&self, index: usize)
        -> Result<(Option<Arc<dyn DisplayAreaObject>>, usize), CallbackFailure> {
        Ok(self.with_container(|container| crate::window_manager::display_area::child_at(container.children(), index)))
    }
    fn prepare_surfaces(&self) -> Result<(), CallbackFailure> { self.prepare_window_surfaces() }
    fn send_app_visibility_to_clients(&self) -> Result<(), CallbackFailure> {
        self.send_window_app_visibility_to_clients()
    }
    fn for_all_windows_top_to_bottom(&self,
        callback: &mut dyn FnMut(&dyn crate::window_manager::root_window_container::RootWindowState)
            -> Result<bool, CallbackFailure>) -> Result<bool, CallbackFailure> {
        self.for_all_window_states(&mut |window| callback(window), true)
    }
    fn for_all_windows_bottom_to_top(&self,
        callback: &mut dyn FnMut(&dyn crate::window_manager::root_window_container::RootWindowState)
            -> Result<bool, CallbackFailure>) -> Result<bool, CallbackFailure> {
        self.for_all_window_states(&mut |window| callback(window), false)
    }
    fn is_attached(&self) -> Result<bool, CallbackFailure> { WindowState::is_attached(self) }
    fn is_focusable(&self) -> Result<bool, CallbackFailure> { WindowState::is_focusable(self) }
    fn orientation_for_parent(&self, candidate: i32) -> Result<i32, CallbackFailure> {
        crate::window_manager::display_area::container_orientation(candidate,
            || self.provides_orientation_for_parent(), |read| {
                self.with_container(|container| read(container));
                Ok(())
            })
    }
    fn provides_orientation_for_parent(&self) -> Result<bool, CallbackFailure> {
        Ok(self.window_type() == 3)
    }
    fn last_orientation_source(self: Arc<Self>)
        -> Result<Option<Arc<dyn DisplayAreaObject>>, CallbackFailure> {
        let source = self.with_container(|container| container.orientation_source());
        crate::window_manager::display_area::deepest_orientation_source(self, source)
    }
    fn show_wallpaper(&self) -> Result<bool, String> {
        if !self.is_visible_requested() { return Ok(false); }
        let multi_window = self.with_container(|container| container.full_configuration().window.windowing_mode);
        Ok(matches!(multi_window, 0 | 1)
            && crate::window_manager::root_window_container::RootWindowState::has_wallpaper(self))
    }
    fn visible_requested(&self) -> Result<bool, String> { Ok(self.is_visible_requested()) }
    fn as_window_state(&self) -> Option<&dyn crate::window_manager::root_window_container::RootWindowState> {
        Some(self)
    }
    fn area_name(&self) -> Vec<u16> { self.name() }
    fn area_type(&self) -> Result<crate::window_manager::display_area::DisplayAreaType, CallbackFailure> {
        // DisplayArea.Type.typeOf accepts WindowTokens, Tasks and DisplayAreas.
        // A WindowState remains an unknown container, regardless of its layer.
        Err(crate::window_manager::display_area::unknown_display_area_container(&self.description_utf16()))
    }
    fn surface_control(&self) -> Option<Arc<SurfaceControl>> { WindowState::surface_control(self) }
    fn pending_transaction(&self) -> Result<Arc<Mutex<Option<Transaction>>>, CallbackFailure> {
        self.pending_transaction_for_window()
    }
    fn set_surface_control(&self, surface: Arc<SurfaceControl>) {
        let previous = std::mem::replace(&mut *self.surface_control.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), Some(surface));
        drop(previous);
    }
    fn has_parent(&self) -> bool { self.parent_for_ordering().is_some() }
    fn parent_for_ordering(&self) -> Option<AreaParent> { WindowState::parent_for_ordering(self) }
    fn window_configuration_for_ordering(&self)
        -> Result<native_framework::WindowConfiguration, CallbackFailure> {
        Ok(self.configuration_for_window()?.window)
    }
    fn set_parent(&self, parent: AreaParent) -> Result<(), CallbackFailure> {
        self.self_reference.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .set_window_parent(Some(parent))
    }
    fn on_display_changed(&self, display: &Arc<DisplayContent>)
        -> Result<(), CallbackFailure> {
        // WindowState's actual override merges into that same DisplayContent itself.
        self.on_display_changed_for_window(Some(display))
    }
    fn update_organizers(&self) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_configuration_changed(&self, parent_full: &dyn ConfigurationFieldAccess)
        -> Result<(), CallbackFailure> {
        self.on_window_configuration_changed(parent_full)
    }
}
extern "C" { fn getpid() -> i32; }


impl configuration_phase::ConfigurationContainerFieldAccess for WindowStateReference {
    fn with_configuration_container_fields(&self,
        visit: &mut dyn FnMut(&mut crate::window_manager::root_window_container::ConfigurationContainerState))
        -> Result<(), CallbackFailure> {
        configuration_phase::ConfigurationContainerFieldAccess::with_configuration_container_fields(
            self.window.as_ref(), visit)
    }
}

impl crate::window_manager::root_window_container::configuration_container::ConfigurationContainerFieldAccess for WindowState {
    fn with_configuration_container_fields(&self,visit:&mut dyn FnMut(&mut crate::window_manager::root_window_container::ConfigurationContainerState))->Result<(),CallbackFailure>{
        let visited={let mut storage=self.fields.lock();
            if let Some(fields)=storage.as_mut(){visit(fields.container.configuration_container_fields());true}else{false}};
        if visited{Ok(())}else{Err(native_throwable_sdk::null_pointer_failure())}
    }
}

impl WindowState {
    pub(in crate::window_manager) fn is_descendant_of_task_display_area(&self,area:&Arc<crate::window_manager::display_area::TaskDisplayArea>)
        ->Result<bool,CallbackFailure>{
        let mut parent=self.parent_for_ordering();
        while let Some(current)=parent{
            if let AreaParent::TaskDisplayArea(value)=&current{
                if Arc::ptr_eq(&value.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?,area){return Ok(true);}
            }
            parent=current.parent_for_input()?;
        }
        Ok(false)
    }
    /// WindowState's original InputTarget override is empty; EmbeddedWindow is a separate owner.
    pub(in crate::window_manager) fn handle_tap_outside_focus_outside_self(&self) {}
}
