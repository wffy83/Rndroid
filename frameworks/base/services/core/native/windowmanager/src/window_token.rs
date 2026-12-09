// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! WindowToken superclass state and the original non-Activity token allocation.

#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::window_manager::root_window_container::configuration_container::{ConfigurationContainerFieldAccess,ConfigurationContainerMember,
    ConfigurationContainerMemberFields,apply_merged_parent,dispatch_configuration_listeners,read_configuration};
use native_framework::native_configuration::ConfigurationFieldAccess;
use crate::window_manager::display_area::{WindowContainerState, DisplayAreaObject, AreaParent, MagnificationContainer,
    ContainerLayerState, LocalInsetsSources, DisplayAreaType, WindowContainerRemovalListener};
use crate::window_manager::wms_instance::WindowManagerService;
use binder::SpIBinder;
use crate::native_activity_task_manager::ActivityTaskManagerAuthority;
use native_framework::native_window_container_token_client::WindowContainerIdentity;
use std::sync::{Arc, Mutex, Weak, atomic::{AtomicBool, Ordering}};
use crate::window_manager::activity_record::ActivityRecord;
use crate::window_manager::display_frames::DisplayFrames;
use native_framework::native_configuration::Configuration;
use native_framework::native_display_info::DisplayInfo;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_surface_control_client::{SurfaceControl, Transaction};
use crate::window_manager::display_content::DisplayContent;
use crate::window_manager::display_area::PendingTransactionLease;
mod fixed_rotation;
pub(in crate::window_manager) use fixed_rotation::merge_rotated_override;

pub(in crate::window_manager) fn window_binder_diagnostic_text(binder: &SpIBinder)
    -> Result<Vec<u16>, CallbackFailure> {
    use native_framework::native_window_session_client::IWindow;

    if let Some(text) = native_framework::native_binder_death::binder_proxy_object_to_string_utf16(binder) {
        return Ok(text);
    }
    if native_framework::native_framework_binder::is_original_plain_binder(binder) {
        return Ok(unsafe { native_framework::native_binder_death::plain_binder_object_to_string_utf16(binder) });
    }
    // Same-process dialogs use their actual IWindow Stub as the implicit token.
    // Recover that typed local receiver through the generated Binder class.
    if let Ok(window) = binder.clone().into_interface::<dyn IWindow>() {
        return window.object_to_string_utf16(None);
    }
    Err(crate::window_manager::display_area::ordering_failure(
        "Window local Binder subclass virtual toString is not paired"))
}

/// Original WindowToken.FixedRotationTransformState. The same state is shared by
/// associated tokens; its back-list is not an independent owner of those tokens.
/// Publication/finish must keep the real token roots for their complete callback.
pub(in crate::window_manager) struct FixedRotationTransformState {
    pub(in crate::window_manager) display_info: DisplayInfo,
    pub(in crate::window_manager) display_frames: Arc<DisplayFrames>,
    pub(in crate::window_manager) rotated_override_configuration: Configuration,
    pub(in crate::window_manager) associated_tokens: Vec<WeakWindowTokenReference>,
    pub(in crate::window_manager) is_transforming: bool,
}

/// A WindowToken's one inherited WindowContainer and constructor fields.
/// ActivityRecord passes its own plain-Binder Token; this is not a
/// WindowContainer RemoteToken or a new token authority.
pub(in crate::window_manager) struct WindowTokenState {
    pub(in crate::window_manager) container: WindowContainerState,
    pub(in crate::window_manager) token: SpIBinder,
    pub(in crate::window_manager) window_type: i32,
    pub(in crate::window_manager) persist_on_empty: bool,
    pub(in crate::window_manager) owner_can_manage_app_tokens: bool,
    pub(in crate::window_manager) rounded_corner_overlay: bool,
    pub(in crate::window_manager) from_client_token: bool,
    pub(in crate::window_manager) client_visible: bool,
    pub(in crate::window_manager) paused: bool,
    pub(in crate::window_manager) fixed_rotation_transform_state: Option<Arc<Mutex<FixedRotationTransformState>>>,
    fixed_rotation_transform_leash: Option<Arc<SurfaceControl>>,
    pub(in crate::window_manager) options: Option<native_framework::native_bundle_object::BundleReference>,
}

impl WindowTokenState {
    /// Original WindowToken constructor with a null DisplayContent does not
    /// register itself with a display. The Task parent is attached later.
    pub(in crate::window_manager) fn new_activity<T: WindowContainerIdentity>(owner: &Arc<T>,
        service: &Arc<WindowManagerService>, atm: &ActivityTaskManagerAuthority,
        token: SpIBinder, window_type: i32) -> Self {
        Self { container: WindowContainerState::new(owner, service, atm), token,
            window_type, persist_on_empty: true,
            owner_can_manage_app_tokens: false, rounded_corner_overlay: false,
            from_client_token: false, client_visible: false, paused: false,
            fixed_rotation_transform_state: None, fixed_rotation_transform_leash: None, options: None }
    }

    pub(in crate::window_manager) fn set_client_visible(&mut self, visible: bool) {
        self.client_visible = visible;
    }

    /// ActivityRecord's early setOrientation runs before Task.addChild establishes a parent.
    pub(in crate::window_manager) fn set_initial_orientation(&mut self, orientation: i32)
        -> Result<(), &'static str> {
        self.container.set_unparented_orientation(orientation)
    }
}

