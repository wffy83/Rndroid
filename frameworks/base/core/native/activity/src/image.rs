// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/view/MenuInflater.java
//   Copyright (C) 2006 The Android Open Source Project

//! Typed lifecycle and virtual methods behind the existing Activity image interface.
use super::{image_abi as abi, inflation_abi::Inflation, Activity};
use native_application_abi::{image::{empty_component, Component}, ActivityCallbackArgument,
    ActivityPersistentState, ActivitySavedState, ContextArgument, Reference, ReferenceTransfer, SharedReference};
use native_configuration_client::Configuration;
use native_handler_runtime::{CallbackFailure, Looper};
use native_intent_sdk::Intent;
use native_key_event_client::BorrowedKeyEvent;
use native_motion_event_client::BorrowedMotionEvent;
use native_system_resources_client::{Theme, XmlParserSdkView};
use native_view_client::menu::{emit_menu_provider, emit_menu_view, ActionProvider, MenuItem};
use native_view_client::action_mode::{ActionMode, WindowActionModeRequest, WindowActionModeStart};
use native_view_client::{ConstructorContext, ScopedViewResult, View, ViewObjectResult, ViewResult};
use native_window_layout_params_sdk::LayoutParams;
use std::{ffi::c_void, mem::size_of, panic::{catch_unwind, AssertUnwindSafe}, ptr, rc::Rc};

pub use abi::{FactoryRequest, FactoryResult};
type Result<T = ()> = std::result::Result<T, CallbackFailure>;