/// Strong class view of the original WindowState.mToken. ActivityRecord contains
/// its own WindowToken superclass; a wallpaper/system token is another allocation.
/// This enum owns no fields, registry or alternate token identity.
#[derive(Clone)]
pub(in crate::window_manager) enum WindowTokenReference {
    Activity(Arc<ActivityRecord>),
    Token(Arc<WindowToken>),
}
#[derive(Clone)]
pub(in crate::window_manager) enum WeakWindowTokenReference {
    Activity(Weak<ActivityRecord>),
    Token(Weak<WindowToken>),
}
impl WeakWindowTokenReference {
    pub(in crate::window_manager) fn upgrade(&self) -> Option<WindowTokenReference> {
        match self {
            Self::Activity(token) => token.upgrade().map(WindowTokenReference::Activity),
            Self::Token(token) => token.upgrade().map(WindowTokenReference::Token),
        }
    }
}
impl WindowTokenReference {
    pub(in crate::window_manager) fn from_container(container: Arc<dyn DisplayAreaObject>) -> Option<Self> {
        if let Some(activity) = Arc::clone(&container).as_activity_record() {
            return Some(Self::Activity(activity));
        }
        container.as_non_activity_window_token().map(Self::Token)
    }
    pub(in crate::window_manager) fn container_identity(&self) -> &dyn WindowContainerIdentity {
        match self {
            Self::Activity(activity) => activity.as_ref(),
            Self::Token(token) => token.as_ref(),
        }
    }
    pub(in crate::window_manager) fn name_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        match self {
            Self::Activity(activity) => Ok(activity.diagnostic_string()?.to_utf16_vec()),
            Self::Token(token) => token.diagnostic_name(),
        }
    }
    pub(in crate::window_manager) fn register_window_container_listener<T>(&self, listener: Arc<T>)
        -> Result<(), CallbackFailure> where T: WindowContainerRemovalListener + 'static {
        match self {
            Self::Activity(activity) => activity.register_window_container_listener(listener),
            Self::Token(token) => token.register_window_container_listener(listener),
        }
    }
    pub(in crate::window_manager) fn unregister_window_container_listener<T>(&self, listener: &Arc<T>)
        -> Result<(), CallbackFailure> where T: WindowContainerRemovalListener + 'static {
        match self {
            Self::Activity(activity) => activity.unregister_window_container_listener(listener),
            Self::Token(token) => token.unregister_window_container_listener(listener),
        }
    }
    pub(in crate::window_manager) fn window_token_empty_and_nonpersistent(&self) -> Result<bool, CallbackFailure> {
        self.with_state(|state| state.container.children().is_empty() && !state.persist_on_empty)
    }
    pub(in crate::window_manager) fn remove_immediately_for_empty_window_token(&self) -> Result<(), CallbackFailure> {
        match self {
            Self::Activity(activity) => activity.remove_immediately_for_empty_window_token(),
            Self::Token(token) => token.remove_immediately(),
        }
    }
    pub(in crate::window_manager) fn downgrade(&self) -> WeakWindowTokenReference {
        match self {
            Self::Activity(token) => WeakWindowTokenReference::Activity(Arc::downgrade(token)),
            Self::Token(token) => WeakWindowTokenReference::Token(Arc::downgrade(token)),
        }
    }
    pub(in crate::window_manager) fn as_activity_record(&self) -> Option<&Arc<ActivityRecord>> {
        match self { Self::Activity(activity) => Some(activity), Self::Token(_) => None }
    }
    pub(in crate::window_manager) fn as_non_activity(&self) -> Option<&Arc<WindowToken>> {
        match self { Self::Token(token) => Some(token), Self::Activity(_) => None }
    }
    // Closure is strictly a same-owner field borrow. It must not call another
    // owner, invoke a callback or release an escaping root while the guard lives.
    pub(in crate::window_manager) fn with_state<R>(&self, read: impl FnOnce(&mut WindowTokenState) -> R)
        -> Result<R, CallbackFailure> {
        match self {
            Self::Activity(activity) => {
                let mut fields = activity.window_token.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                Ok(read(fields.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?))
            }
            Self::Token(token) => token.fields(read),
        }
    }
    pub(in crate::window_manager) fn same_object(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Activity(first), Self::Activity(second)) => Arc::ptr_eq(first, second),
            (Self::Token(first), Self::Token(second)) => Arc::ptr_eq(first, second),
            _ => false,
        }
    }
    pub(in crate::window_manager) fn parent_binding(&self) -> AreaParent {
        match self {
            Self::Activity(activity) => AreaParent::ActivityRecord(Arc::downgrade(activity)),
            Self::Token(token) => AreaParent::WindowToken(Arc::downgrade(token)),
        }
    }
    pub(in crate::window_manager) fn binder(&self) -> Result<SpIBinder, CallbackFailure> {
        self.with_state(|state| state.token.clone())
    }
    pub(in crate::window_manager) fn display(&self) -> Result<Option<Arc<DisplayContent>>, CallbackFailure> {
        match self {
            Self::Activity(activity) => activity.display_for_record_nullable(),
            Self::Token(token) => token.display(),
        }
    }
    pub(in crate::window_manager) fn is_client_visible(&self) -> Result<bool, CallbackFailure> {
        match self {
            Self::Activity(activity) => activity.is_client_visible(),
            Self::Token(token) => token.fields(|state| state.client_visible),
        }
    }
    pub(in crate::window_manager) fn is_visible_requested(&self) -> bool {
        match self {
            Self::Activity(activity) => activity.is_visible_requested(),
            Self::Token(token) => token.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().expect("constructed WindowToken superclass").container.visible_requested(),
        }
    }
    pub(in crate::window_manager) fn is_visible(&self) -> bool {
        match self {
            Self::Activity(activity) => activity.is_visible(),
            Self::Token(token) => token.is_visible(),
        }
    }
    pub(in crate::window_manager) fn needs_z_boost(&self) -> Result<bool, CallbackFailure> {
        match self {
            Self::Activity(activity) => activity.needs_z_boost(),
            Self::Token(token) => token.needs_z_boost(),
        }
    }
    pub(in crate::window_manager) fn bounds_for_window(&self) -> Result<native_framework::native_rect::Rect, CallbackFailure> {
        match self {
            Self::Activity(activity) => activity.bounds_for_window(),
            Self::Token(token) => Ok(token.configuration_pair()?.0.window.bounds),
        }
    }
    pub(in crate::window_manager) fn ok_to_animate_for_window(&self) -> Result<bool, CallbackFailure> {
        match self {
            Self::Activity(activity) => activity.ok_to_animate_for_window(),
            Self::Token(token) => token.display()?.map_or(Ok(false), |display|
                display.ok_to_animate_for_activity(false, false)),
        }
    }
    pub(in crate::window_manager) fn add_window(&self, window: &crate::window_manager::window_state::WindowStateReference)
        -> Result<(), CallbackFailure> {
        match self {
            Self::Activity(activity) => activity.add_window(window),
            Self::Token(token) => token.add_window(window),
        }
    }
    pub(in crate::window_manager) fn is_animating(&self, flags: i32, types: i32) -> Result<bool, CallbackFailure> {
        match self {
            Self::Activity(activity) => activity.is_animating(flags, types),
            Self::Token(token) => token.is_animating(flags, types),
        }
    }
    pub(in crate::window_manager) fn for_all_windows_top_to_bottom(&self, callback: &mut dyn FnMut(
        &dyn crate::window_manager::root_window_container::RootWindowState) -> Result<bool, CallbackFailure>)
        -> Result<bool, CallbackFailure> {
        match self {
            Self::Activity(activity) => activity.for_all_windows_top_to_bottom(callback),
            Self::Token(token) => token.for_all_windows_top_to_bottom(callback),
        }
    }
    pub(in crate::window_manager) fn waiting_to_show_for_window(&self) -> bool {
        match self {
            Self::Activity(activity) => activity.waiting_to_show_for_window(),
            Self::Token(token) => token.waiting_to_show.load(Ordering::Relaxed),
        }
    }
    pub(in crate::window_manager) fn token_paused_for_input(&self) -> Result<bool, CallbackFailure> {
        match self {
            Self::Activity(activity) => activity.token_paused_for_input(),
            Self::Token(token) => token.fields(|state| state.paused),
        }
    }
    pub(in crate::window_manager) fn set_token_paused_for_input(&self, paused: bool) -> Result<bool, CallbackFailure> {
        match self {
            Self::Activity(activity) => activity.set_token_paused_for_input(paused)
                .map_err(crate::window_manager::display_area::ordering_failure),
            Self::Token(token) => token.fields(|state| {
                let changed = state.paused != paused;
                state.paused = paused;
                changed
            }),
        }
    }
    pub(in crate::window_manager) fn has_size_compat_bounds(&self) -> bool {
        self.as_activity_record().map_or(false, |activity| activity.has_size_compat_bounds())
    }
    pub(in crate::window_manager) fn compat_scale_for_window(&self) -> Result<f32, CallbackFailure> {
        match self {
            Self::Activity(activity) => activity.compat_scale_for_window(),
            Self::Token(token) => Ok(token.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .compatible_screen_scale_for_window()),
        }
    }
    pub(in crate::window_manager) fn fixed_rotation_transform_state(&self)
        -> Result<Option<Arc<Mutex<FixedRotationTransformState>>>, CallbackFailure> {
        match self {
            Self::Activity(activity) => activity.fixed_rotation_transform_state(),
            Self::Token(token) => token.fields(|state| state.fixed_rotation_transform_state.clone()),
        }
    }
    pub(in crate::window_manager) fn fixed_rotation_transform_insets_state(&self)
        -> Result<Option<Arc<Mutex<native_framework::InsetsState>>>, CallbackFailure> {
        self.with_active_fixed_rotation(|state| state.display_frames.insets_state())
    }
}

/// Original non-Activity WindowToken allocation. DC's token map and the Tokens child list
/// retain this same complete object; neither stores a copied token or a separate registry.
pub(in crate::window_manager) struct WindowToken {
    sync_owner: Weak<Self>,
    object_hash: std::sync::atomic::AtomicI32,
    state: Mutex<Option<WindowTokenState>>,
    parent: Mutex<Option<AreaParent>>,
    surface: Mutex<Option<Arc<SurfaceControl>>>,
    listeners: Mutex<Vec<Arc<dyn WindowContainerRemovalListener>>>,
    string_name: Mutex<Option<Vec<u16>>>,
    pub(super) waiting_to_show: AtomicBool,
    // The actual WallpaperWindowToken constructor supplies its own subclass fields.
    // Ordinary/IME tokens never acquire this class merely from a window-type query.
    pub(super) wallpaper: Option<crate::window_manager::wallpaper_window_token::WallpaperFields>,
}
impl WindowContainerIdentity for WindowToken {
    fn object_to_string_for_remote_token(&self)->Result<Vec<u16>,CallbackFailure>{self.diagnostic_name()}
}

impl crate::native_activity_task_manager::ActivityTaskTransitionParticipant for WindowToken {
    fn transition_identity(&self) -> usize { self as *const Self as usize }

    fn transition_display_id(&self) -> Result<i32, CallbackFailure> {
        Ok(self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.display_id_for_root())
    }

    fn transition_contains(&self, identity: usize) -> Result<bool, CallbackFailure> {
        crate::window_manager::transition_participants::contains(self, identity)
    }

    fn transition_promotion_parent(&self)
        -> Result<Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskTransitionParticipant>>, CallbackFailure> {
        Ok(None)
    }

    fn transition_surface_state(&self)
        -> Result<crate::native_activity_task_manager::TransitionSurfaceState, CallbackFailure> {
        let (position, visible) = self.fields(|state|
            (crate::window_manager::transition_participants::position(&mut state.container), state.container.visible_requested()))?;
        let mut state = crate::window_manager::transition_participants::surface_state(self, position, visible)?;
        if self.is_wallpaper_token() { state.flags |= 1 << 1; } // FLAG_IS_WALLPAPER
        if self.window_type()? == 2011 { state.flags |= 1 << 8; } // FLAG_IS_INPUT_METHOD
        Ok(state)
    }

    fn transition_sync_member(&self)
        -> Result<Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskSyncMember>>, CallbackFailure> {
        Ok(Some(self.sync_owner.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?))
    }

    fn fixed_rotation_animation_surface(&self, transaction: &mut Transaction)
        -> Result<Option<Arc<SurfaceControl>>, CallbackFailure> {
        let token = self.sync_owner.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        WindowTokenReference::Token(token).get_or_create_fixed_rotation_leash(transaction)
    }

    fn commit_transition_visibility(&self, visible: bool) -> Result<(), CallbackFailure> {
        if self.is_wallpaper_token() && self.fields(|state| state.container.visible_requested())? == visible {
            self.waiting_to_show.store(false, Ordering::Relaxed);
            self.commit_wallpaper_visibility(visible)?;
        }
        Ok(())
    }
}

pub(in crate::window_manager) struct WindowTokenOptions {
    pub(in crate::window_manager) persist_on_empty: bool,
    pub(in crate::window_manager) owner_can_manage_app_tokens: bool,
    pub(in crate::window_manager) rounded_corner_overlay: bool,
    pub(in crate::window_manager) from_client_token: bool,
    pub(in crate::window_manager) options: Option<native_framework::native_bundle_object::BundleReference>,
}

impl WindowTokenOptions {
    pub(in crate::window_manager) fn registered(options: Option<&native_framework::native_bundle_object::BundleReference>) -> Self {
        Self {
            persist_on_empty: true,
            owner_can_manage_app_tokens: true,
            rounded_corner_overlay: false,
            from_client_token: false,
            options: options.cloned(),
        }
    }
}

impl WindowToken {
    pub(super) fn fields<T>(&self, read: impl FnOnce(&mut WindowTokenState) -> T) -> Result<T, CallbackFailure> {
        let mut fields = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.is_none(){drop(fields);return Err(native_throwable_sdk::null_pointer_failure());}
        Ok(read(fields.as_mut().expect("checked original WindowToken fields")))
    }
    pub(in crate::window_manager) fn new(service: &Arc<WindowManagerService>, atm: &ActivityTaskManagerAuthority,
        token: SpIBinder, window_type: i32, display: &Arc<DisplayContent>,
        options: WindowTokenOptions)
        -> Result<Arc<Self>, CallbackFailure> {
        Self::construct(service, atm, token, window_type, display, options, None)
    }
    #[allow(clippy::too_many_arguments)] // Original WindowToken superclass constructor fields.
    pub(super) fn construct(service: &Arc<WindowManagerService>, atm: &ActivityTaskManagerAuthority,
        token: SpIBinder, window_type: i32, display: &Arc<DisplayContent>,
        options: WindowTokenOptions,
        wallpaper: Option<crate::window_manager::wallpaper_window_token::WallpaperFields>)
        -> Result<Arc<Self>, CallbackFailure> {
        let implicit = !options.persist_on_empty;
        let owner = Arc::new_cyclic(|owner| Self { sync_owner: owner.clone(), object_hash: std::sync::atomic::AtomicI32::new(0), state: Mutex::new(None), parent: Mutex::new(None),
            surface: Mutex::new(None), listeners: Mutex::new(Vec::new()),
            string_name: Mutex::new(None), waiting_to_show: AtomicBool::new(false), wallpaper });
        let superclass = WindowTokenState {
            container: WindowContainerState::new(&owner, service, atm), token,
            window_type, persist_on_empty: options.persist_on_empty,
            owner_can_manage_app_tokens: options.owner_can_manage_app_tokens,
            rounded_corner_overlay: options.rounded_corner_overlay,
            from_client_token: options.from_client_token, client_visible: false,
            paused: false, fixed_rotation_transform_state: None, fixed_rotation_transform_leash: None,
            options: options.options,
        };
        *owner.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(superclass);
        if let Err(failure) = display.add_non_activity_window_token(&owner) {
            if implicit {
                if let Err(cleanup) = owner.remove_empty_after_add_failure() {
                    native_framework::native_log_output::warning_record(
                        native_framework::native_log_output::SYSTEM, "WindowManager",
                        &format!("Unable to undo system bar token attachment: {cleanup}"));
                }
            }
            return Err(failure);
        }
        Ok(owner)
    }
    pub(super) fn set_wallpaper_fullscreen(&self) -> Result<(), CallbackFailure> {
        use crate::window_manager::root_window_container::configuration_container::{prepare_requests_temporary,update_requested_override_from_fields};
        prepare_requests_temporary(self)?;
        let source=ConfigurationContainerMemberFields::new(self,ConfigurationContainerMember::RequestsTemporary);
        source.with_configuration_fields(&mut|fields|fields.window.windowing_mode=1)?;
        update_requested_override_from_fields(self,&source,&mut||Ok(false))?;
        let parent = self.parent_for_ordering().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let full=parent.configuration_source_for_tree(ConfigurationContainerMember::Full)?;
        self.on_configuration_changed(&full)
    }
    pub(in crate::window_manager) fn binder(&self) -> Result<SpIBinder, CallbackFailure> { self.fields(|state| state.token.clone()) }
    pub(super) fn binder_diagnostic_text(&self) -> Result<Vec<u16>, CallbackFailure> {
        window_binder_diagnostic_text(&self.binder()?)
    }
    pub(in crate::window_manager) fn diagnostic_name(&self) -> Result<Vec<u16>, CallbackFailure> {
        if let Some(name) = self.string_name.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone() {
            return Ok(name);
        }
        let identity = native_core_oj::native_java_lang_object::identity_hash_code(&self.object_hash);
        let mut name: Vec<u16> = if self.is_wallpaper_token() {
            format!("WallpaperWindowToken{{{identity:x} token=")
        } else {
            format!("WindowToken{{{identity:x} type={} ", self.window_type()?)
        }.to_utf16_vec();
        name.extend(self.binder_diagnostic_text()?);
        name.push(u16::from(b'}'));
        *self.string_name.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(name.clone());
        Ok(name)
    }
    pub(in crate::window_manager) fn window_type(&self) -> Result<i32, CallbackFailure> { self.fields(|state| state.window_type) }
    pub(in crate::window_manager) fn animation_identity_hash(&self) -> i32 {
        native_core_oj::native_java_lang_object::identity_hash_code(&self.object_hash)
    }
    pub(in crate::window_manager) fn window_layer_from_type(&self) -> Result<i32, CallbackFailure> {
        let (service, window_type, can_manage, rounded) = self.fields(|state| (
            state.container.animation_service(), state.window_type,
            state.owner_can_manage_app_tokens, state.rounded_corner_overlay))?;
        Ok(service.map_err(crate::window_manager::display_area::ordering_failure)?
            .policy_for_display_content().map_err(CallbackFailure::new)?
            .window_layer_from_type(window_type, can_manage, rounded))
    }
    pub(in crate::window_manager) fn options(&self) -> Result<Option<native_framework::native_bundle_object::BundleReference>, CallbackFailure> {
        self.fields(|state| state.options.clone())
    }
    pub(in crate::window_manager) fn is_from_client(&self) -> Result<bool, CallbackFailure> { self.fields(|state| state.from_client_token) }
    pub(in crate::window_manager) fn service_for_window(&self) -> Result<Arc<WindowManagerService>, CallbackFailure> {
        self.fields(|state| state.container.animation_service())?
            .map_err(crate::window_manager::display_area::ordering_failure)
    }
    pub(in crate::window_manager) fn sync_state(&self) -> Result<i32, CallbackFailure> {
        self.fields(|state| state.container.sync_state())
    }

    pub(in crate::window_manager) fn get_sync_group(&self)
        -> Result<Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskSyncGroup>>, CallbackFailure> {
        let group = self.fields(|state| state.container.own_sync_group())?;
        if group.is_some() { return Ok(group); }
        self.parent_for_ordering().map_or(Ok(None), |parent| parent.inherited_sync_group())
    }

    pub(in crate::window_manager) fn local_sync_transaction(&self) -> Result<Arc<Mutex<Option<Transaction>>>, CallbackFailure> {
        self.fields(|state| state.container.local_sync_transaction())
    }
    pub(in crate::window_manager) fn sync_transaction_for_window(&self)
        -> Result<Arc<Mutex<Option<Transaction>>>, CallbackFailure> {
        self.fields(|state| state.container.sync_transaction_reference())?.owner()
    }
    pub(in crate::window_manager) fn is_visible(&self) -> bool {
        if self.is_wallpaper_token() {
            return self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().expect("constructed WindowToken superclass").client_visible;
        }
        let count = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("constructed WindowToken superclass").container.children().len();
        for index in (0..count).rev() {
            let child = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().expect("constructed WindowToken superclass").container.children()[index].clone();
            let child = child.as_window_state().expect("WindowToken children have WindowState class");
            if child.is_visible() { return true; }
        }
        false
    }