/// Original Activity lifecycle variants, including the selected persistent overloads.
#[allow(missing_docs)]
pub enum Lifecycle<'a> {
    Create(Option<&'a ActivitySavedState>),
    CreatePersistent(Option<&'a ActivitySavedState>, Option<&'a ActivityPersistentState>),
    Start,
    Resume,
    Pause,
    Stop,
    Destroy,
    PostCreate(Option<&'a ActivitySavedState>),
    PostCreatePersistent(Option<&'a ActivitySavedState>, Option<&'a ActivityPersistentState>),
    PostResume,
    StateNotSaved,
    EnterAnimationComplete,
    AttachedToWindow,
    DetachedFromWindow,
    Restart,
    Save(Option<&'a ActivitySavedState>),
    SavePersistent(Option<&'a ActivitySavedState>, Option<&'a ActivityPersistentState>),
    Restore(Option<&'a ActivitySavedState>),
    RestorePersistent(Option<&'a ActivitySavedState>, Option<&'a ActivityPersistentState>),
    PictureInPictureRequested,
    UserLeaveHint,
}

impl Lifecycle<'_> {
    /// Runs the actual inherited implementation on this Activity's original base.
    pub fn inherited(self, base: &Activity) -> Result {
        match self {
            Self::Create(state) => base.on_create(state),
            Self::CreatePersistent(state, persistent) => base.on_create_persistent(state, persistent),
            Self::Start => base.on_start(),
            Self::Resume => base.on_resume(),
            Self::Pause => base.on_pause(),
            Self::Stop => base.on_stop(),
            Self::Destroy => base.on_destroy(),
            Self::PostCreate(state) => base.on_post_create(state),
            Self::PostCreatePersistent(state, persistent) => base.on_post_create_persistent(state, persistent),
            Self::PostResume => base.on_post_resume(),
            Self::StateNotSaved => base.on_state_not_saved(),
            Self::EnterAnimationComplete => base.on_enter_animation_complete(),
            Self::AttachedToWindow => base.on_attached_to_window(),
            Self::DetachedFromWindow => base.on_detached_from_window(),
            Self::Restart => base.on_restart(),
            Self::Save(state) => base.on_save_instance_state(state),
            Self::SavePersistent(state, persistent) => base.on_save_instance_state_persistent(state, persistent),
            Self::Restore(state) => base.on_restore_instance_state(state),
            Self::RestorePersistent(state, persistent) => base.on_restore_instance_state_persistent(state, persistent),
            Self::PictureInPictureRequested | Self::UserLeaveHint => Ok(()),
        }
    }
}

type DeclaredView<T> = fn(&T, &[u16], &ConstructorContext, &XmlParserSdkView) -> Result<Option<ViewResult>>;
type DeclaredFragment<T> = fn(&T, &[u16], &ConstructorContext) -> Result<Reference>;
type Key<T> = fn(&T, BorrowedKeyEvent<'_>) -> Result<bool>;

/// Optional virtuals declared by the actual Activity class in its image.
#[allow(missing_docs)]
pub struct Overrides<T> {
    pub declared_view: Option<DeclaredView<T>>,
    pub declared_fragment: Option<DeclaredFragment<T>>,
    pub inflation: Option<fn(&T) -> Inflation>,
    pub dispatch_key_event: Option<Key<T>>,
    pub dispatch_key_shortcut_event: Option<Key<T>>,
    pub on_key_shortcut: Option<fn(&T, i32, BorrowedKeyEvent<'_>) -> Result<bool>>,
    pub on_key_down: Option<Key<T>>,
    pub on_key_up: Option<Key<T>>,
    pub on_back_pressed: Option<fn(&T) -> Result>,
    pub on_new_intent: Option<fn(&T, &Intent) -> Result>,
    pub retain_non_configuration_instance: Option<fn(&T) -> Result<Option<Reference>>>,
    /// Original onCreatePanelView override. None inherits Activity's null result.
    pub on_create_panel_view: Option<fn(&T, i32) -> Result<Option<ViewResult>>>,
    /// The typed Window start callback, including the requested ActionMode type.
    pub on_window_starting_action_mode: Option<fn(&T, &WindowActionModeRequest<'_>, i32) -> Result<Option<ActionMode>>>,
    /// The original one-argument Window start callback.
    pub on_window_starting_action_mode_legacy: Option<fn(&T, &WindowActionModeRequest<'_>) -> Result<Option<ActionMode>>>,
}

impl<T> Overrides<T> {
    /// No optional slots supplied by this class.
    pub const NONE: Self = Self {
        declared_view: None, declared_fragment: None, inflation: None, dispatch_key_event: None,
        dispatch_key_shortcut_event: None, on_key_shortcut: None,
        on_key_down: None, on_key_up: None, on_back_pressed: None, on_new_intent: None,
        retain_non_configuration_instance: None,
        on_create_panel_view: None,
        on_window_starting_action_mode: None,
        on_window_starting_action_mode_legacy: None,
    };
}

/// A method named in XML on this Activity class.
pub struct MenuClick<T> {
    name: &'static [u16],
    method: MenuClickMethod<T>,
}

enum MenuClickMethod<T> {
    Activity(fn(&T, &MenuItem) -> Result<bool>),
    Caller(fn(&MenuItem) -> Result<bool>),
}

impl<T> MenuClick<T> {
    /// Uses Activity fields on their owner. A Java void method returns `Ok(true)`.
    pub const fn on_activity(name: &'static [u16], invoke: fn(&T, &MenuItem) -> Result<bool>) -> Self {
        Self { name, method: MenuClickMethod::Activity(invoke) }
    }

    /// Runs on the menu's Looper. The method only uses the supplied item and shared state.
    pub const fn on_caller(name: &'static [u16], invoke: fn(&MenuItem) -> Result<bool>) -> Self {
        Self { name, method: MenuClickMethod::Caller(invoke) }
    }
}

/// An original public constructor with the inflater's Context as its only argument.
pub struct MenuConstructor<T> {
    name: &'static [u16],
    construct: fn(&ConstructorContext) -> Result<T>,
}

impl<T> MenuConstructor<T> {
    /// Registers a constructor under its original XML class name.
    pub const fn new(name: &'static [u16], construct: fn(&ConstructorContext) -> Result<T>) -> Self {
        Self { name, construct }
    }
}

/// The original main-thread Activity and its actual subclass callbacks.
pub trait ActivityComponent: Sized + 'static {
    /// Concrete class name, independent of the requested manifest alias.
    const CLASS: &'static [u16];
    /// Existing image interface version issued by the allocating class.
    const INTERFACE_VERSION: u32 = 7;
    /// This class's optional virtuals.
    const OVERRIDES: Overrides<Self> = Overrides::NONE;
    /// Immutable XML method declarations. Lookup does not borrow the Activity instance.
    const MENU_CLICKS: &'static [MenuClick<Self>] = &[];
    /// XML action View constructors run with the inflater's Context on its owner.
    const MENU_VIEWS: &'static [MenuConstructor<ViewResult>] = &[];
    /// XML action provider constructors run with the inflater's Context on its owner.
    const MENU_PROVIDERS: &'static [MenuConstructor<ActionProvider>] = &[];
    /// Immutable SDK base associated with this instance.
    fn base(&self) -> &Activity;
    /// Original Android lifecycle on this actual derived object.
    fn lifecycle(&self, event: Lifecycle<'_>, _owner: &ActivityCallbackArgument) -> Result {
        event.inherited(self.base())
    }
    /// Original configuration callback on the same object.
    fn on_configuration_changed(&self, configuration: &Configuration) -> Result {
        self.base().on_configuration_changed(configuration)
    }
    /// Object.toString's original UTF-16 result.
    fn object_text(&self) -> Result<Vec<u16>>;
    /// Original dispatchTouchEvent.
    fn dispatch_touch_event(&self, event: BorrowedMotionEvent<'_>) -> Result<bool> {
        self.base().dispatch_touch_event(event)
    }
    /// Original onWindowFocusChanged.
    fn on_window_focus_changed(&self, focused: bool) -> Result {
        self.base().on_window_focus_changed(focused)
    }
    /// Original onTrimMemory.
    fn on_trim_memory(&self, level: i32) -> Result { self.base().on_trim_memory(level) }
    /// Original options menu creation on this Activity.
    fn on_create_options_menu(&self, menu: &native_view_client::menu::Menu) -> Result<bool> {
        self.base().on_create_options_menu(menu)
    }
    /// Original options menu preparation on this Activity.
    fn on_prepare_options_menu(&self, menu: &native_view_client::menu::Menu) -> Result<bool> {
        self.base().on_prepare_options_menu(menu)
    }
    /// Original Activity.onCreatePanelMenu. The options panel calls the options-menu hook.
    fn on_create_panel_menu(&self, feature: i32, menu: &native_view_client::menu::Menu) -> Result<bool> {
        super_on_create_panel_menu(self, feature, menu)
    }
    /// Original Activity.onPreparePanel with its nullable View on the Activity Looper.
    fn on_prepare_panel(&self, feature: i32, _view: Option<&View<'_>>,
        menu: &native_view_client::menu::Menu) -> Result<bool> {
        super_on_prepare_panel(self, feature, menu)
    }
    /// Original option selection on this Activity.
    fn on_options_item_selected(&self, item: &native_view_client::menu::MenuItem) -> Result<bool> {
        self.base().on_options_item_selected(item)
    }
    /// Populates the registered View's context menu with the original row info.
    fn on_create_context_menu(&self, _menu: &native_view_client::menu::ContextMenu, _view: &View<'_>,
        _info: Option<&native_view_client::menu::ContextMenuInfo>) -> Result { Ok(()) }
    /// Delivers the selected context item to this Activity.
    fn on_context_item_selected(&self, item: &native_view_client::menu::MenuItem) -> Result<bool> {
        self.base().on_context_item_selected(item)
    }
    /// Decides whether the requested Window menu can open.
    fn on_menu_opened(&self, feature: i32, menu: Option<&native_view_client::menu::Menu>) -> Result<bool> {
        self.base().on_menu_opened(feature, menu)
    }
    /// Notifies the Activity after its Window panel closes.
    fn on_panel_closed(&self, feature: i32, menu: Option<&native_view_client::menu::Menu>) -> Result {
        self.base().on_panel_closed(feature, menu)
    }
    /// Notifies this Activity after its options panel closes. Custom panels may have no menu.
    fn on_options_menu_closed(&self, menu: Option<&native_view_client::menu::Menu>) -> Result {
        self.base().on_options_menu_closed(menu)
    }
    /// Notifies this Activity after its context menu closes.
    fn on_context_menu_closed(&self, menu: &native_view_client::menu::Menu) -> Result {
        self.base().on_context_menu_closed(menu)
    }
    /// Original virtual up navigation on this same Activity.
    fn on_navigate_up(&self) -> Result<bool> { self.base().on_navigate_up() }
    /// Original Window.Callback notification and the same mode's inward Activity link.
    fn on_action_mode_started(&self, _mode: &native_view_client::action_mode::ActionMode,
        _member: &native_view_client::action_mode::ActionModeMember) -> Result { Ok(()) }
    /// Original Window.Callback notification after the same mode is finished.
    fn on_action_mode_finished(&self, _mode: &native_view_client::action_mode::ActionMode) -> Result { Ok(()) }
    /// Original four-argument Activity.onCreateView.
    fn on_create_view(&self, parent: Option<&View<'_>>, name: Option<&[u16]>,
        context: Option<&ConstructorContext>, attributes: Option<&XmlParserSdkView>)
        -> Result<Option<Reference>> {
        // SDK handles keep these actual synchronous constructor arguments paired.
        unsafe { self.base().on_create_view(parent, name, context, attributes) }
    }
}

/// Runs Activity.onCreatePanelMenu's superclass body with this same component's virtual options hook.
pub fn super_on_create_panel_menu<T: ActivityComponent>(
    activity: &T, feature: i32, menu: &native_view_client::menu::Menu,
) -> Result<bool> {
    if feature != 0 { return Ok(false); }
    let shown = activity.on_create_options_menu(menu)?;
    Ok(shown | activity.base().create_fragment_options_menu(menu)?)
}

/// Runs Activity.onPreparePanel's superclass body with this same component's virtual options hook.
pub fn super_on_prepare_panel<T: ActivityComponent>(
    activity: &T, feature: i32, menu: &native_view_client::menu::Menu,
) -> Result<bool> {
    if feature != 0 { return Ok(true); }
    let shown = activity.on_prepare_options_menu(menu)?;
    Ok(shown | activity.base().prepare_fragment_options_menu(menu)?)
}

/// Inherits the typed primary Window callback. It invokes the same Activity's
/// legacy override before falling back to the ActionBar.
pub fn super_on_window_starting_action_mode<T: ActivityComponent>(
    activity: &T, request: &WindowActionModeRequest<'_>,
) -> Result<Option<ActionMode>> {
    if let Some(start) = T::OVERRIDES.on_window_starting_action_mode_legacy {
        start(activity, request)
    } else {
        request.inherited()
    }
}

/// Encodes the ASCII binary class names in the original selected product manifests.
pub const fn ascii_class<const N: usize>(name: &str) -> [u16; N] {
    let bytes = name.as_bytes();
    assert!(bytes.len() == N);
    let mut units = [0; N];
    let mut i = 0;
    while i < N {
        assert!(bytes[i].is_ascii());
        units[i] = bytes[i] as u16;
        i += 1;
    }
    units
}

struct Instance<T> {
    activity: Rc<T>,
    // The inherited resource getter can run on a Binder thread. It borrows only this
    // reference to the same Framework base and never reads the main-local Rc.
    resources: SharedReference,
}

/// One writable result, consumed by the selected original constructor.
pub struct SelectedActivity<'a>(&'a mut FactoryResult);

impl SelectedActivity<'_> {
    /// Transfers the actual derived Activity and one independent original base lease.
    pub fn publish<T: ActivityComponent>(self, activity: Rc<T>) {
        let base = activity.base().base_reference();
        // The constructor-issued Framework Activity reference supports this resource read on Binder.
        let resources = unsafe { SharedReference::from_owned(base.clone()) };
        let instance = Box::new(Instance { activity, resources });
        *self.0 = FactoryResult {
            struct_size: size_of::<FactoryResult>() as u32,
            base_present: 1,
            component: Component {
                struct_size: size_of::<Component>() as u32,
                interface_abi_version: T::INTERFACE_VERSION,
                interface_struct_size: size_of::<abi::Operations>() as u32,
                reserved: 0,
                instance: Box::into_raw(instance).cast(),
                operations: ptr::from_ref(operations::<T>()).cast(),
                destroy_instance: Some(destroy::<T>),
                application_base: native_application_abi::ReferenceTransfer::empty(),
            },
            base: ReferenceTransfer::from_reference(base),
            actual_class_name: T::CLASS.as_ptr(),
            actual_class_name_length: T::CLASS.len(),
        };
    }
}

/// Validates the host envelope before the package chooses its actual constructor.
///
/// # Safety
/// The image host lends the live request and exclusive writable result on the Activity owner.
pub unsafe fn instantiate(
    request: *const FactoryRequest, output: *mut FactoryResult,
    select: impl FnOnce(&[u8], SelectedActivity<'_>) -> Result,
) -> *mut c_void {
    invoke(|| {
        let output = unsafe { output.as_mut() }.ok_or_else(|| failure("null Activity factory result"))?;
        *output = FactoryResult {
            struct_size: size_of::<FactoryResult>() as u32, base_present: 0,
            component: empty_component(), base: ReferenceTransfer::empty(),
            actual_class_name: ptr::null(), actual_class_name_length: 0,
        };
        let request = unsafe { request.as_ref() }.ok_or_else(|| failure("null Activity factory request"))?;
        if request.struct_size != size_of::<FactoryRequest>() as u32 || request.interface_abi_version != 6
            || request.class_name.data.is_null() || request.class_name.size > isize::MAX as usize
            || (request.payload_size != 0 && request.payload.is_null()) {
            return Err(failure("unpaired Activity factory input"));
        }
        let name = unsafe { std::slice::from_raw_parts(request.class_name.data, request.class_name.size) };
        select(name, SelectedActivity(output))
    })
}

// API: M:android.app.AppComponentFactory#instantiateActivity(ClassLoader,String,android.content.Intent)
unsafe extern "C" fn destroy<T: ActivityComponent>(instance: *mut c_void) {
    if !instance.is_null() { drop(unsafe { Box::from_raw(instance.cast::<Instance<T>>()) }); }
}

pub(super) fn invoke(call: impl FnOnce() -> Result) -> *mut c_void {
    catch_unwind(AssertUnwindSafe(call)).unwrap_or_else(|_| Err(failure("Activity callback panicked")))
        .err().map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

fn failure(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData, message))
}

// All callers are the image callbacks retaining this exact main-local Activity.
unsafe fn activity<'a, T: ActivityComponent>(instance: *mut c_void) -> Result<&'a T> {
    let instance = unsafe { instance.cast::<Instance<T>>().as_ref() }
        .ok_or_else(|| failure("null Activity instance"))?;
    Ok(instance.activity.as_ref())
}

// API: M:android.app.Activity#onCreate(android.os.Bundle), M:android.app.Activity#onStart(), M:android.app.Activity#onResume(), M:android.app.Activity#onPause(), M:android.app.Activity#onStop(), M:android.app.Activity#onDestroy()
unsafe extern "C" fn dispatch<T: ActivityComponent>(instance: *mut c_void, request: *const abi::LifecycleRequest)
    -> *mut c_void {
    invoke(|| {
        let request = unsafe { request.as_ref() }.ok_or_else(|| failure("null Activity lifecycle request"))?;
        if request.struct_size != size_of::<abi::LifecycleRequest>() as u32 {
            return Err(failure("Activity lifecycle layout mismatch"));
        }
        if !Looper::is_current_main_thread() {
            return Err(failure("Activity lifecycle reached another owner"));
        }
        let activity = unsafe { activity::<T>(instance) }?;
        let owner = unsafe { request.activity.as_ref() }.ok_or_else(|| failure("actual Activity lease missing"))?;
        let state = unsafe { request.state.as_ref() };
        let persistent = unsafe { request.persistent_state.as_ref() };
        let event = match request.operation {
            1 if request.persistent_overload => Lifecycle::CreatePersistent(state, persistent),
            1 => Lifecycle::Create(state),
            2 => Lifecycle::Start,
            3 => Lifecycle::Resume,
            4 => Lifecycle::Pause,
            5 => Lifecycle::Stop,
            6 => Lifecycle::Destroy,
            7 if request.persistent_overload => Lifecycle::PostCreatePersistent(state, persistent),
            7 => Lifecycle::PostCreate(state),
            8 => Lifecycle::PostResume,
            9 => Lifecycle::StateNotSaved,
            10 => Lifecycle::EnterAnimationComplete,
            11 => Lifecycle::AttachedToWindow,
            12 => Lifecycle::DetachedFromWindow,
            13 => Lifecycle::Restart,
            14 if request.persistent_overload => Lifecycle::SavePersistent(state, persistent),
            14 => Lifecycle::Save(state),
            15 if request.persistent_overload => Lifecycle::RestorePersistent(state, persistent),
            15 => Lifecycle::Restore(state),
            16 => Lifecycle::PictureInPictureRequested,
            17 => Lifecycle::UserLeaveHint,
            _ => return Err(failure("unpaired Activity lifecycle operation")),
        };
        activity.lifecycle(event, owner)
    })
}

fn operations<T: ActivityComponent>() -> &'static abi::Operations {
    const { &abi::Operations {
        struct_size: size_of::<abi::Operations>() as u32,
        reserved: 0,
        domain: 0x4143_5449_5649_5459,
        dispatch: Some(dispatch::<T>),
        on_configuration_changed: Some(configuration::<T>),
        on_picture_in_picture_mode_changed: Some(picture_in_picture),
        on_multi_window_mode_changed: Some(multi_window),
        on_apply_theme_resource: Some(apply_theme::<T>),
        on_window_attributes_changed: Some(window_attributes::<T>),
        on_create_view: Some(create_view::<T>),
        object_to_string: Some(object_text::<T>),
        get_theme: Some(get_theme::<T>),
        get_resources: Some(get_resources::<T>),
        on_create_view_legacy: Some(create_view_legacy::<T>),
        attach_base_context: Some(attach_base::<T>),
        on_title_changed: Some(title_changed::<T>),
        on_top_resumed_activity_changed: Some(top_resumed::<T>),
        is_finishing: Some(is_finishing::<T>),
        is_destroyed: Some(is_destroyed::<T>),
        on_content_changed: Some(content_changed::<T>),
        get_window_manager: Some(window_manager::<T>),
        get_base_context: Some(base_context::<T>),
        on_create_description: Some(create_description::<T>),
        get_window: Some(window::<T>),
        on_window_focus_changed: Some(window_focus::<T>),
        panel_content: Some(panel_content::<T>),
        options_item: Some(options_item::<T>),
        on_navigate_up: Some(navigate_up::<T>),
        create_declared_view: if T::OVERRIDES.declared_view.is_some() { Some(declared_view::<T>) } else { None },
        create_declared_fragment: if T::OVERRIDES.declared_fragment.is_some() { Some(declared_fragment::<T>) } else { None },
        inflation: if T::OVERRIDES.inflation.is_some() { Some(inflation::<T>) } else { None },
        dispatch_touch_event: Some(dispatch_touch::<T>),
        on_touch_event: Some(touch::<T>),
        on_user_interaction: Some(user_interaction::<T>),
        finish: Some(finish::<T>),
        on_trim_memory: Some(trim_memory::<T>),
        dispatch_key_event: if T::OVERRIDES.dispatch_key_event.is_some() { Some(dispatch_key::<T>) } else { None },
        dispatch_key_shortcut_event: if T::OVERRIDES.dispatch_key_shortcut_event.is_some() { Some(dispatch_key_shortcut::<T>) } else { None },
        on_key_shortcut: if T::OVERRIDES.on_key_shortcut.is_some() { Some(key_shortcut::<T>) } else { None },
        on_key_down: if T::OVERRIDES.on_key_down.is_some() { Some(key_down::<T>) } else { None },
        on_key_up: if T::OVERRIDES.on_key_up.is_some() { Some(key_up::<T>) } else { None },
        on_back_pressed: if T::OVERRIDES.on_back_pressed.is_some() { Some(back_pressed::<T>) } else { None },
        on_new_intent: if T::OVERRIDES.on_new_intent.is_some() { Some(new_intent::<T>) } else { None },
        retain_non_configuration_instance: if T::OVERRIDES.retain_non_configuration_instance.is_some() {
            Some(retain_non_configuration::<T>)
        } else { None },
        action_mode_started: Some(action_mode_started::<T>),
        action_mode_finished: Some(action_mode_finished::<T>),
        create_context_menu: Some(create_context_menu::<T>),
        context_item: Some(context_item::<T>),
        menu_closed: Some(menu_closed::<T>),
        panel_menu: Some(panel_menu::<T>),
        create_panel_view: if T::OVERRIDES.on_create_panel_view.is_some() {
            Some(create_panel_view::<T>)
        } else { None },
        options_menu: Some(options_menu::<T>),
        menu: abi::MenuOperations {
            lookup_click: if T::MENU_CLICKS.is_empty() { None } else { Some(lookup_menu_click::<T>) },
            invoke_click: if T::MENU_CLICKS.is_empty() { None } else { Some(invoke_menu_click::<T>) },
            construct_view: if T::MENU_VIEWS.is_empty() { None } else { Some(construct_menu_view::<T>) },
            construct_provider: if T::MENU_PROVIDERS.is_empty() { None } else { Some(construct_menu_provider::<T>) },
        },
        action_mode_starting: if T::OVERRIDES.on_window_starting_action_mode.is_some()
            || T::OVERRIDES.on_window_starting_action_mode_legacy.is_some() {
            Some(action_mode_starting::<T>)
        } else { None },
    } }
}

type RawView = abi::ViewResult;

pub(super) unsafe fn nullable_text<'a>(text: *const u16, length: usize) -> Result<Option<&'a [u16]>> {
    if text.is_null() {
        if length == 0 { Ok(None) } else { Err(failure("invalid nullable Activity text")) }
    } else if length <= isize::MAX as usize / size_of::<u16>() {
        Ok(Some(unsafe { std::slice::from_raw_parts(text, length) }))
    } else {
        Err(failure("oversized Activity text"))
    }
}

unsafe fn reference_result<T: ActivityComponent>(instance: *mut c_void, output: *mut abi::ReferenceResult,
    read: impl FnOnce(&T) -> Result<Option<Reference>>) -> Result {
    let output = unsafe { output.as_mut() }.ok_or_else(|| failure("null Activity object result"))?;
    *output = abi::ReferenceResult {
        struct_size: size_of::<abi::ReferenceResult>() as u32, present: 0,
        reference: ReferenceTransfer::empty(),
    };
    if let Some(reference) = read(unsafe { activity::<T>(instance) }?)? {
        output.reference = ReferenceTransfer::from_reference(reference);
        output.present = 1;
    }
    Ok(())
}

unsafe fn view_result(output: *mut RawView, read: impl FnOnce() -> Result<Option<Reference>>) -> Result {
    let output = unsafe { output.as_mut() }.ok_or_else(|| failure("null Activity View result"))?;
    *output = RawView { struct_size: size_of::<RawView>() as u32, present: 0, view: ReferenceTransfer::empty() };
    if let Some(view) = read()? {
        output.view = ReferenceTransfer::from_reference(view);
        output.present = 1;
    }
    Ok(())
}

unsafe fn boolean(output: *mut bool, read: impl FnOnce() -> Result<bool>) -> Result {
    let output = unsafe { output.as_mut() }.ok_or_else(|| failure("null Activity boolean result"))?;
    *output = read()?;
    Ok(())
}

// API: M:android.app.Activity#onContentChanged()
unsafe extern "C" fn content_changed<T: ActivityComponent>(instance: *mut c_void) -> *mut c_void {
    invoke(|| unsafe { activity::<T>(instance) }?.base().on_content_changed())
}

// API: M:android.app.Activity#onUserInteraction()
unsafe extern "C" fn user_interaction<T: ActivityComponent>(instance: *mut c_void) -> *mut c_void {
    invoke(|| unsafe { activity::<T>(instance) }?.base().on_user_interaction())
}

// API: M:android.app.Activity#finish()
unsafe extern "C" fn finish<T: ActivityComponent>(instance: *mut c_void) -> *mut c_void {
    invoke(|| unsafe { activity::<T>(instance) }?.base().finish())
}

// API: M:android.app.Activity#getWindowManager()
unsafe extern "C" fn window_manager<T: ActivityComponent>(instance: *mut c_void, output: *mut abi::ReferenceResult) -> *mut c_void {
    invoke(|| unsafe { reference_result::<T>(instance, output, |activity| activity.base().window_manager_reference()) })
}

// API: M:android.content.ContextWrapper#getBaseContext()
unsafe extern "C" fn base_context<T: ActivityComponent>(instance: *mut c_void, output: *mut abi::ReferenceResult) -> *mut c_void {
    invoke(|| unsafe { reference_result::<T>(instance, output, |activity| activity.base().base_context()) })
}

// API: M:android.app.Activity#onCreateDescription()
unsafe extern "C" fn create_description<T: ActivityComponent>(instance: *mut c_void, output: *mut abi::ReferenceResult) -> *mut c_void {
    invoke(|| unsafe { reference_result::<T>(instance, output, |activity| activity.base().on_create_description()) })
}

// API: M:android.app.Activity#getWindow()
unsafe extern "C" fn window<T: ActivityComponent>(instance: *mut c_void, output: *mut abi::ReferenceResult) -> *mut c_void {
    invoke(|| unsafe { reference_result::<T>(instance, output, |activity| activity.base().window().map(|window| window.map(|window| window.as_reference().clone()))) })
}

// API: M:android.app.Activity#isFinishing()
unsafe extern "C" fn is_finishing<T: ActivityComponent>(instance: *mut c_void, out: *mut bool) -> *mut c_void {
    invoke(|| unsafe { boolean(out, || activity::<T>(instance)?.base().is_finishing()) })
}

// API: M:android.app.Activity#isDestroyed()
unsafe extern "C" fn is_destroyed<T: ActivityComponent>(instance: *mut c_void, out: *mut bool) -> *mut c_void {
    invoke(|| unsafe { boolean(out, || activity::<T>(instance)?.base().is_destroyed()) })
}

// API: M:android.app.Activity#dispatchTouchEvent(android.view.MotionEvent)
unsafe extern "C" fn dispatch_touch<T: ActivityComponent>(instance: *mut c_void, event: *const c_void, out: *mut bool) -> *mut c_void {
    invoke(|| unsafe { boolean(out, || activity::<T>(instance)?.dispatch_touch_event(BorrowedMotionEvent::from_raw(event))) })
}

// API: M:android.app.Activity#onTouchEvent(android.view.MotionEvent)
unsafe extern "C" fn touch<T: ActivityComponent>(instance: *mut c_void, event: *const c_void, out: *mut bool) -> *mut c_void {
    invoke(|| unsafe { boolean(out, || activity::<T>(instance)?.base().on_touch_event(BorrowedMotionEvent::from_raw(event))) })
}

// API: M:android.app.Activity#dispatchKeyEvent(android.view.KeyEvent)
unsafe extern "C" fn dispatch_key<T: ActivityComponent>(instance: *mut c_void, event: *const c_void, out: *mut bool) -> *mut c_void {
    invoke(|| unsafe { boolean(out, || T::OVERRIDES.dispatch_key_event.expect("published key callback")(
        activity::<T>(instance)?, BorrowedKeyEvent::from_raw(event))) })
}

// API: M:android.app.Activity#dispatchKeyShortcutEvent(android.view.KeyEvent)
unsafe extern "C" fn dispatch_key_shortcut<T: ActivityComponent>(instance: *mut c_void, event: *const c_void, out: *mut bool) -> *mut c_void {
    invoke(|| unsafe { boolean(out, || T::OVERRIDES.dispatch_key_shortcut_event.expect("published shortcut dispatcher")(
        activity::<T>(instance)?, BorrowedKeyEvent::from_raw(event))) })
}

// API: M:android.app.Activity#onKeyShortcut(int,android.view.KeyEvent)
unsafe extern "C" fn key_shortcut<T: ActivityComponent>(instance: *mut c_void, code: i32, event: *const c_void, out: *mut bool) -> *mut c_void {
    invoke(|| unsafe { boolean(out, || T::OVERRIDES.on_key_shortcut.expect("published key shortcut callback")(
        activity::<T>(instance)?, code, BorrowedKeyEvent::from_raw(event))) })
}

// API: M:android.app.Activity#onKeyDown(int,android.view.KeyEvent)
unsafe extern "C" fn key_down<T: ActivityComponent>(instance: *mut c_void, event: *const c_void, out: *mut bool) -> *mut c_void {
    invoke(|| unsafe { boolean(out, || T::OVERRIDES.on_key_down.expect("published key callback")(
        activity::<T>(instance)?, BorrowedKeyEvent::from_raw(event))) })
}

// API: M:android.app.Activity#onKeyUp(int,android.view.KeyEvent)
unsafe extern "C" fn key_up<T: ActivityComponent>(instance: *mut c_void, event: *const c_void, out: *mut bool) -> *mut c_void {
    invoke(|| unsafe { boolean(out, || T::OVERRIDES.on_key_up.expect("published key callback")(
        activity::<T>(instance)?, BorrowedKeyEvent::from_raw(event))) })
}

// API: M:android.content.ContextWrapper#attachBaseContext(android.content.Context)
unsafe extern "C" fn attach_base<T: ActivityComponent>(instance: *mut c_void, context: *const ContextArgument) -> *mut c_void {
    invoke(|| unsafe { activity::<T>(instance)?.base().attach_base_context(context.as_ref()) })
}

// API: M:android.app.Activity#onCreatePanelMenu(int,android.view.Menu), M:android.app.Activity#onPreparePanel(int,android.view.View,android.view.Menu)
unsafe extern "C" fn panel_content<T: ActivityComponent>(instance: *mut c_void, prepare: bool, feature: i32,
    view: Option<&ViewObjectResult>, menu: &Reference, output: *mut bool) -> *mut c_void {
    invoke(|| unsafe { boolean(output, || {
        let owner = activity::<T>(instance)?;
        let menu = native_view_client::menu::Menu::from_callback_reference(menu);
        if prepare {
            let view = view.map(ScopedViewResult::borrowed);
            owner.on_prepare_panel(feature, view.as_ref().map(ScopedViewResult::view), &menu)
        } else {
            owner.on_create_panel_menu(feature, &menu)
        }
    }) })
}

// API: M:android.app.Activity#onCreateOptionsMenu(android.view.Menu), M:android.app.Activity#onPrepareOptionsMenu(android.view.Menu)
unsafe extern "C" fn options_menu<T: ActivityComponent>(instance: *mut c_void, prepare: bool,
    menu: &Reference, output: *mut bool) -> *mut c_void {
    invoke(|| unsafe { boolean(output, || {
        let owner = activity::<T>(instance)?;
        let menu = native_view_client::menu::Menu::from_callback_reference(menu);
        if prepare { owner.on_prepare_options_menu(&menu) } else { owner.on_create_options_menu(&menu) }
    }) })
}

// API: M:android.app.Activity#onCreatePanelView(int)
unsafe extern "C" fn create_panel_view<T: ActivityComponent>(instance: *mut c_void, feature: i32,
    output: *mut RawView) -> *mut c_void {
    invoke(|| unsafe { view_result(output, || {
        let create = T::OVERRIDES.on_create_panel_view.expect("published panel View override");
        let view = create(activity::<T>(instance)?, feature)?;
        Ok(view.map(|view| view.view().as_reference().clone()))
    }) })
}

// API: M:android.view.MenuInflater#inflate(int,android.view.Menu)
unsafe extern "C" fn lookup_menu_click<T: ActivityComponent>(
    name: *const u16, length: usize, present: *mut bool, output: *mut abi::ResolvedMenuClick,
) -> *mut c_void {
    invoke(|| unsafe {
        let name = std::slice::from_raw_parts(name, length);
        let declared = T::MENU_CLICKS.iter().enumerate().find(|(_, method)| method.name == name);
        if let Some((index, method)) = declared {
            let needs_activity = matches!(method.method, MenuClickMethod::Activity(_));
            output.write(abi::ResolvedMenuClick { index, needs_activity });
        }
        present.write(declared.is_some());
        Ok(())
    })
}

// API: M:android.view.MenuItem.OnMenuItemClickListener#onMenuItemClick(android.view.MenuItem)
unsafe extern "C" fn invoke_menu_click<T: ActivityComponent>(instance: *const c_void, index: usize,
    item: &Reference, output: *mut bool,
) -> *mut c_void {
    invoke(|| unsafe { boolean(output, || {
        let method = T::MENU_CLICKS.get(index).ok_or_else(|| failure("unknown XML menu method"))?;
        let item = MenuItem::from_callback_reference(item);
        match method.method {
            MenuClickMethod::Activity(call) => call(activity::<T>(instance.cast_mut())?, &item),
            MenuClickMethod::Caller(call) => call(&item),
        }
    }) })
}

// API: M:android.view.MenuInflater#inflate(int,android.view.Menu)
unsafe extern "C" fn construct_menu_view<T: ActivityComponent>(
    name: *const u16, length: usize, context: &ConstructorContext, present: *mut bool, output: *mut Reference,
) -> *mut c_void {
    invoke(|| unsafe {
        let name = std::slice::from_raw_parts(name, length);
        let view = T::MENU_VIEWS.iter().find(|class| class.name == name)
            .map(|class| (class.construct)(context)).transpose()?;
        emit_menu_view(view, present, output);
        Ok(())
    })
}

// API: M:android.view.MenuInflater#inflate(int,android.view.Menu)
unsafe extern "C" fn construct_menu_provider<T: ActivityComponent>(
    name: *const u16, length: usize, context: &ConstructorContext, present: *mut bool, output: *mut Reference,
) -> *mut c_void {
    invoke(|| unsafe {
        let name = std::slice::from_raw_parts(name, length);
        let provider = T::MENU_PROVIDERS.iter().find(|class| class.name == name)
            .map(|class| (class.construct)(context)).transpose()?;
        emit_menu_provider(provider, present, output);
        Ok(())
    })
}

// API: M:android.app.Activity#onOptionsItemSelected(android.view.MenuItem)
unsafe extern "C" fn options_item<T: ActivityComponent>(instance: *mut c_void, item: &Reference, output: *mut bool) -> *mut c_void {
    invoke(|| unsafe { boolean(output, || {
        let item = native_view_client::menu::MenuItem::from_callback_reference(item);
        activity::<T>(instance)?.on_options_item_selected(&item)
    }) })
}

// API: M:android.app.Activity#onCreateContextMenu(android.view.ContextMenu,android.view.View,android.view.ContextMenu.ContextMenuInfo)
unsafe extern "C" fn create_context_menu<T: ActivityComponent>(instance: *mut c_void, menu: &Reference,
    view: &ViewObjectResult, info: Option<&Reference>) -> *mut c_void {
    invoke(|| unsafe {
        let menu = native_view_client::menu::ContextMenu::from_callback_reference(menu);
        let info = info.map(|info| native_view_client::menu::ContextMenuInfo::from_callback_reference(info));
        activity::<T>(instance)?.on_create_context_menu(&menu, ScopedViewResult::borrowed(view).view(), info.as_ref())
    })
}

// API: M:android.app.Activity#onContextItemSelected(android.view.MenuItem)
unsafe extern "C" fn context_item<T: ActivityComponent>(instance: *mut c_void, item: &Reference, output: *mut bool) -> *mut c_void {
    invoke(|| unsafe { boolean(output, || {
        let item = native_view_client::menu::MenuItem::from_callback_reference(item);
        activity::<T>(instance)?.on_context_item_selected(&item)
    }) })
}

// API: M:android.app.Activity#onOptionsMenuClosed(android.view.Menu), M:android.app.Activity#onContextMenuClosed(android.view.Menu)
unsafe extern "C" fn menu_closed<T: ActivityComponent>(
    instance: *mut c_void, context: bool, menu: Option<&Reference>,
) -> *mut c_void {
    invoke(|| unsafe {
        let activity = activity::<T>(instance)?;
        let menu = menu.map(|menu| native_view_client::menu::Menu::from_callback_reference(menu));
        if context {
            activity.on_context_menu_closed(menu.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)
        } else {
            activity.on_options_menu_closed(menu.as_ref())
        }
    })
}

// API: M:android.app.Activity#onMenuOpened(int,android.view.Menu), M:android.app.Activity#onPanelClosed(int,android.view.Menu)
unsafe extern "C" fn panel_menu<T: ActivityComponent>(
    instance: *mut c_void, opening: bool, feature: i32, menu: Option<&Reference>, accepted: *mut bool,
) -> *mut c_void {
    invoke(|| unsafe {
        let activity = activity::<T>(instance)?;
        let menu = menu.map(|menu| native_view_client::menu::Menu::from_callback_reference(menu));
        if opening {
            accepted.write(activity.on_menu_opened(feature, menu.as_ref())?);
        } else {
            activity.on_panel_closed(feature, menu.as_ref())?;
        }
        Ok(())
    })
}

// API: M:android.app.Activity#onNavigateUp()
unsafe extern "C" fn navigate_up<T: ActivityComponent>(instance: *mut c_void, output: *mut bool) -> *mut c_void {
    invoke(|| unsafe { boolean(output, || activity::<T>(instance)?.on_navigate_up()) })
}

// API: M:android.app.Activity#onActionModeStarted(android.view.ActionMode)
unsafe extern "C" fn action_mode_started<T: ActivityComponent>(instance: *mut c_void,
    mode: &Reference, member: &Reference) -> *mut c_void {
    invoke(|| {
        let activity = unsafe { activity::<T>(instance)? };
        let mode = unsafe { native_view_client::action_mode::ActionMode::from_callback_reference(mode) };
        let member = unsafe { native_view_client::action_mode::ActionModeMember::from_callback_reference(member) };
        activity.on_action_mode_started(&mode, &member)
    })
}

// API: M:android.app.Activity#onWindowStartingActionMode(android.view.ActionMode.Callback,int), M:android.app.Activity#onWindowStartingActionMode(android.view.ActionMode.Callback)
unsafe extern "C" fn action_mode_starting<T: ActivityComponent>(instance: *mut c_void,
    start: &WindowActionModeStart<'_>, present: &mut bool, output: *mut Reference) -> *mut c_void {
    invoke(|| {
        let activity = unsafe { activity::<T>(instance)? };
        let request = unsafe { WindowActionModeRequest::from_owner(start) };
        let mode = if let Some(start) = T::OVERRIDES.on_window_starting_action_mode {
            start(activity, &request, 0)? // TYPE_PRIMARY from DecorView.
        } else {
            super_on_window_starting_action_mode(activity, &request)?
        };
        *present = mode.is_some();
        if let Some(mode) = mode { unsafe { output.write(mode.into_reference()) }; }
        Ok(())
    })
}

// API: M:android.app.Activity#onActionModeFinished(android.view.ActionMode)
unsafe extern "C" fn action_mode_finished<T: ActivityComponent>(instance: *mut c_void,
    mode: &Reference) -> *mut c_void {
    invoke(|| {
        let activity = unsafe { activity::<T>(instance)? };
        let mode = unsafe { native_view_client::action_mode::ActionMode::from_callback_reference(mode) };
        activity.on_action_mode_finished(&mode)
    })
}

// API: M:android.app.Activity#onTitleChanged(CharSequence,int)
unsafe extern "C" fn title_changed<T: ActivityComponent>(instance: *mut c_void, title: *const u16,
    len: usize, color: i32) -> *mut c_void {
    invoke(|| unsafe { activity::<T>(instance)?.base().on_title_changed(nullable_text(title, len)?, color) })
}

// API: M:android.app.Activity#onTopResumedActivityChanged(boolean)
unsafe extern "C" fn top_resumed<T: ActivityComponent>(instance: *mut c_void, top: bool) -> *mut c_void {
    invoke(|| unsafe { activity::<T>(instance) }?.base().on_top_resumed_activity_changed(top))
}

// API: M:android.app.Activity#onWindowFocusChanged(boolean)
unsafe extern "C" fn window_focus<T: ActivityComponent>(instance: *mut c_void, focused: bool) -> *mut c_void {
    invoke(|| unsafe { activity::<T>(instance) }?.on_window_focus_changed(focused))
}

// API: M:android.app.Activity#onWindowAttributesChanged(android.view.WindowManager.LayoutParams)
unsafe extern "C" fn window_attributes<T: ActivityComponent>(instance: *mut c_void, attrs: *const LayoutParams) -> *mut c_void {
    invoke(|| unsafe { activity::<T>(instance)?.base().on_window_attributes_changed(attrs.as_ref()) })
}

// API: M:android.app.Activity#onConfigurationChanged(android.content.res.Configuration)
unsafe extern "C" fn configuration<T: ActivityComponent>(instance: *mut c_void, arg: *const Configuration) -> *mut c_void {
    invoke(|| {
        let arg = unsafe { arg.as_ref() }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { activity::<T>(instance) }?.on_configuration_changed(arg)
    })
}

// API: M:android.app.Activity#onPictureInPictureModeChanged(boolean,android.content.res.Configuration)
unsafe extern "C" fn picture_in_picture(_: *mut c_void, _: bool, _: *const Configuration) -> *mut c_void {
    failure("inherited Activity PiP overload body unpaired").into_owned_handle()
}

// API: M:android.app.Activity#onMultiWindowModeChanged(boolean,android.content.res.Configuration)
unsafe extern "C" fn multi_window(_: *mut c_void, _: bool, _: *const Configuration) -> *mut c_void {
    failure("inherited Activity multi-window overload body unpaired").into_owned_handle()
}

// API: M:android.app.Activity#onTrimMemory(int)
unsafe extern "C" fn trim_memory<T: ActivityComponent>(instance: *mut c_void, level: i32) -> *mut c_void {
    invoke(|| unsafe { activity::<T>(instance) }?.on_trim_memory(level))
}

// API: M:android.app.Activity#onBackPressed()
unsafe extern "C" fn back_pressed<T: ActivityComponent>(instance: *mut c_void) -> *mut c_void {
    invoke(|| T::OVERRIDES.on_back_pressed.expect("published back callback")(unsafe { activity::<T>(instance) }?))
}

// API: M:android.app.Activity#onNewIntent(android.content.Intent)
unsafe extern "C" fn new_intent<T: ActivityComponent>(instance: *mut c_void, intent: *const Reference) -> *mut c_void {
    invoke(|| {
        let intent = unsafe { intent.as_ref() }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let intent = unsafe { Intent::from_owned_reference(intent.clone()) };
        T::OVERRIDES.on_new_intent.expect("published Intent callback")(unsafe { activity::<T>(instance) }?, &intent)
    })
}

// API: M:android.app.Activity#onRetainNonConfigurationInstance()
unsafe extern "C" fn retain_non_configuration<T: ActivityComponent>(instance: *mut c_void,
    output: *mut abi::ReferenceResult) -> *mut c_void {
    invoke(|| unsafe { reference_result::<T>(instance, output,
        T::OVERRIDES.retain_non_configuration_instance.expect("published non-configuration callback")) })
}

// API: M:java.lang.Object#toString()
unsafe extern "C" fn object_text<T: ActivityComponent>(instance: *mut c_void, present: *mut bool,
    output: *mut c_void, emit: unsafe extern "C" fn(*mut c_void, *const u16, usize)) -> *mut c_void {
    invoke(|| {
        let text = unsafe { activity::<T>(instance) }?.object_text()?;
        unsafe { emit(output, text.as_ptr(), text.len()); present.write(true); }
        Ok(())
    })
}

// API: M:android.view.ContextThemeWrapper#onApplyThemeResource(android.content.res.Resources.Theme,int,boolean)
unsafe extern "C" fn apply_theme<T: ActivityComponent>(instance: *mut c_void, view: *const Theme,
    resource: u32, first: bool) -> *mut c_void {
    invoke(|| {
        let activity = unsafe { activity::<T>(instance) }?;
        let theme = unsafe { view.as_ref() }.ok_or_else(|| failure("null Theme callback view"))?;
        if !theme.has_original_owner() {
            return Err(failure("unpaired Theme callback handle"));
        }
        activity.base().on_apply_theme_resource(theme, resource, first)
    })
}

// API: M:android.content.ContextWrapper#getTheme()
unsafe extern "C" fn get_theme<T: ActivityComponent>(instance: *mut c_void, output: *mut abi::ThemeResult) -> *mut c_void {
    invoke(|| {
        let output = unsafe { output.as_mut() }.ok_or_else(|| failure("null Activity Theme result"))?;
        *output = abi::ThemeResult::new(None);
        let theme = unsafe { activity::<T>(instance) }?.base().theme()?;
        *output = abi::ThemeResult::new(theme);
        Ok(())
    })
}

// API: M:android.content.ContextWrapper#getResources()
unsafe extern "C" fn get_resources<T: ActivityComponent>(instance: *mut c_void,
    output: *mut abi::ResourcesResult) -> *mut c_void {
    invoke(|| {
        let output = unsafe { output.as_mut() }.ok_or_else(|| failure("null Activity Resources result"))?;
        *output = abi::ResourcesResult::new(None);
        let instance = ptr::NonNull::new(instance.cast::<Instance<T>>())
            .ok_or_else(|| failure("null Activity instance"))?;
        // The independent host lease keeps this allocation stable across Binder calls.
        // Never form a reference to Instance or its main-local Activity here.
        let resource_base = unsafe { &*ptr::addr_of!((*instance.as_ptr()).resources) };
        if let Some(resources) = super::inherited_resources(resource_base.as_reference())? {
            let view = resources.into_sdk_view().ok_or_else(|| failure("missing original Resources SDK view"))?;
            *output = abi::ResourcesResult::new(Some(view));
        }
        Ok(())
    })
}

// API: M:android.app.Activity#onCreateView(android.view.View,String,android.content.Context,android.util.AttributeSet)
unsafe extern "C" fn create_view<T: ActivityComponent>(instance: *mut c_void, parent: *const View<'_>,
    name: *const u16, len: usize, context: *const ConstructorContext, attrs: *const XmlParserSdkView,
    output: *mut RawView) -> *mut c_void {
    invoke(|| unsafe { view_result(output, || activity::<T>(instance)?.on_create_view(
        parent.as_ref(), nullable_text(name, len)?, context.as_ref(), attrs.as_ref())) })
}

// API: M:android.app.Activity#onCreateView(String,android.content.Context,android.util.AttributeSet)
unsafe extern "C" fn create_view_legacy<T: ActivityComponent>(instance: *mut c_void, name: *const u16,
    len: usize, context: *const ContextArgument, attrs: *const XmlParserSdkView, output: *mut RawView) -> *mut c_void {
    invoke(|| unsafe { view_result(output, || activity::<T>(instance)?.base().on_create_view_legacy(
        nullable_text(name, len)?, context.as_ref(), attrs.as_ref())) })
}

// API: M:android.view.LayoutInflater#createView(android.content.Context,String,String,android.util.AttributeSet)
unsafe extern "C" fn declared_view<T: ActivityComponent>(instance: *mut c_void, name: *const u16,
    len: usize, context: *const ConstructorContext, attrs: *const XmlParserSdkView, output: *mut RawView) -> *mut c_void {
    invoke(|| unsafe { view_result(output, || {
        let name = nullable_text(name, len)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let context = context.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let attrs = attrs.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let view = T::OVERRIDES.declared_view.expect("published View constructor")(activity::<T>(instance)?, name, context, attrs)?;
        Ok(view.map(|view| view.view().as_reference().clone()))
    }) })
}

// API: M:android.app.Fragment#instantiate(android.content.Context,String)
unsafe extern "C" fn declared_fragment<T: ActivityComponent>(instance: *mut c_void, name: *const u16,
    len: usize, context: *const ConstructorContext, output: *mut RawView) -> *mut c_void {
    invoke(|| unsafe { view_result(output, || {
        let name = nullable_text(name, len)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let context = context.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        T::OVERRIDES.declared_fragment.expect("published Fragment constructor")(activity::<T>(instance)?, name, context).map(Some)
    }) })
}

// API: M:android.app.Activity#onCreateView(android.view.View,String,android.content.Context,android.util.AttributeSet)
unsafe extern "C" fn inflation<T: ActivityComponent>(instance: *mut c_void, output: *mut Inflation) -> *mut c_void {
    invoke(|| {
        let value = T::OVERRIDES.inflation.expect("published inflation callback")(unsafe { activity::<T>(instance) }?);
        unsafe { output.write(value) };
        Ok(())
    })
}