    pub(in crate::window_manager) fn register_window_container_listener<T>(&self, listener: Arc<T>)
        -> Result<(), CallbackFailure> where T: WindowContainerRemovalListener + 'static {
        let identity = Arc::as_ptr(&listener).cast::<()>();
        {
            let mut listeners = self.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if listeners.iter().any(|entry| Arc::as_ptr(entry).cast::<()>() == identity) { return Ok(()); }
            listeners.push(listener.clone());
        }
        self.fields(|state|state.container.add_configuration_listener(listener.clone()))?;
        listener.on_requested_override_configuration_changed(&ConfigurationContainerMemberFields::new(self,ConfigurationContainerMember::Resolved))?;
        listener.on_merged_override_configuration_changed(&ConfigurationContainerMemberFields::new(self,ConfigurationContainerMember::Merged))?;
        listener.on_display_changed(self.display()?.as_ref())
    }
    pub(in crate::window_manager) fn unregister_window_container_listener<T>(&self, listener: &Arc<T>)
        -> Result<(), CallbackFailure> where T: WindowContainerRemovalListener + 'static {
        let identity = Arc::as_ptr(listener).cast::<()>();
        let retired = {
            let mut listeners = self.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            listeners.iter().position(|entry| Arc::as_ptr(entry).cast::<()>() == identity)
                .map(|index| listeners.remove(index))
        };
        let configuration = self.fields(|state| state.container.remove_configuration_listener(identity))?;
        drop(retired);
        drop(configuration);
        Ok(())
    }

    pub(in crate::window_manager) fn register_window_context_listener(&self,
        listener: Arc<crate::window_manager::window_context_listener_controller::WindowContextListener>, dispatch: bool)
        -> Result<(), CallbackFailure> {
        let identity = Arc::as_ptr(&listener).cast::<()>();
        {
            let mut listeners = self.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if listeners.iter().any(|entry| Arc::as_ptr(entry).cast::<()>() == identity) { return Ok(()); }
            listeners.push(listener.clone());
        }
        self.fields(|state|state.container.add_configuration_listener(listener.clone()))?;
        if dispatch {
            listener.on_requested_override_configuration_changed(&ConfigurationContainerMemberFields::new(self,ConfigurationContainerMember::Resolved));
            listener.on_merged_override_configuration_changed(&ConfigurationContainerMemberFields::new(self,ConfigurationContainerMember::Merged))?;
            listener.on_display_changed()?;
        }
        Ok(())
    }
    pub(in crate::window_manager) fn unregister_window_context_listener(&self,
        listener: &Arc<crate::window_manager::window_context_listener_controller::WindowContextListener>)
        -> Result<(), CallbackFailure> {
        let identity = Arc::as_ptr(listener).cast::<()>();
        let retired = {
            let mut listeners = self.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            listeners.iter().position(|entry| Arc::as_ptr(entry).cast::<()>() == identity).map(|index| listeners.remove(index))
        };
        let configuration = self.fields(|state| state.container.remove_configuration_listener(identity))?;
        drop(retired);
        drop(configuration);
        Ok(())
    }
    pub(in crate::window_manager) fn set_display_content(&self, display: &Arc<DisplayContent>) -> Result<(), CallbackFailure> {
        self.fields(|state| state.container.set_display_content(display))
    }
    pub(in crate::window_manager) fn display(&self) -> Result<Option<Arc<DisplayContent>>, CallbackFailure> {
        self.fields(|state| state.container.display_content())?
            .map_err(crate::window_manager::display_area::ordering_failure)
    }
    pub(in crate::window_manager) fn configuration_pair(&self) -> Result<(Configuration, Configuration), CallbackFailure> {
        self.fields(|state| (state.container.full_configuration(),
            state.container.merged_override_configuration().clone()))
    }

    pub(in crate::window_manager) fn configuration_pair_for_parent(&self)
        -> Result<(Configuration, Configuration), String> {
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let state = state.as_ref().ok_or("WindowToken superclass not assigned")?;
        Ok((state.container.full_configuration(),
            state.container.merged_override_configuration().clone()))
    }

    pub(in crate::window_manager) fn on_descendant_orientation_changed(&self,
        requesting: Option<&Arc<ActivityRecord>>) -> Result<bool, CallbackFailure> {
        self.parent_for_ordering().map_or(Ok(false), |parent|
            parent.on_descendant_orientation_changed(requesting))
    }

    pub(in crate::window_manager) fn position_window_child(self: &Arc<Self>, child: Arc<dyn DisplayAreaObject>,
        position: i32, including_parents: bool) -> Result<(), CallbackFailure> {
        let (_, parent_position) = self.fields(|state|
            state.container.position_child(&child, position))??;
        if including_parents {
            if let (Some(parent), Some(position)) = (self.parent_for_ordering(), parent_position) {
                parent.position_child(self.clone(), position, true)?;
            }
        }
        Ok(())
    }

    pub(in crate::window_manager) fn on_child_visible_requested_changed(&self, child: Option<&dyn DisplayAreaObject>)
        -> Result<(), CallbackFailure> {
        // WallpaperWindowToken owns its requested visibility directly, rather
        // than inferring it from its WindowState children (original override).
        if self.is_wallpaper_token() { return Ok(()); }
        let visible = crate::window_manager::display_area::visibility_after_child_change(child, |read|
            self.fields(|state| read(&state.container)))?;
        self.set_visible_requested(visible).map(|_| ())
    }

    pub(super) fn set_visible_requested(&self, visible: bool) -> Result<bool, CallbackFailure> {
        if !self.fields(|state| state.container.set_visible_requested(visible))? {
            return Ok(false);
        }
        if let Some(parent) = self.parent_for_ordering() {
            parent.on_child_visible_requested_changed(Some(self))?;
        }
        let count = self.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        for index in (0..count).rev() {
            let listener = self.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            let visible = self.fields(|state| state.container.visible_requested())?;
            listener.on_visible_requested_changed(visible)?;
        }
        if self.is_wallpaper_token() {
            self.for_all_windows_top_to_bottom(&mut |window| {
                let window = window.retained_window_reference();
                if window.token.as_non_activity().map_or(false, |token|
                    std::ptr::eq(token.as_ref(), self)) {
                    if visible { window.clear_frozen_insets_state()?; }
                    else { window.freeze_insets_state()?; }
                }
                Ok(false)
            })?;
        }
        Ok(true)
    }

    #[inline(never)] // Original Debug.getCallers observes this caller frame.
    pub(super) fn set_client_visible(&self, visible: bool) -> Result<(), CallbackFailure> {
        if self.fields(|state| state.client_visible)? == visible { return Ok(()); }
        if native_framework::native_protolog_owner::wm_debug_app_transitions_enabled() {
            let token = self.diagnostic_name()?;
            let callers = native_framework::native_debug_callers::get_callers(5)?;
            native_framework::native_protolog_owner::verbose_wm_debug_app_transitions_client_visible(
                0, &token, visible, &callers)?;
        }
        self.fields(|state| state.client_visible = visible)?;
        self.send_app_visibility_to_clients()
    }

    pub(in crate::window_manager) fn configuration_reference(&self)
        -> Result<native_framework::native_configuration::ConfigurationReference, CallbackFailure> {
        self.fields(|state| state.container.full_configuration_reference())
    }
    pub(in crate::window_manager) fn on_parent_changed_for_ime(&self, parent: &crate::window_manager::display_content::ImeContainer,
        display: &Arc<DisplayContent>) -> Result<(), CallbackFailure> {
        self.on_parent_changed(parent, display, || parent.sync_state())
    }
    pub(in crate::window_manager) fn on_parent_changed_for_tokens(&self, parent: &crate::window_manager::display_area::DisplayAreaNode,
        display: &Arc<DisplayContent>) -> Result<(), CallbackFailure> {
        self.on_parent_changed(parent, display, || parent.sync_state())
    }
    fn on_parent_changed<P:DisplayAreaObject+ConfigurationContainerFieldAccess>(&self,parent:&P,display:&Arc<DisplayContent>,
        parent_sync_state:impl FnOnce()->Result<i32,CallbackFailure>)
        -> Result<(), CallbackFailure> {
        use crate::window_manager::window_container_sync::SYNC_NONE;
        use crate::native_activity_task_manager::ActivityTaskSyncMember;

        let syncing = self.sync_state()? != SYNC_NONE;
        let parent_syncing = parent_sync_state()? != SYNC_NONE;
        if syncing {
            return Err(crate::window_manager::display_area::ordering_failure(
                "WindowToken reparent between existing sync subtrees is not paired"));
        }
        if parent_syncing {
            self.prepare_sync()?;
        }
        self.on_configuration_changed(&ConfigurationContainerMemberFields::new(parent,ConfigurationContainerMember::Full))?;
        let service = self.fields(|state| state.container.animation_service())?
            .map_err(crate::window_manager::display_area::ordering_failure)?;
        let parent_surface = parent.surface_control().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if let Some(surface) = self.surface_control() {
            let reference = self.fields(|state| state.container.sync_transaction_reference())?;
            let mut transaction = PendingTransactionLease::new(reference.owner()?)
                .map_err(crate::window_manager::display_area::ordering_failure)?;
            transaction.transaction().reparent(&surface, &parent_surface)?;
        } else { self.create_window_token_surface(display, &service, parent_surface)?; }
        let mut transaction = PendingTransactionLease::new(parent.pending_transaction()?)
            .map_err(crate::window_manager::display_area::ordering_failure)?;
        parent.assign_child_layers(transaction.transaction())?;
        drop(transaction);
        service.schedule_animation_locked()
    }
    fn create_window_token_surface(&self, display: &Arc<DisplayContent>,
        service: &Arc<WindowManagerService>, parent_surface: Arc<SurfaceControl>)
        -> Result<(), CallbackFailure> {
        let mut builder = display.make_policy_child_surface_builder(service)
            .map_err(|failure| failure.into_callback_failure())?;
        let surface = builder.set_container_layer().set_parent(parent_surface)
            .set_name_utf16(&self.diagnostic_name()?)
            .set_callsite("WindowContainer.setInitialSurfaceControlProperties")
            .build().map_err(|failure| failure.into_callback_failure())?;
        self.set_surface_control(Arc::clone(&surface));
        let mut transaction = PendingTransactionLease::new(self.sync_transaction_for_window()?)
            .map_err(crate::window_manager::display_area::ordering_failure)?;
        transaction.transaction().show(&surface)?;
        drop(transaction);
        self.update_surface_position_in(None)?;
        if let Some(spec) = self.fields(|state| state.container.last_magnification_spec())? {
            let mut transaction = PendingTransactionLease::new(self.sync_transaction_for_window()?)
                .map_err(crate::window_manager::display_area::ordering_failure)?;
            self.apply_magnification_spec(transaction.transaction(), &spec)?;
        }
        Ok(())
    }

    #[inline(never)] // Original Debug.getCallers observes this caller frame.
    pub(in crate::window_manager) fn add_window(self: &Arc<Self>, window: &crate::window_manager::window_state::WindowStateReference)
        -> Result<(), CallbackFailure> {
        let win = &window.window;
        if native_framework::native_protolog_owner::wm_debug_focus_enabled() {
            let name = win.name();
            let callers = native_framework::native_debug_callers::get_callers(5)?;
            native_framework::native_protolog_owner::debug_wm_debug_focus_window(0, &name, &callers)?;
        }
        if win.is_child_window() { return Ok(()); }
        if self.surface_control().is_none() {
            let display = self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let service = self.service_for_window()?;
            let parent = self.parent_for_ordering().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let surface = parent.surface_for_child()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            self.create_window_token_surface(&display, &service, surface)?;
            let mut transaction = PendingTransactionLease::new(self.sync_transaction_for_window()?)
                .map_err(crate::window_manager::display_area::ordering_failure)?;
            match parent {
                AreaParent::DisplayArea(parent) => parent.upgrade()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .assign_child_layers(transaction.transaction())?,
                AreaParent::ImeContainer(parent) => parent.upgrade()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .assign_child_layers(transaction.transaction())?,
                _ => return Err(crate::window_manager::display_area::ordering_failure("WindowToken parent is not DisplayArea.Tokens")),
            }
        }
        if self.fields(|state| state.container.children().iter().any(|child|
            std::ptr::eq(Arc::as_ptr(child).cast::<()>(), Arc::as_ptr(win).cast::<()>())) )? {
            return Ok(());
        }
        if native_framework::native_protolog_owner::wm_debug_add_remove_enabled() {
            let name = win.name();
            let token = self.diagnostic_name()?;
            native_framework::native_protolog_owner::verbose_wm_debug_add_remove_strings(
                0, &[Some(&name), Some(&token)])?;
        }
        if !win.is_reparenting_for_window() {
            if let Some(parent) = win.parent_for_ordering() {
                let parent_name = match parent {
                    AreaParent::ActivityRecord(parent) => parent.upgrade()
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?.area_name(),
                    AreaParent::WindowToken(parent) => parent.upgrade()
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?.area_name(),
                    AreaParent::WindowState(parent) => parent.upgrade()
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?.name(),
                    _ => return Err(crate::window_manager::display_area::ordering_failure("WindowState parent has no WindowToken/WindowState class")),
                };
                let mut message = "addChild: container=".to_utf16_vec();
                message.extend(win.name());
                message.extend(" is already a child of container=".encode_utf16());
                message.extend(parent_name);
                message.extend(" can't add to container=".encode_utf16());
                message.extend(self.area_name());
                return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
            }
        }
        let same_token = WindowTokenReference::Token(Arc::clone(self));
        let count = self.animation_children()?.len();
        let mut position = None;
        for index in 0..count {
            let child = self.animation_children()?.get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            let existing = child.as_window_state().expect("WindowToken children have WindowState class")
                .retained_window_reference();
            for (candidate, label) in [(window, "newWindow="), (&existing, "existingWindow=")] {
                if !candidate.token.same_object(&same_token) {
                    let mut message = label.to_utf16_vec();
                    message.extend(candidate.diagnostic_string());
                    message.extend(" is not a child of token=".encode_utf16());
                    message.extend(self.area_name());
                    return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
                }
            }
            // Original WindowToken comparator returns +1 for equal base layers.
            if win.base_layer_for_wallpaper() < existing.base_layer_for_wallpaper() {
                position = Some(index as i32);
                break;
            }
        }
        let child: Arc<dyn DisplayAreaObject> = win.clone();
        self.fields(|state| match position {
            Some(position) => state.container.insert_child(child, position),
            None => state.container.add_child(child),
        })?;
        win.set_window_parent(Some(AreaParent::WindowToken(Arc::downgrade(self))))?;
        self.service_for_window()?.set_windows_changed_for_token();
        Ok(())
    }

    pub(in crate::window_manager) fn remove_child_window(self: &Arc<Self>, child: &Arc<crate::window_manager::window_state::WindowState>)
        -> Result<(), CallbackFailure> {
        let removed = self.fields(|state| state.container.remove_child(child.as_ref()))?;
        let removed = removed.ok_or_else(|| {
            let mut message = "removeChild: container=".to_utf16_vec();
            message.extend(child.name());
            message.extend(" is not a child of container=".encode_utf16());
            message.extend(self.area_name());
            native_throwable_sdk::illegal_argument_message(Some(&message))
        })?;
        self.adjust_tree_weight(child.tree_weight()?.wrapping_neg())?;
        self.on_child_visible_requested_changed(None)?;
        // WindowToken/WallpaperWindowToken inherit empty onChildPositionChanged.
        if !child.is_reparenting_for_window() { child.set_window_parent(None)?; }
        drop(removed);
        Ok(())
    }
    pub(in crate::window_manager) fn update_surface_position_in(&self,
        transaction: Option<(&Arc<Mutex<Option<Transaction>>>, &mut Transaction)>)
        -> Result<(), CallbackFailure> {
        // Plain WindowToken inherits isOrganized=false; the same stored Surface and
        // animator/freezer leashes decide whether this update is necessary.
        let Some(surface) = self.surface_control() else { return Ok(()); };
        let (previous, previous_rotation, has_leash, controller, full_reference, reference) = self.fields(|state| {
            let (position, rotation, leash) = state.container.surface_position_state();
            (position, rotation, leash, state.container.transition_controller(),
                state.container.full_configuration_reference(), state.container.sync_transaction_reference())
        })?;
        if has_leash { return Ok(()); }
        let display = self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let bounds = match display.closing_changing_bounds_for_container(self)? {
            Some(bounds) => bounds,
            None => read_configuration(&full_reference, |fields| fields.window.bounds)?,
        };
        let own_rotation = read_configuration(&full_reference, |fields| fields.window.display_rotation)?;
        let (parent_bounds, rotation) = match self.parent_for_ordering() {
            Some(parent) => {
                let full = parent.configuration_source_for_tree(ConfigurationContainerMember::Full)?;
                let (bounds, parent_rotation) = read_configuration(&full,
                    |fields| (fields.window.bounds, fields.window.display_rotation))?;
                (bounds, native_framework::delta_rotation(own_rotation, parent_rotation))
            }
            None => (native_framework::native_rect::Rect::default(), 0),
        };
        let x = bounds.left.wrapping_sub(parent_bounds.left);
        let y = bounds.top.wrapping_sub(parent_bounds.top);
        if previous == (x, y) && previous_rotation == rotation { return Ok(()); }
        let update = |owner: &Arc<Mutex<Option<Transaction>>>, transaction: &mut Transaction| {
            transaction.set_position(&surface, x as f32, y as f32)?;
            self.fields(|state| state.container.commit_surface_position(x, y))?;
            if controller.is_shell_transitions_enabled() && !controller.use_shell_transitions_rotation()
                && (rotation != 0 || previous_rotation != 0) {
                let relative = crate::window_manager::display_area::RelativeSurfaceRotation {
                    delta: rotation, display_rotation: own_rotation, parent_bounds,
                };
                relative.apply(transaction, &surface, (x, y), owner, || self.pending_transaction())?;
            }
            self.fields(|state| state.container.commit_delta_rotation(rotation))
        };
        match transaction {
            Some((owner, transaction)) => update(owner, transaction),
            None => {
                let owner = reference.owner()?;
                let mut transaction = PendingTransactionLease::new(owner.clone())
                    .map_err(crate::window_manager::display_area::ordering_failure)?;
                update(&owner, transaction.transaction())
            }
        }
    }

    pub(in crate::window_manager) fn start_token_fade(self: &Arc<Self>, animation: Arc<native_framework::native_view_animation::Animation>,
        show: bool, finished: Option<Arc<dyn crate::window_manager::display_area::AnimationFinishedCallback>>)
        -> Result<Option<Arc<SurfaceControl>>, CallbackFailure> {
        if !self.has_parent() { return Ok(None); }
        let runner = self.service_for_window()?.surface_animation_runner_for_container()?;
        let spec = crate::window_manager::window_animation_spec::WindowAnimationSpec::for_token_fade(animation);
        let adapter = crate::window_manager::local_animation_adapter::LocalAnimationAdapter::for_token_fade(spec, &runner, self, show);
        crate::window_manager::surface_animator::AnimationOwner::for_token(self.clone())?
            .start(self.pending_transaction()?, adapter, show, 1 << 6, finished, None)?;
        self.fields(|state| state.container.current_animation_leash())
    }
    pub(in crate::window_manager) fn set_exiting(self: &Arc<Self>, animate_exit: bool) -> Result<(), CallbackFailure> {
        if self.animation_children()?.is_empty() {
            // Original empty branch invokes WindowContainer.removeImmediately,
            // not the WindowToken override which removes the display-map entry.
            self.remove_container_immediately()?;
        } else {
            self.fields(|state| state.persist_on_empty = false)?;
            if self.is_visible() {
                let count = self.animation_children()?.len();
                let mut changed = false;
                for index in 0..count {
                    let child = self.animation_children()?.get(index).cloned()
                        .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                    changed |= child.as_window_state().expect("WindowToken children have WindowState class")
                        .retained_window_reference().window.on_set_app_exiting(animate_exit)?;
                }
                if changed {
                    let service = self.service_for_window()?;
                    service.perform_surface_placement_locked()?;
                    service.update_focused_window_locked(0, false)?;
                }
            }
        }
        // WallpaperWindowToken's override runs after the complete superclass
        // call, including failures. The original controller owns this same token.
        if self.is_wallpaper_token() {
            self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .wallpaper_controller_for_window()?.remove_wallpaper_token(self);
        }
        Ok(())
    }
    pub(in crate::window_manager) fn remove_immediately(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        WindowTokenReference::Token(self.clone()).disassociate_fixed_rotation()?;
        if let Some(display) = self.display()? {
            display.remove_window_token(&self.binder()?, true)?;
        }
        self.remove_container_immediately()
    }

    pub(in crate::window_manager) fn remove_empty_after_add_failure(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        if !self.fields(|state| state.container.children().is_empty())? {
            return Ok(());
        }
        if let Some(display) = self.display()? {
            let current = display.window_token_for_add(Some(&self.binder()?))?;
            if current.and_then(|current| current.as_non_activity_window_token())
                .is_some_and(|current| Arc::ptr_eq(&current, self)) {
                self.remove_immediately()?;
            }
        }
        Ok(())
    }

    fn remove_container_immediately(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        if let Some(display) = self.display()? {
            display.remove_closing_changing_container(self.as_ref())?;
            let reference = self.fields(|state| state.container.sync_transaction_reference())?;
            let mut transaction = PendingTransactionLease::new(reference.owner()?)
                .map_err(crate::window_manager::display_area::ordering_failure)?;
            let snapshot = self.fields(|state| state.container.freezer_snapshot())?;
            if let Some(snapshot) = snapshot {
                crate::window_manager::display_area::AnimationSnapshot::cancel(&snapshot, transaction.transaction(), false)?;
                let removed = self.fields(|state| state.container.take_freezer_snapshot())?;
                drop(removed);
            }
            if self.fields(|state| state.container.layer_state().freezer_leash.is_some())? {
                return Err(crate::window_manager::display_area::ordering_failure("WindowToken active freezer leash removal is not paired"));
            }
            display.container_unfrozen(self.as_ref())?;
        }
        loop {
            let child = self.fields(|state| state.container.children().last().cloned())?;
            let Some(child) = child else { break; };
            let child = child.as_window_state().expect("WindowToken children have WindowState class")
                .retained_window_reference();
            child.window.remove_immediately()?;
            // Original removeImmediately directly removes any residual child
            // and calls onChildRemoved, NOT removeChild/setParent(null). A child
            // that detached itself needs no second notification or parent write.
            if let Some(removed) = self.fields(|state| state.container.remove_child(child.window.as_ref()))? {
                self.adjust_tree_weight(child.window.tree_weight()?.wrapping_neg())?;
                self.on_child_visible_requested_changed(None)?;
                // Inherited onChildPositionChanged is empty for this token.
                drop(removed);
            }
        }
        if self.is_self_animating(0, 1 << 6)? {
            crate::window_manager::surface_animator::AnimationOwner::for_token(self.clone())?
                .cancel(self.sync_transaction_for_window()?, false)?;
        }
        if let Some(surface) = self.surface_control() {
            let reference = self.fields(|state| state.container.sync_transaction_reference())?;
            let mut transaction = PendingTransactionLease::new(reference.owner()?)
                .map_err(crate::window_manager::display_area::ordering_failure)?;
            transaction.transaction().remove(&surface)?;
            let removed = self.surface.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
            drop(removed);
            self.fields(|state| state.container.reset_removed_surface_position())?;
            self.fields(|state| state.container.animation_service())?
                .map_err(crate::window_manager::display_area::ordering_failure)?.schedule_animation_locked()?;
        }
        if let Some(overlay) = self.fields(|state| state.container.configuration_overlay())? {
            overlay.release()?;
            let removed = self.fields(|state| state.container.take_overlay())?;
            drop(removed);
        }
        let parent = self.parent_for_ordering();
        match parent {
            Some(AreaParent::ImeContainer(parent)) => parent.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.remove_window_token_child(self)?,
            Some(AreaParent::DisplayArea(parent)) => parent.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.remove_window_token_child(self)?,
            Some(_) => return Err(crate::window_manager::display_area::ordering_failure(
                "WindowToken parent is not a DisplayArea.Tokens")),
            None => {},
        }
        let count = self.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        for index in (0..count).rev() {
            let listener = self.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[index].clone();
            listener.on_removed()?;
        }
        Ok(())
    }
    pub(in crate::window_manager) fn clear_parent(&self) -> Result<(), CallbackFailure> {
        if self.layer_state()?.animator_leash.is_some() {
            return Err(crate::window_manager::display_area::ordering_failure("WindowToken active animator parent removal is not paired"));
        }
        // The old parent still owns its sync transaction. Merge before
        // invalidating the ancestry used by getSyncGroup.
        self.finish_sync_before_detach()?;
        let previous = self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(previous);
        // ConfigurationContainer.onParentChanged(null, oldParent) keeps both configurations.
        Ok(())
    }

    fn finish_sync_before_detach(&self) -> Result<(), CallbackFailure> {
        use crate::window_manager::window_container_sync::{ContainerSync, SYNC_NONE};
        use crate::native_activity_task_manager::ActivityTaskSyncMember;

        if self.sync_state()? == SYNC_NONE {
            return Ok(());
        }
        let parent_sync = match self.parent_for_ordering() {
            Some(AreaParent::ImeContainer(parent)) => parent.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .sync_transaction_for_detaching_child()?,
            Some(AreaParent::DisplayArea(parent)) => parent.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .sync_transaction_for_detaching_child()?,
            _ => None,
        };
        let (group, destination) = if let Some(destination) = parent_sync {
            (self.get_sync_group()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?, destination)
        } else {
            let group = self.container_own_group()?.ok_or_else(|| crate::window_manager::display_area::ordering_failure(
                "WindowToken detached in sync without a sync group"))?;
            let orphan = group.orphan_transaction();
            (group, orphan)
        };
        let mut transaction = PendingTransactionLease::new(destination)
            .map_err(crate::window_manager::display_area::ordering_failure)?;
        self.finish_sync(transaction.transaction(), group.as_ref(), true)
    }
}

/// Original inherited body reads the actual superclass child list for either
/// allocation (ActivityRecord's embedded WindowToken or a standalone token).
pub(in crate::window_manager) fn remove_all_windows_if_possible(token: &dyn DisplayAreaObject)
    -> Result<(), CallbackFailure> {
    let mut index = token.animation_children()?.len() as i32 - 1;
    while index >= 0 {
        let child = token.animation_children()?.get(index as usize).cloned()
            .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
        let child = child.as_window_state().expect("WindowToken child is WindowState");
        if native_framework::native_protolog_owner::wm_debug_window_movement_enabled() {
            let name = child.retained_window_reference().window.name();
            native_framework::native_protolog_owner::warn_wm_debug_window_movement_strings(
                0, &[Some(&name)])?;
        }
        child.remove_if_possible()?;
        let count = token.animation_children()?.len() as i32;
        if index > count { index = count; }
        index -= 1;
    }
    Ok(())
}

impl WindowToken {
    pub(in crate::window_manager) fn update_wallpaper_offset(&self, mut sync: bool) -> Result<(), CallbackFailure> {
        let controller = self.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .wallpaper_controller_for_window()?;
        let count = self.fields(|state| state.container.children().len())?;
        for index in (0..count).rev() {
            // Read the live list for each iteration; no child-list borrow spans
            // the local IWindow callback or a wait on mGlobalLock.
            let child = self.fields(|state| state.container.children().get(index).cloned())?
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            let window = child.as_window_state().expect("WallpaperWindowToken has WindowState children")
                .retained_window_reference();
            if controller.update_wallpaper_offset(&window, sync)? { sync = false; }
        }
        Ok(())
    }

    pub(in crate::window_manager) fn send_window_wallpaper_command(&self, action: Option<&[u16]>,
        x: i32, y: i32, z: i32,
        extras: Option<&native_framework::native_bundle_object_client::Bundle>, mut sync: bool)
        -> Result<(), CallbackFailure> {
        let count = self.fields(|state| state.container.children().len())?;
        for index in (0..count).rev() {
            let child = self.fields(|state| state.container.children().get(index).cloned())?
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            let window = child.as_window_state().expect("WallpaperWindowToken has WindowState children")
                .retained_window_reference();
            let result = native_framework::native_window_session_client::WindowClient::from_binder(window.client.clone())
                .and_then(|client| client.dispatch_wallpaper_command_status(
                    native_framework::native_window_session_client::WallpaperCommandRequest {
                        action: action.map(<[u16]>::to_vec), x, y, z, extras: extras.cloned(), sync }));
            match result {
                Ok(()) => sync = false,
                Err(status) => {
                    let failure = native_framework::native_binder_death::failure::status_to_callback_failure(status);
                    if !native_framework::native_binder_death::is_remote_callback_failure(&failure) {
                        return Err(failure);
                    }
                }
            }
        }
        Ok(())
    }
}

impl MagnificationContainer for WindowToken {
    fn surface_for_magnification(&self) -> Option<Arc<SurfaceControl>> { self.surface_control() }
    fn magnification_children(&self) -> Result<Vec<Arc<dyn DisplayAreaObject>>, CallbackFailure> { self.animation_children() }
    fn magnification_state(&self) -> Result<((i32, i32), Option<Arc<native_framework::native_magnification_spec::MagnificationSpec>>), CallbackFailure> {
        self.fields(|state| state.container.magnification_state())
    }
    fn replace_magnification_spec(&self, value: Option<Arc<native_framework::native_magnification_spec::MagnificationSpec>>)
        -> Result<Option<Arc<native_framework::native_magnification_spec::MagnificationSpec>>, CallbackFailure> {
        self.fields(|state| state.container.replace_magnification_spec(value))
    }
}

impl crate::window_manager::window_container_sync::ContainerSync for WindowToken {
    fn with_sync_container<T>(&self, body: impl FnOnce(&mut WindowContainerState) -> T)
        -> Result<T, CallbackFailure> {
        self.fields(|fields| body(&mut fields.container))
    }

    fn sync_children(&self) -> Result<Vec<Arc<dyn DisplayAreaObject>>, CallbackFailure> {
        self.animation_children()
    }

    fn sync_parent(&self) -> Option<AreaParent> {
        self.parent_for_ordering()
    }

    fn retained_sync_member(&self) -> Result<Arc<dyn crate::native_activity_task_manager::ActivityTaskSyncMember>, CallbackFailure> {
        Ok(self.sync_owner.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?)
    }
}

impl crate::window_manager::window_container_sync::InheritedContainerSync for WindowToken {
    fn inherited_sync_identity_hash(&self) -> i32 {
        native_core_oj::native_java_lang_object::identity_hash_code(&self.object_hash)
    }
    fn inherited_sync_name(&self) -> Result<Vec<u16>, CallbackFailure> {
        self.diagnostic_name()
    }
    fn inherited_sync_visibility(&self) -> Result<bool, CallbackFailure> {
        self.visible_requested().map_err(crate::window_manager::display_area::ordering_failure)
    }
    fn inherited_sync_fills_parent(&self) -> bool { false }
    fn draws_independently_during_rotation(&self) -> Result<bool, CallbackFailure> {
        use crate::window_manager::async_rotation_controller::AsyncRotationController;
        if !AsyncRotationController::can_be_async(self.window_type()?) { return Ok(false); }
        let Some(display) = self.display()? else { return Ok(false); };
        if display.is_rotation_changing()? { return Ok(true); }
        // Configuration can commit before the group's next readiness walk.
        Ok(display.async_rotation_controller_for_drawing()?.is_some_and(|controller| controller.owns_token(self)))
    }
}

impl DisplayAreaObject for WindowToken {
    fn as_non_activity_window_token(self: Arc<Self>) -> Option<Arc<Self>> { Some(self) }
    fn local_insets_sources(&self) -> Result<Option<LocalInsetsSources>, CallbackFailure> { self.fields(|state| state.container.local_insets_sources()) }
    fn tree_weight(&self) -> Result<i32, CallbackFailure> { self.fields(|state| state.container.tree_weight()) }
    fn adjust_local_tree_weight(&self, value: i32) -> Result<(), CallbackFailure> { self.fields(|state| state.container.adjust_tree_weight(value)) }
    fn layer_state(&self) -> Result<ContainerLayerState, CallbackFailure> { self.fields(|state| state.container.layer_state()) }
    fn commit_layer(&self, layer: i32) -> Result<Option<Arc<SurfaceControl>>, CallbackFailure> { self.fields(|state| state.container.commit_layer(layer)) }
    fn is_self_animating(&self, _flags: i32, types: i32) -> Result<bool, CallbackFailure> { self.fields(|state| state.container.is_surface_animating(types)) }
    fn on_animation_finished(&self, kind: i32,
        animation: Option<&dyn crate::window_manager::display_area::SurfaceAnimationAdapter>) -> Result<(), CallbackFailure> {
        let mut index = 0;
        while let Some(source) = self.fields(|state| state.container.animation_source_at(index))? {
            source.on_animation_finished(kind, animation)?;
            index += 1;
        }
        drop(self.fields(|state| state.container.clear_animation_sources())?);
        if let Some(display) = self.display()? {
            display.on_container_animation_finished(self, kind)?;
        }
        self.service_for_window()?.on_container_animation_finished()?;
        self.fields(|state| state.container.set_needs_z_boost(false))
    }
    fn animation_children(&self) -> Result<Vec<Arc<dyn DisplayAreaObject>>, CallbackFailure> { self.fields(|state| state.container.children().to_vec()) }
    fn animation_child_at(&self, index: usize)
        -> Result<(Option<Arc<dyn DisplayAreaObject>>, usize), CallbackFailure> {
        self.fields(|state| crate::window_manager::display_area::child_at(state.container.children(), index))
    }

    fn prepare_surfaces(&self) -> Result<(), CallbackFailure> {
        let children = self.fields(|state| state.container.prepare_surface_children())?;
        for child in children { child.prepare_surfaces()?; }
        Ok(())
    }
    fn for_all_windows_top_to_bottom(&self, callback: &mut dyn FnMut(&dyn crate::window_manager::root_window_container::RootWindowState) -> Result<bool, CallbackFailure>) -> Result<bool, CallbackFailure> {
        crate::window_manager::display_area::visit_windows_top_to_bottom(self.animation_children()?, callback)
    }
    fn is_attached(&self) -> Result<bool, CallbackFailure> { self.parent_for_ordering().map_or(Ok(false), |parent| parent.is_attached()) }
    fn is_focusable(&self) -> Result<bool, CallbackFailure> {
        if let Some(parent) = self.parent_for_ordering() { if !parent.is_focusable()? { return Ok(false); } }
        self.fields(|state| state.container.local_is_focusable())
    }
    fn orientation_for_parent(&self, candidate: i32) -> Result<i32, CallbackFailure> {
        crate::window_manager::display_area::container_orientation(candidate, || self.provides_orientation_for_parent(),
            |read| self.fields(|state| read(&mut state.container)))
    }
    fn provides_orientation_for_parent(&self) -> Result<bool, CallbackFailure> {
        // WindowContainer delegates to fillsParent; WallpaperWindowToken overrides it.
        Ok(self.is_wallpaper_token())
    }
    fn last_orientation_source(self: Arc<Self>) -> Result<Option<Arc<dyn DisplayAreaObject>>, CallbackFailure> {
        let source = self.fields(|state| state.container.orientation_source())?;
        crate::window_manager::display_area::deepest_orientation_source(self, source)
    }
    fn visible_requested(&self) -> Result<bool, String> {
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(state.as_ref().ok_or("WindowToken superclass not assigned")?.container.visible_requested())
    }
    fn area_name(&self) -> Vec<u16> {
        // The selected token's initial Surface construction has already evaluated
        // this same diagnostic through the fallible owner path. Arbitrary local
        // subclass virtual diagnostics remain explicitly unpaired there.
        self.diagnostic_name().expect("paired WindowToken class diagnostic")
    }
    fn area_type(&self) -> Result<DisplayAreaType, CallbackFailure> {
        let service = self.fields(|state| state.container.animation_service())?.map_err(crate::window_manager::display_area::ordering_failure)?;
        let (window_type, can_manage, rounded) = self.fields(|state|
            (state.window_type, state.owner_can_manage_app_tokens, state.rounded_corner_overlay))?;
        let policy = service.policy_for_display_content().map_err(CallbackFailure::new)?;
        let layer = policy.window_layer_from_type(window_type, can_manage, rounded);
        let app_layer = policy.window_layer_from_type(2, false, false);
        Ok(if layer < app_layer { DisplayAreaType::BelowTasks } else { DisplayAreaType::AboveTasks })
    }
    fn surface_control(&self) -> Option<Arc<SurfaceControl>> { self.surface.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone() }
    fn pending_transaction(&self) -> Result<Arc<Mutex<Option<Transaction>>>, CallbackFailure> {
        self.fields(|state| state.container.pending_transaction_reference())?.owner()
    }
    fn set_surface_control(&self, surface: Arc<SurfaceControl>) {
        *self.surface.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(surface);
    }
    fn has_parent(&self) -> bool { self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some() }
    fn parent_for_ordering(&self) -> Option<AreaParent> { self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone() }
    fn window_configuration_for_ordering(&self) -> Result<native_framework::WindowConfiguration, CallbackFailure> {
        self.fields(|state| state.container.full_configuration().window)
    }
    fn set_parent(&self, parent: AreaParent) -> Result<(), CallbackFailure> {
        *self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(parent);
        Ok(())
    }
    fn on_display_changed(&self, display: &Arc<DisplayContent>) -> Result<(), CallbackFailure> {
        if self.display()?.as_ref().map_or(false, |previous| !Arc::ptr_eq(previous, display)) {
            return Err(crate::window_manager::display_area::ordering_failure("Non-Activity WindowToken cross-display reparent is not paired"));
        }
        let (pending, children) = self.fields(|state| {
            state.container.set_display_content(display);
            (state.container.pending_transaction(), state.container.children().to_vec())
        })?;
        display.merge_local_pending_transaction(pending)?;
        for child in children.into_iter().rev() { child.on_display_changed(display)?; }
        let count = self.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        for index in (0..count).rev() {
            let listener = self.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            listener.on_display_changed(Some(display))?;
        }
        Ok(())
    }
    fn update_organizers(&self) -> Result<(), CallbackFailure> {
        for child in self.animation_children()?.into_iter().rev() { child.update_organizers()?; }
        Ok(()) // WindowContainer has no DisplayArea organizer receiver of its own.
    }
    fn on_merged_configuration_for_parent(&self)->Result<(),CallbackFailure>{
        let parent=self.parent_for_ordering().map(|parent|parent.configuration_source_for_tree(ConfigurationContainerMember::Merged)).transpose()?;
        apply_merged_parent(self,parent.as_ref().map(|parent|parent as &dyn ConfigurationFieldAccess))?;
        let count=self.animation_children()?.len();
        for index in (0..count).rev(){
            self.animation_children()?.get(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?
                .on_merged_configuration_for_parent()?;
        }Ok(())
    }
    fn on_configuration_changed(&self,parent_full:&dyn ConfigurationFieldAccess)->Result<(),CallbackFailure>{
        use crate::window_manager::root_window_container::configuration_container::{
            commit_resolved_parent, resolve_requested_override, save_previous_resolution,
        };
        save_previous_resolution(self)?;
        resolve_requested_override(self)?;
        let rotated = self.fields(|fields| fields.fixed_rotation_transform_state.clone())?;
        fixed_rotation::merge_rotated_override(self, rotated.as_ref())?;
        commit_resolved_parent(self,parent_full)?;
        self.on_merged_configuration_for_parent()?;
        dispatch_configuration_listeners(self)?;
        let full=ConfigurationContainerMemberFields::new(self,ConfigurationContainerMember::Full);
        let count=self.animation_children()?.len();
        for index in (0..count).rev(){
            self.animation_children()?.get(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?
                .on_configuration_changed(&full)?;
        }
        self.update_surface_position_in(None)?;
        self.fields(|state|state.container.animation_service())?.map_err(crate::window_manager::display_area::ordering_failure)?.schedule_animation_locked()?;
        if let Some(overlay)=self.fields(|state|state.container.configuration_overlay())?{overlay.dispatch_configuration_changed(&full)?;}
        Ok(())
    }
    fn matches_force_stop_activity(&self, _: Option<&str>, _: bool, _: i32) -> Result<bool, String> { Ok(false) }
}

// Borrowed superclass storage of the SAME ActivityRecord/WindowToken. The
// short field loan ends before each formatter/writer/callback and final release.
pub(in crate::window_manager) fn dump_activity_token_anr(activity:&ActivityRecord,
    writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,prefix:&[u16],dump_all:bool)
    ->Result<(),CallbackFailure>{
    dump_token_anr(writer,prefix,dump_all,&mut|read|{
        let mut storage=activity.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if storage.is_none(){drop(storage);return Err(native_throwable_sdk::null_pointer_failure());}
        let state=storage.as_mut().expect("checked original WindowToken superclass");
        read(state);Ok(())
    },||activity.waiting_to_show_for_window())
}
fn dump_token_anr(writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,prefix:&[u16],
    _dump_all:bool,fields:&mut dyn FnMut(&mut dyn FnMut(&mut WindowTokenState))->Result<(),CallbackFailure>,
    waiting:impl FnOnce()->bool)->Result<(),CallbackFailure>{
    crate::window_manager::display_area::dump_token_container_anr(writer,prefix,&mut|read|
        fields(&mut|state|read(&mut state.container)))?;
    // WindowToken.mChildren is the inherited window list, not all descendant
    // sub-windows or a WMS map lookup. Each real WindowState supplies toString.
    let mut children=None;fields(&mut|state|children=Some(state.container.children().to_vec()))?;
    let mut text=prefix.to_vec();text.extend("windows=[".encode_utf16());
    for(index,child)in children.unwrap().into_iter().enumerate(){
        if index!=0{text.extend(", ".encode_utf16());}
        let window=child.as_window_state().ok_or_else(||crate::window_manager::display_area::ordering_failure(
            "WindowToken child list contains a non-WindowState"))?;
        text.extend(window.retained_window_reference().window.diagnostic_string());
    }
    text.push(b']' as u16);crate::window_manager::wms_instance::anr_diagnostics::line(writer,&text)?;
    let mut kind=0;fields(&mut|state|kind=state.window_type)?;
    let mut text=prefix.to_vec();text.extend(format!("windowType={kind}").encode_utf16());
    if waiting(){text.extend(" waitingToShow=true".encode_utf16());}
    crate::window_manager::wms_instance::anr_diagnostics::line(writer,&text)?;
    let mut fixed=None;fields(&mut|state|fixed=state.fixed_rotation_transform_state.clone())?;
    if let Some(fixed)=fixed{
        let mut text=prefix.to_vec();text.extend("fixedRotationConfig=".encode_utf16());
        crate::window_manager::wms_instance::anr_diagnostics::print(writer,&text)?;
        let access=FixedRotationAnrFields(&fixed);
        let value=native_framework::native_configuration::diagnostic_text_from_fields(&access)?;
        crate::window_manager::wms_instance::anr_diagnostics::line(writer,&value)?;
    }Ok(())
}
struct FixedRotationAnrFields<'a>(&'a Arc<Mutex<FixedRotationTransformState>>);
impl native_framework::native_configuration::ConfigurationFieldAccess for FixedRotationAnrFields<'_>{
    fn with_configuration_fields(&self,visit:&mut dyn FnMut(&mut Configuration))->Result<(),CallbackFailure>{
        visit(&mut self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).rotated_override_configuration);Ok(())
    }
}

/// Borrowed selection of the original ConfigurationContainer field, not an object copy.
#[derive(Clone,Copy)]
pub(in crate::window_manager) enum AnrConfigurationField{Requested,Resolved,Merged}
pub(in crate::window_manager) struct ActivityConfigurationFields<'a>{activity:&'a ActivityRecord,field:AnrConfigurationField}
pub(in crate::window_manager) fn activity_configuration_fields_for_anr(activity:&ActivityRecord,field:AnrConfigurationField)
    ->ActivityConfigurationFields<'_>{ActivityConfigurationFields{activity,field}}
impl native_framework::native_configuration::ConfigurationFieldAccess for ActivityConfigurationFields<'_>{
    fn with_configuration_fields(&self,visit:&mut dyn FnMut(&mut Configuration))->Result<(),CallbackFailure>{
        let mut storage=self.activity.window_token.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if storage.is_none(){drop(storage);return Err(native_throwable_sdk::null_pointer_failure());}
        let token=storage.as_mut().expect("checked original WindowToken superclass");
        visit(match self.field{
            AnrConfigurationField::Requested=>token.container.requested_override_configuration_mut(),
            AnrConfigurationField::Resolved=>token.container.resolved_override_configuration_mut(),
            AnrConfigurationField::Merged=>token.container.merged_override_configuration_mut(),
        });Ok(())
    }
}
