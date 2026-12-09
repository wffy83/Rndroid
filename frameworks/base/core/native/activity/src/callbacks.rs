// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Activity.java
// Copyright (C) 2006 The Android Open Source Project

//! Activity's original APP callbacks share one main-local component/code lease.
//! The inward GC edges are weak; an outward or active interface retains the same component,
//! including before ActivityThread publishes its original r.activity field.
use crate::native_activity::ActivityBaseReference;
use native_application_abi::{Reference, SourceLease};
use native_handler_runtime::CallbackFailure;
use crate::native_handler_runtime_owner::MainQueueLocalLease;
use crate::native_layout_inflater::{Factory2Transport, InflatedViewReference};
use crate::native_activity_client::image_abi::{ConstructMenuClass, InvokeMenuClick, MenuOperations, ResolvedMenuClick};
use crate::native_view::object_abi::ConstructorContext;
use crate::native_toolbar::action_mode::{abi::Starting as ActionModeStart, sdk as action_mode_sdk,
    Callback as ModeCallback, StandaloneActionMode};
use native_system_resources_client::{Resources, Theme, XmlParserSdkView};
use crate::native_window::WindowAttributesReference;
use std::rc::Rc;
use std::sync::{Arc, Weak};
use std::ffi::c_void;


/// The selected component's original Activity overrides. The concrete APP reader implements
/// every method by its actual same-version table; there are no default callback successes.
pub trait ActivityCallbacks {
    /// Retains the actual Activity image independently of its component instance.
    fn activity_code_source(&self) -> native_application_abi::SourceLease;
    /// Class-level MenuInflater lookup and constructors. These never read this instance.
    fn menu_operations(&self) -> MenuOperations<ConstructorContext>;
    /// Original receiver for an Activity method. Call only with a live owner loan.
    fn menu_instance(&self) -> *const c_void;
    /// Whether the image declares either original primary ActionMode start callback.
    fn overrides_primary_action_mode(&self) -> bool;
    /// Calls the same Activity's original Window callback with the wrapped request.
    #[allow(private_interfaces, reason = "The mode and original start request stay inside Framework")]
    fn on_window_starting_action_mode(&self, request: &ActionModeStart<'_>)
        -> Result<Option<Arc<StandaloneActionMode>>, CallbackFailure>;
    /// Actual APP Window.Callback and Activity virtuals; no inherited substitute at this edge.
    fn dispatch_touch_event(&self, event: &crate::native_motion_event::MotionEvent) -> Result<bool, CallbackFailure>;
    /// Actual Activity virtual dispatchKeyEvent on the original main owner.
    fn dispatch_key_event(&self, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure>;
    /// Actual Activity dispatchKeyShortcutEvent on the original main owner.
    fn dispatch_key_shortcut_event(&self, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure>;
    /// Original onKeyShortcut on the same Activity once its View hierarchy declines it.
    fn on_key_shortcut(&self, key_code: i32, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure>;
    /// The original Activity key-down callback, including actual APP overrides.
    fn on_key_down(&self, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure>;
    /// The original Activity key-up callback, including actual APP overrides.
    fn on_key_up(&self, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure>;
    /// The actual Activity's legacy Back callback on the original main owner.
    fn on_back_pressed(&self) -> Result<(), CallbackFailure>;
    /// The same component's virtual unhandled-touch callback.
    fn on_touch_event(&self, event: &crate::native_motion_event::MotionEvent) -> Result<bool, CallbackFailure>;
    /// The same component's virtual user-interaction notification on DOWN or user leaving.
    fn on_user_interaction(&self) -> Result<(), CallbackFailure>;
    /// Original onNewIntent virtual call with Instrumentation's actual Intent copy.
    fn on_new_intent(&self, intent: &Reference) -> Result<(), CallbackFailure>;
    /// Picture-in-picture request callback, whose return value Instrumentation discards.
    fn on_picture_in_picture_requested(&self) -> Result<(), CallbackFailure>;
    /// The component's virtual user-leave hint after onUserInteraction.
    fn on_user_leave_hint(&self) -> Result<(), CallbackFailure>;
    /// The same component's virtual finish, including an actual APP override.
    fn finish(&self) -> Result<(), CallbackFailure>;

    /// Issue the actual typed resident inflation facet on the original owner.
    /// None preserves a MAIN-only component; it is not a successful virtual call.
    fn inflation_callbacks(&self)->Result<Option<Arc<dyn ActivityInflationCallbacks>>,CallbackFailure>;
    /// Same LoadedApk's finite original Fragment constructor, not a View cast.
    fn instantiate_fragment(&self,name:&[u16],context:&crate::native_view::object_abi::ConstructorContext)
        ->Result<Arc<crate::native_fragment::object::Fragment>,CallbackFailure>;
    /// The same declaring image's finite class constructors, after Factory2 null.
    /// This is not Activity.onCreateView and does not replace its original override.
    fn create_declared_view(&self, name: &[u16], context: &crate::native_view::object_abi::ConstructorContext,
        attributes: &XmlParserSdkView)
        -> Result<Option<crate::native_view::DeclaredViewResult>, CallbackFailure>;
    /// Allocating concrete component's immutable type metadata, not requested/alias name.
    fn actual_class_name(&self) -> &[u16];
    /// Virtual attachBaseContext on the actual factory-returned component.
    fn attach_base_context(&self,
        context: Option<&crate::native_context_theme_wrapper::BaseContextReference>)
        -> Result<(), CallbackFailure>;
    /// Original virtual onCreate selected by actual persistent-state nullness.
    fn on_create(&self, state: Option<&crate::native_bundle_object::BundleReference>,
        persistent_state: Option<&crate::native_persistable_bundle::PersistableBundle>)
        -> Result<(), CallbackFailure>;
    /// Original virtual onStart; success alone never writes the superclass mCalled.
    fn on_start(&self) -> Result<(), CallbackFailure>;
    /// Original virtual onRestart on the same stopped Activity.
    fn on_restart(&self) -> Result<(), CallbackFailure>;
    /// Original virtual onSaveInstanceState, preserving the distinct persistent overload.
    fn on_save_instance_state(&self, state: Option<&crate::native_bundle_object::BundleReference>,
        persistent: Option<&crate::native_persistable_bundle::PersistableBundle>, persistent_overload: bool)
        -> Result<(), CallbackFailure>;
    /// Original virtual restoration, preserving nullable state and which overload was invoked.
    fn on_restore_instance_state(&self, state: Option<&crate::native_bundle_object::BundleReference>,
        persistent: Option<&crate::native_persistable_bundle::PersistableBundle>, persistent_overload: bool)
        -> Result<(), CallbackFailure>;
    /// Original virtual onResume of this same component.
    fn on_resume(&self) -> Result<(), CallbackFailure>;
    /// Original virtual onPause, distinct from nonvirtual performPause.
    fn on_pause(&self) -> Result<(), CallbackFailure>;
    /// Original virtual onStop of this same component.
    fn on_stop(&self) -> Result<(), CallbackFailure>;
    /// Explicit original onDestroy, not final allocation or image destruction.
    fn on_destroy(&self) -> Result<(), CallbackFailure>;
    /// Original Activity.onRetainNonConfigurationInstance of this declaration.
    fn retain_non_configuration_instance(&self) -> Result<Option<Reference>, CallbackFailure>;
    /// Original onPostCreate overload; a null persistent argument does not change the overload.
    fn on_post_create(&self, state: Option<&crate::native_bundle_object::BundleReference>,
        persistent_state: Option<&crate::native_persistable_bundle::PersistableBundle>,
        persistent_overload: bool) -> Result<(), CallbackFailure>;
    /// Original virtual onPostResume with its independent superclass-call requirement.
    fn on_post_resume(&self) -> Result<(), CallbackFailure>;
    /// Original ComponentCallbacks2 virtual on this actual Activity.
    fn on_trim_memory(&self, level: i32) -> Result<(), CallbackFailure>;
    /// Actual Activity.onEnterAnimationComplete override on this same component.
    fn on_enter_animation_complete(&self) -> Result<(), CallbackFailure>;
    /// Actual Window.Callback virtual notifications on the same APP component.
    fn on_attached_to_window(&self) -> Result<(), CallbackFailure>;
    /// Original Window.Callback detachment on this same APP component.
    fn on_detached_from_window(&self) -> Result<(), CallbackFailure>;
    /// Original Window.Callback focus change with the actual received focus value.
    fn on_window_focus_changed(&self, has_focus: bool) -> Result<(), CallbackFailure>;
    /// Original onStateNotSaved virtual call, separate from H's Fragment notification.
    fn on_state_not_saved(&self) -> Result<(), CallbackFailure>;
    /// Same component's original top-resumed notification.
    fn on_top_resumed_activity_changed(&self, is_top_resumed: bool) -> Result<(), CallbackFailure>;
    /// Actual isFinishing override, not H's mirrored lifecycle state.
    fn is_finishing(&self) -> Result<bool, CallbackFailure>;
    /// Actual isDestroyed override on the same component.
    fn is_destroyed(&self) -> Result<bool, CallbackFailure>;
    /// Actual virtual getter, preserving the original nullable WindowManager object.
    fn get_window_manager(&self) -> Result<Option<Reference>, CallbackFailure>;
    /// Actual virtual getWindow result, including its original nullability.
    fn get_window(&self) -> Result<Option<Reference>, CallbackFailure>;
    /// ContextWrapper's virtual getter, not an ActivityThread reconstruction of mBase.
    fn get_base_context(&self) -> Result<Option<Reference>, CallbackFailure>;
    /// Same nullable CharSequence object returned by the actual Activity override.
    fn on_create_description(&self) -> Result<Option<Reference>, CallbackFailure>;
    /// Original nullable-title notification to this same component.
    fn on_title_changed(&self, title: Option<&[u16]>, color: i32) -> Result<(), CallbackFailure>;
    /// Original Activity panel menu create or prepare virtual.
    #[allow(private_interfaces, reason = "Menu is passed to APPs through its safe SDK")]
    fn panel_content(&self, prepare: bool, feature: i32, view: Option<&crate::native_view::ViewReference>,
        menu: &crate::native_menu::MenuBuilder) -> Result<bool, CallbackFailure>;
    /// Original Activity.onCreateOptionsMenu or onPrepareOptionsMenu.
    #[allow(private_interfaces, reason = "Menu is passed to APPs through its safe SDK")]
    fn options_menu(&self, prepare: bool, menu: &crate::native_menu::MenuBuilder) -> Result<bool, CallbackFailure>;
    /// Original nullable Activity panel View on the component owner.
    fn create_panel_view(&self, feature: i32) -> Result<Option<crate::native_view::ViewReference>, CallbackFailure>;
    /// Original Activity option selection virtual.
    #[allow(private_interfaces, reason = "MenuItem is passed to APPs through its safe SDK")]
    fn options_item(&self, item: &Arc<crate::native_menu::MenuItem>) -> Result<bool, CallbackFailure>;
    /// Original Activity context menu created by the registered View.
    #[allow(private_interfaces, reason = "ContextMenu uses the safe SDK in APPs")]
    fn create_context_menu(&self, menu: &crate::native_menu::MenuBuilder, view: &crate::native_view::ViewReference,
        info: Option<&Arc<crate::native_adapter::context_menu_info::AdapterContextMenuInfo>>) -> Result<(), CallbackFailure>;
    /// Original Activity context item selection.
    #[allow(private_interfaces, reason = "MenuItem uses the safe SDK in APPs")]
    fn context_item(&self, item: &Arc<crate::native_menu::MenuItem>) -> Result<bool, CallbackFailure>;
    /// Original options or context menu close notification on this Activity.
    #[allow(private_interfaces, reason = "Menu uses the safe SDK in APPs")]
    fn menu_closed(&self, context: bool, menu: Option<&crate::native_menu::MenuBuilder>) -> Result<(), CallbackFailure>;
    /// Original Window menu open or panel close virtual on this Activity.
    #[allow(private_interfaces, reason = "Menu uses the safe SDK in APPs")]
    fn panel_menu(&self, opening: bool, feature: i32, menu: Option<&crate::native_menu::MenuBuilder>)
        -> Result<bool, CallbackFailure>;
    /// Original Activity onNavigateUp virtual.
    fn on_navigate_up(&self) -> Result<bool, CallbackFailure>;
    /// The actual Activity's start notification and inward mode link.
    fn action_mode_started(&self, mode: &Reference, member: &Reference) -> Result<(), CallbackFailure>;
    /// The actual Activity's finish notification for this same contextual mode.
    fn action_mode_finished(&self, mode: &Reference) -> Result<(), CallbackFailure>;
    /// Object.toString is evaluated only by a reached original diagnostic branch. An APP
    /// override is not replaced with its class metadata or a framework-formatted address.
    fn object_to_string(&self) -> Result<Option<Vec<u16>>, CallbackFailure>;
    /// The actual inherited or overridden Context.getTheme of this same component.
    fn theme(&self) -> Result<Option<Theme>, CallbackFailure>;
    /// The actual inherited or overridden Context.getResources of this same component.
    fn resources(&self) -> Result<Option<Resources>, CallbackFailure>;
    /// Resource-only projection of this same virtual getter, not its returned
    /// Resources or a replacement Context. No main-local component is borrowed.
    /// # Safety
    /// Create on the component owner; retain that same component/image until the
    /// projection is destroyed. Its producer must implement this getter using
    /// only the original resource fields' thread-safe accesses on any caller.
    unsafe fn thread_safe_resources_getter(&self) -> Box<dyn ActivityResourcesGetter>;
    /// Virtual onApplyThemeResource over the same retained original Theme.
    fn on_apply_theme_resource(&self, theme: &Theme, resource: u32, first: bool)
        -> Result<(), CallbackFailure>;
    /// Original Window.Callback notification with the actual mutable LayoutParams object.
    fn on_window_attributes_changed(&self, attributes: &WindowAttributesReference)
        -> Result<(), CallbackFailure>;
    /// Original synchronous Window.Callback.onContentChanged.
    fn on_content_changed(&self) -> Result<(), CallbackFailure>;
    /// Factory2 overload with the same parent, Context and parser allocation.
    fn on_create_view(&self, parent: Option<&crate::native_view::object_abi::View<'_>>, name: Option<&[u16]>,
        context: Option<&crate::native_view::object_abi::ConstructorContext>, attributes: Option<&XmlParserSdkView>)
        -> Result<Option<InflatedViewReference>, CallbackFailure>;
    /// Distinct legacy virtual overload reached by the original Factory2 superclass.
    fn on_create_view_legacy(&self, name: Option<&[u16]>, context: Option<&Reference>,
        attributes: Option<&XmlParserSdkView>) -> Result<Option<InflatedViewReference>, CallbackFailure>;
}

/// Same Activity.getResources virtual body with its resource-only thread contract.
/// Other Activity callbacks are still main-local; this is not a Send/Sync Activity.
pub trait ActivityResourcesGetter: Send + Sync {
    /// Re-evaluate the actual getter against its live original fields on this
    /// calling thread. Legal null and original owned failures are preserved.
    fn resources(&self) -> Result<Option<Resources>, CallbackFailure>;
}

/// The SAME selected Activity's legal calling-thread inflation projection.
/// Concrete APP issuance proves Arc payload + erased captures; these facts never
/// make the lifecycle component or arbitrary callbacks thread-safe.
pub trait ActivityInflationCallbacks:Send+Sync {
    /// Actual declaring-class fact selecting the inherited Context.getResources body.
    fn inherited_resources(&self)->bool;
    /// Actual declaring-class fact selecting the inherited Context.getTheme body.
    fn inherited_theme(&self)->bool;
    /// Actual declaring-class fact selecting inherited onApplyThemeResource.
    fn inherited_apply_theme(&self)->bool;
    /// Actual declaring-class fact selecting the inherited legacy onCreateView body.
    fn inherited_legacy(&self)->bool;
    /// Calls this same Activity's resident Factory2 override with the original nullable
    /// parent/name/Context/parser inputs, preserving a null view and the original failure.
    /// # Safety
    /// Invoke only on a calling thread permitted by this constructor-issued resident
    /// facet. The same complete Activity fields and independent image, and every
    /// present argument's original issuer, stay rooted through invocation, returned
    /// object/failure adoption and final foreign release RETURN; no MAIN Rc is borrowed.
    unsafe fn on_create_view(&self,parent:Option<&crate::native_view::object_abi::View<'_>>,name:Option<&[u16]>,
        context:Option<&crate::native_view::object_abi::ConstructorContext>,attributes:Option<&XmlParserSdkView>)
        ->Result<Option<InflatedViewReference>,CallbackFailure>;
    /// Outer None is the finite declaration's absence, not a null constructor result.
    /// # Safety
    /// On the actual inflation caller, the Context and parser are valid loans
    /// from their original issuers. Retain this same resident Activity, its complete
    /// fields and independent image through construction, partial-output cleanup,
    /// original failure readout and every foreign release RETURN.
    unsafe fn create_declared_view(&self, name: &[u16], context: &crate::native_view::object_abi::ConstructorContext,
        attributes:&XmlParserSdkView)->Result<Option<Option<crate::native_view::DeclaredViewResult>>,CallbackFailure>;
}

struct CallbackLease {
    // The original factory base is nonvirtual. It is never rebuilt or returned by an APP getter.
    base: ActivityBaseReference,
    // Drop its APP callback capability before the component/code root below.
    resources_getter: Option<Box<dyn ActivityResourcesGetter>>,
    inflation:Option<Arc<dyn ActivityInflationCallbacks>>,
    // Actual factory declaration captured on its original owner at pairing.
    // Later instanceof metadata reads never borrow the main-local APP Rc.
    actual_class_name:Arc<Vec<u16>>,
    menu_class: Option<Box<ActivityMenuClass>>,
    overrides_primary_action_mode: bool,
    component: MainQueueLocalLease<dyn ActivityCallbacks>,
}

struct ActivityMenuClass {
    operations: MenuOperations<ConstructorContext>,
    image: SourceLease,
}

pub(crate) struct ActivityMenuClick {
    receiver: Option<ActivityCallbackBinding>,
    invoke: InvokeMenuClick,
    index: usize,
    _image: SourceLease,
}

impl ActivityMenuClick {
    pub(crate) fn invoke(&self, item: &Reference, map_failure: impl FnOnce(CallbackFailure) -> CallbackFailure)
        -> Result<bool, CallbackFailure> {
        let activity = self.receiver.as_ref().map(ActivityCallbackBinding::retain).transpose()?;
        let component = activity.as_ref().map(|activity| activity.allocation.component.try_borrow_on_owner())
            .transpose().map_err(CallbackFailure::new)?;
        let instance = component.as_ref().map_or(std::ptr::null(), |component| component.menu_instance());
        let mut handled = false;
        let failure = unsafe { (self.invoke)(instance, self.index, item, &mut handled) };
        if failure.is_null() {
            Ok(handled)
        } else {
            Err(map_failure(unsafe { CallbackFailure::from_owned_handle(failure) }))
        }
    }
}

// Getter dispatch needs this same physical component and its actual code. It
// does not select unrelated declaration groups merely to admit the receiver.
// Complete Activity API receivers call these same original bodies below.
impl CallbackLease {
    unsafe fn apply_theme_resource(&self, theme: &Theme, resource: u32, first: bool)
        -> Result<(), CallbackFailure> {
        if self.inflation.as_ref().map_or(false,|facts|facts.inherited_apply_theme()){
            return self.base.on_apply_theme_resource(theme,resource,first);
        }
        self.component.borrow_on_owner().on_apply_theme_resource(theme, resource, first)
    }

    unsafe fn theme(&self) -> Result<Option<Theme>, CallbackFailure> {
        if self.inflation.as_ref().map_or(false,|facts|facts.inherited_theme()){
            return self.base.0.context.theme(&|| self.resources(), &|theme, resource, first|
                self.apply_theme_resource(theme, resource, first));
        }
        self.component.borrow_on_owner().theme()
    }

    unsafe fn resources(&self) -> Result<Option<Resources>, CallbackFailure> {
        if self.inflation.as_ref().map_or(false,|facts|facts.inherited_resources()){
            return self.base.resources();
        }
        self.component.borrow_on_owner().resources()
    }

    fn resources_on_calling_thread(&self) -> Result<Option<Resources>, CallbackFailure> {
        match &self.resources_getter{
            Some(getter)=>getter.resources(),
            None=>self.base.resources(),
        }
    }
}

impl crate::native_view::ContextReleaseOwner for CallbackLease {
    fn keep_through_owner_return(&self, value: Arc<dyn std::any::Any + Send + Sync>)
        -> Box<dyn Send + Sync> {
        // This is an internal Rust source on the original release fence, not
        // a new C lifecycle callback or a source attached to the resident base.
        Box::new(unsafe { self.component.with_release_rust_source(value) })
    }
}

unsafe fn complete_physical_activity(data: *mut c_void, output: *mut Reference) -> *mut c_void {
    let allocation = Arc::from_raw(data.cast::<CallbackLease>());
    let payload = ActivityPayloadPin { allocation: allocation.clone() }.context_payload_pin();
    let owner = payload.component_pin().expect("paired Activity carries original retirement owner");
    let guard = owner.pair_outward(payload);
    match ActivityCallbackReference::from_allocation(allocation) {
        Ok(source) => { output.write(source.as_reference()); drop(guard); std::ptr::null_mut() },
        Err(error) => error.into_owned_handle(),
    }
}
unsafe fn release_physical_activity(data: *mut c_void) {
    let allocation = Arc::from_raw(data.cast::<CallbackLease>());
    let payload = ActivityPayloadPin { allocation }.context_payload_pin();
    let owner = payload.component_pin().expect("paired Activity carries original retirement owner");
    // Called only after original snapshot locks end. The same MAIN release
    // fence retires the physical payload and all foreign target RETURNs.
    drop(owner.pair_outward(payload));
}

/// Same factory-paired Activity payload, without the outward Fields lease.
/// It keeps the actual base, MAIN component and its code retirement together;
/// this pin alone is not a callable or complete Activity capability.
#[derive(Clone)]
pub struct ActivityPayloadPin {
    allocation: Arc<CallbackLease>,
}
impl ActivityPayloadPin {
    /// Same original allocating base; no getter, field admission or APP borrow.
    pub fn base_reference(&self) -> ActivityBaseReference { self.allocation.base.clone() }
    /// The View/Window Context keeps the same outer payload without creating an
    /// Activity API Reference or recursively acquiring its original fields.
    pub fn context_payload_pin(&self) -> crate::native_view::ContextPayloadPin {
        let owner: Arc<dyn crate::native_view::ContextReleaseOwner> = self.allocation.clone();
        // The schema does not change this actual component's release owner or
        // select a second lifetime mechanism.
        unsafe { crate::native_view::ContextPayloadPin::from_component(self.allocation.clone(),
            Arc::as_ptr(&self.allocation.base.0) as usize, owner) }
    }
}

/// Launch's local root, then the original published Record's root. Cloning touches only this
/// opaque envelope; the foreign Rc is neither borrowed nor finally released off its owner.
#[derive(Clone)]
pub struct ActivityCallbackReference {
    allocation: Arc<CallbackLease>,
}

/// A virtual object getter's same returned object and actual Activity code root.
/// The original object data/operations remain untouched for its allocating owner to
/// project. Foreign release returns before the actual Activity/image root is retired.
pub struct ActivityObjectReference {
    reference: Reference,
    _activity: ActivityCallbackReference,
}
impl ActivityObjectReference {
    /// Borrow the original allocating owner's object, not an envelope's payload.
    pub fn as_reference(&self) -> &Reference { &self.reference }
}

/// Activity/Window/Inflater's internal back-edge to that same original component capability.
#[derive(Clone)]
pub struct ActivityCallbackBinding(Weak<CallbackLease>);
impl ActivityCallbackBinding {
    /// Pure metadata promotion for a key snapshot, without CF allocation.
    pub fn try_payload_pin(&self) -> Option<ActivityPayloadPin> {
        self.0.upgrade().map(|allocation| ActivityPayloadPin { allocation })
    }
    /// Original resident pairing, promoted only to its typed storage pin.
    pub fn payload_pin(&self) -> Result<ActivityPayloadPin, CallbackFailure> {
        self.0.upgrade().map(|allocation| ActivityPayloadPin { allocation })
            .ok_or_else(|| CallbackFailure::new(ReleasedActivityCallback))
    }
    pub(crate) fn actual_class_metadata_name(&self)->Result<Arc<Vec<u16>>,CallbackFailure>{
        self.0.upgrade().map(|allocation|allocation.actual_class_name.clone())
            .ok_or_else(||CallbackFailure::new(ReleasedActivityCallback))
    }
    /// Promote the same original callback allocation for an outward or active use.
    pub fn retain(&self) -> Result<ActivityCallbackReference, CallbackFailure> {
        let allocation = self.0.upgrade()
            .ok_or_else(|| CallbackFailure::new(ReleasedActivityCallback))?;
        ActivityCallbackReference::from_allocation(allocation)
    }
    /// Nullable promotion for the original WeakReference field. Unlike an
    /// original non-null member backedge, genuine retirement is not a failure.
    pub(in crate::native_activity) fn try_retain(&self)->Result<Option<ActivityCallbackReference>,CallbackFailure>{
        self.0.upgrade().map(ActivityCallbackReference::from_allocation).transpose()
    }
    /// Independent complete support for this same actual Context/component.
    pub fn context_support(&self) -> Result<Option<crate::native_view::ContextSupport>, CallbackFailure> {
        let allocation = self.0.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedActivityCallback))?;
        let source = ActivityCallbackReference::from_allocation(allocation.clone())?;
        let payload = source.payload_pin().context_payload_pin();
        let identity = Arc::as_ptr(&allocation.base.0) as usize;
        let owner: Arc<dyn crate::native_view::ContextReleaseOwner> = allocation;
        Ok(Some(unsafe { crate::native_view::ContextSupport::from_component(payload, source.as_reference(), identity, owner) }))
    }
    /// Borrow the actual Context receiver for its original virtual Resources
    /// getter. No unrelated Activity declaration graph is accepted for a read.
    /// # Safety
    /// The caller keeps the Context's existing physical component/code lease
    /// on its original owner through the call and final release RETURN.
    pub(in crate::native_activity) unsafe fn context_resources(&self) -> Result<Option<Resources>, CallbackFailure> {
        let allocation = self.0.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedActivityCallback))?;
        allocation.resources()
    }
    /// Same instantaneous resource-only Binder caller; never borrow MAIN Rc.
    pub(in crate::native_activity) fn context_resources_on_calling_thread(&self) -> Result<Option<Resources>, CallbackFailure> {
        let allocation = self.0.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedActivityCallback))?;
        allocation.resources_on_calling_thread()
    }
    /// Original virtual Theme getter, including lazy Resources/apply callbacks.
    /// # Safety
    /// Same actual Context and physical component/code lease on its MAIN owner;
    /// all original getter, reentry and partial-publication ordering is retained.
    pub(in crate::native_activity) unsafe fn context_theme(&self) -> Result<Option<Theme>, CallbackFailure> {
        let allocation = self.0.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedActivityCallback))?;
        allocation.theme()
    }
}

impl ActivityCallbackReference {
    pub(in crate::native_activity) unsafe fn on_picture_in_picture_requested(&self) -> Result<(), CallbackFailure> {
        self.allocation.component.borrow_on_owner().on_picture_in_picture_requested()
    }

    pub(in crate::native_activity) unsafe fn on_user_leave_hint(&self) -> Result<(), CallbackFailure> {
        self.allocation.component.borrow_on_owner().on_user_leave_hint()
    }

    /// Split the same complete receiver's physical payload from its support.
    pub fn payload_pin(&self) -> ActivityPayloadPin {
        ActivityPayloadPin { allocation: self.allocation.clone() }
    }
    /// # Safety
    /// Original synchronous XML owner and complete same Activity/image source.
    pub(in crate::native_activity) unsafe fn instantiate_fragment(&self,name:&[u16],context:&crate::native_view::object_abi::ConstructorContext)
        ->Result<Arc<crate::native_fragment::object::Fragment>,CallbackFailure>{
        self.allocation.component.borrow_on_owner().instantiate_fragment(name,context)
    }
    /// Weak inward Context/class-loader projection; active construction separately
    /// roots this original component, never a substitute current Activity.
    pub fn declared_view_constructors(&self) -> Arc<dyn crate::native_view::DeclaredViewConstructors> {
        Arc::new(DeclaredConstructors { activity: self.inward_binding() })
    }
    fn from_allocation(allocation: Arc<CallbackLease>)
        -> Result<Self, CallbackFailure> {
        Ok(Self { allocation })
    }
    /// # Safety
    /// Called once for the actual factory-returned component on the published main Looper.
    /// base is that factory result's same Framework base, not another component's base.
    /// Keep this root through attach/theme; transfer a clone into Record only at Java's
    /// original r.activity publication. Only the resource-specific virtual projection
    /// may run on another caller; all other component callbacks stay on this owner.
    pub unsafe fn new(base: ActivityBaseReference, component: Rc<dyn ActivityCallbacks>)
        -> Result<Self, CallbackFailure> {
        let mut actual_class_name=Vec::new();
        actual_class_name.try_reserve_exact(component.actual_class_name().len())
            .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        actual_class_name.extend_from_slice(component.actual_class_name());
        let inflation=component.inflation_callbacks()?;
        let resources_getter=if inflation.as_ref().map_or(false,|facts|facts.inherited_resources()){
            None
        }else{Some(component.thread_safe_resources_getter())};
        let menu_operations = component.menu_operations();
        let menu_class = (!menu_operations.is_empty()).then(|| Box::new(ActivityMenuClass {
            operations: menu_operations,
            image: component.activity_code_source(),
        }));
        let overrides_primary_action_mode = component.overrides_primary_action_mode();
        let component = MainQueueLocalLease::from_main_rc(component);
        let allocation = Arc::new(CallbackLease { base, resources_getter, inflation,
            actual_class_name:Arc::new(actual_class_name),menu_class,overrides_primary_action_mode,component });
        let capability = Self { allocation };
        let mut binding = capability.allocation.base.0.callback.lock()
            .unwrap_or_else(|error| error.into_inner());
        // This is the factory-completed pairing invariant in the unsafe caller contract,
        // not a second constructor or an Android setter exposed to H/APP code.
        assert!(binding.is_none(), "Activity component capability is created once");
        *binding = Some(capability.inward_binding());
        drop(binding);
        Ok(capability)
    }

    /// Clone this factory capability's original nonvirtual Framework base.
    pub fn base_reference(&self) -> ActivityBaseReference { self.allocation.base.clone() }
    /// Original weak member edge; not a substitute for an escaping component root.
    pub fn inward_binding(&self) -> ActivityCallbackBinding {
        ActivityCallbackBinding(Arc::downgrade(&self.allocation))
    }
    pub(crate) fn lookup_menu_click(&self, name: &[u16]) -> Result<Option<ActivityMenuClick>, CallbackFailure> {
        let Some(class) = &self.allocation.menu_class else { return Ok(None); };
        let (Some(lookup), Some(invoke)) = (class.operations.lookup_click, class.operations.invoke_click)
            else { return Ok(None); };
        let mut present = false;
        let mut method = std::mem::MaybeUninit::<ResolvedMenuClick>::uninit();
        let failure = unsafe { lookup(name.as_ptr(), name.len(), &mut present, method.as_mut_ptr()) };
        if !failure.is_null() {
            return Err(unsafe { CallbackFailure::from_owned_handle(failure) });
        }
        Ok(present.then(|| {
            let method = unsafe { method.assume_init() };
            ActivityMenuClick {
                receiver: method.needs_activity.then(|| self.inward_binding()),
                invoke,
                index: method.index,
                _image: class.image.clone(),
            }
        }))
    }

    pub(crate) fn with_menu_factory<T>(&self,
        select: impl FnOnce(MenuOperations<ConstructorContext>) -> Option<ConstructMenuClass<ConstructorContext>>,
        call: impl FnOnce(ConstructMenuClass<ConstructorContext>) -> Result<Option<T>, CallbackFailure>,
    ) -> Result<Option<T>, CallbackFailure> {
        self.allocation.menu_class.as_ref().and_then(|class| select(class.operations)).map_or(Ok(None), call)
    }
    pub(super) fn create_registered_context_menu(&self, menu: &crate::native_menu::MenuBuilder,
        view: &crate::native_view::ViewReference,
        info: Option<&Arc<crate::native_adapter::context_menu_info::AdapterContextMenuInfo>>) -> Result<(), CallbackFailure> {
        self.allocation.component.try_borrow_on_owner().map_err(CallbackFailure::new)?.create_context_menu(menu, view, info)
    }
    pub(super) fn menu_closed(&self, context: bool, menu: Option<&crate::native_menu::MenuBuilder>)
        -> Result<(), CallbackFailure> {
        self.allocation.component.try_borrow_on_owner().map_err(CallbackFailure::new)?
            .menu_closed(context, menu)
    }

    pub(super) fn options_menu(&self, prepare: bool, menu: &crate::native_menu::MenuBuilder)
        -> Result<bool, CallbackFailure> {
        self.allocation.component.try_borrow_on_owner().map_err(CallbackFailure::new)?
            .options_menu(prepare, menu)
    }

    pub(super) fn select_menu_item(&self, context: bool, item: &Arc<crate::native_menu::MenuItem>)
        -> Result<bool, CallbackFailure> {
        let component = self.allocation.component.try_borrow_on_owner().map_err(CallbackFailure::new)?;
        if context { component.context_item(item) } else { component.options_item(item) }
    }
    /// Compare original capability allocation identity.
    pub fn same_instance(&self, other: &Self) -> bool { Arc::ptr_eq(&self.allocation, &other.allocation) }

    /// # Safety
    /// The same factory component and original Context argument remain rooted on this
    /// calling owner. The APP's actual override decides when to call its superclass.
    pub(in crate::native_activity) unsafe fn attach_base_context(&self,
        context: Option<&crate::native_context_theme_wrapper::BaseContextReference>)
        -> Result<(), CallbackFailure> {
        self.allocation.component.borrow_on_owner().attach_base_context(context)
    }

    /// SDK reference to the actual Activity object, not just its constructor-owned base.
    /// This is the same component capability used by every original callback projection.
    /// An APP that retains the Activity/Context callback argument retains its real release
    /// code and component too; it cannot outlive them by retaining a base-only Reference.
    pub fn as_reference(&self) -> Reference {
        self.shared_reference().into_reference()
    }

    pub(super) fn shared_reference(&self) -> native_application_abi::SharedReference {
        unsafe { native_application_abi::SharedReference::from_owned(Reference::from_class_parts(
            Arc::into_raw(Arc::new(self.clone())).cast(),
            retain_activity_object, release_activity_object, native_application_abi::ReferenceClass::ACTIVITY_OBJECT)) }
    }

    pub(in crate::native_activity) fn source_lease(&self) -> native_application_abi::SourceLease {
        native_application_abi::SourceLease::Rust(self.allocation.clone())
    }

    /// LayoutInflater receives an interface to this very Arc allocation. It does not create
    /// another main-local capability, Rc component, factory object or independently rooted base.
    pub fn factory2_reference(&self) -> crate::native_layout_inflater::Factory2Reference {
        let projection: Arc<dyn Factory2Transport> = self.allocation.clone();
        crate::native_layout_inflater::Factory2Reference::from_activity_transport(projection, self.shared_reference())
    }

    /// Window.setCallback(this) projects this same allocation. Window keeps only its
    /// inward binding; outward/active Window callbacks independently root the component.
    pub fn window_callback_reference(&self) -> crate::native_window::WindowCallbackReference {
        let projection: Arc<dyn crate::native_window::WindowCallback> = self.allocation.clone();
        crate::native_window::WindowCallbackReference::new(projection, Some(self.as_reference()))
    }

    /// Projects this same component into Window's original dismissed callback binding;
    /// its outward reference retains the real component and allocating image.
    pub fn window_dismissed_reference(&self) -> crate::native_window::WindowDismissedCallbackReference {
        let projection: Arc<dyn crate::native_window::WindowDismissedCallback> = self.allocation.clone();
        crate::native_window::WindowDismissedCallbackReference::new(projection, Some(self.as_reference()))
    }

    /// # Safety
    /// The original synchronous Activity/Theme call is running on this component's owner.
    pub unsafe fn on_apply_theme_resource(&self, theme: &Theme, resource: u32, first: bool)
        -> Result<(), CallbackFailure> {
        self.allocation.apply_theme_resource(theme, resource, first)
    }

    /// # Safety
    /// The original synchronous Window setter is running on this component's owner.
    pub unsafe fn on_window_attributes_changed(&self, attributes: &WindowAttributesReference)
        -> Result<(), CallbackFailure> {
        self.allocation.component.borrow_on_owner().on_window_attributes_changed(attributes)
    }

    /// # Safety
    /// The original Object.toString evaluation runs synchronously on this component's owner.
    pub unsafe fn object_to_string(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        self.allocation.component.borrow_on_owner().object_to_string()
    }

    /// # Safety
    /// The original synchronous virtual Context.getTheme call runs on this component's owner.
    pub unsafe fn theme(&self) -> Result<Option<Theme>, CallbackFailure> {
        self.allocation.theme()
    }

    /// # Safety
    /// The original virtual Context.getResources call is on this component's owner.
    pub unsafe fn resources(&self) -> Result<Option<Resources>, CallbackFailure> {
        self.allocation.resources()
    }

    /// Same virtual resources getter for Binder's actual instantaneous caller.
    /// This reference roots the original component/image through the complete
    /// call and error readout, without accessing its main-local Rc or RefCells.
    pub fn resources_on_calling_thread(&self) -> Result<Option<Resources>, CallbackFailure> {
        self.allocation.resources_on_calling_thread()
    }

    /// # Safety
    /// Called synchronously on this exact component's original owner. This is the distinct
    /// three-argument APP override used by Activity's non-fragment Factory2 superclass.
    pub(in crate::native_activity) unsafe fn on_create_view_legacy(&self, name: Option<&[u16]>,
        context: Option<&Reference>, attributes: Option<&XmlParserSdkView>)
        -> Result<Option<InflatedViewReference>, CallbackFailure> {
        // Actual inherited Activity.java body returns null without inspecting
        // its arguments. Do not borrow MAIN merely to call a forwarding slot.
        if self.allocation.inflation.as_ref().map_or(false,|facts|facts.inherited_legacy()){
            return Ok(None);
        }
        self.allocation.component.borrow_on_owner().on_create_view_legacy(name, context, attributes)
    }

    /// # Safety
    /// The actual original perform/instrumentation call is on this component's owner.
    pub(in crate::native_activity) unsafe fn on_create(&self, state: Option<&crate::native_bundle_object::BundleReference>,
        persistent_state: Option<&crate::native_persistable_bundle::PersistableBundle>)
        -> Result<(), CallbackFailure> {
        self.allocation.component.borrow_on_owner().on_create(state, persistent_state)
    }

    /// # Safety
    /// The actual Instrumentation call and nullable borrowed states remain on this owner.
    pub(in crate::native_activity) unsafe fn on_post_create(&self, state: Option<&crate::native_bundle_object::BundleReference>,
        persistent_state: Option<&crate::native_persistable_bundle::PersistableBundle>,
        persistent_overload: bool) -> Result<(), CallbackFailure> {
        self.allocation.component.borrow_on_owner().on_post_create(state, persistent_state, persistent_overload)
    }

    /// # Safety
    /// Original synchronous virtual call on this exact component; title stays borrowed
    /// only for the call. A nullable title is not converted into the empty string.
    pub(in crate::native_activity) unsafe fn on_title_changed(&self, title: Option<&[u16]>, color: i32)
        -> Result<(), CallbackFailure> {
        self.allocation.component.borrow_on_owner().on_title_changed(title, color)
    }

    /// # Safety
    /// The original Instrumentation.callActivityOnStart is on this component's owner.
    pub(in crate::native_activity) unsafe fn on_start(&self) -> Result<(), CallbackFailure> {
        self.allocation.component.borrow_on_owner().on_start()
    }

    /// # Safety
    /// Same component/image remains live on its original synchronous callback owner.
    pub(in crate::native_activity) unsafe fn on_restart(&self) -> Result<(), CallbackFailure> {
        self.allocation.component.borrow_on_owner().on_restart()
    }

    /// # Safety
    /// Same component and original state objects remain rooted on the callback owner.
    pub(in crate::native_activity) unsafe fn on_save_instance_state(&self, state: Option<&crate::native_bundle_object::BundleReference>,
        persistent: Option<&crate::native_persistable_bundle::PersistableBundle>, persistent_overload: bool)
        -> Result<(), CallbackFailure> {
        self.allocation.component.borrow_on_owner().on_save_instance_state(state, persistent, persistent_overload)
    }

    /// # Safety
    /// Same complete Activity/image and original state objects on the callback owner.
    pub(in crate::native_activity) unsafe fn on_restore_instance_state(&self, state: Option<&crate::native_bundle_object::BundleReference>,
        persistent: Option<&crate::native_persistable_bundle::PersistableBundle>, persistent_overload: bool)
        -> Result<(), CallbackFailure> {
        self.allocation.component.borrow_on_owner().on_restore_instance_state(state, persistent, persistent_overload)
    }

    /// # Safety
    /// The original virtual callback runs synchronously on this component's owner.
    pub unsafe fn on_state_not_saved(&self) -> Result<(), CallbackFailure> {
        self.allocation.component.borrow_on_owner().on_state_not_saved()
    }

    /// # Safety
    /// Both this Activity and the Intent are live on their original main owner.
    pub(in crate::native_activity) unsafe fn on_new_intent(&self, intent: &Reference) -> Result<(), CallbackFailure> {
        self.allocation.component.borrow_on_owner().on_new_intent(intent)
    }

    /// # Safety
    /// The virtual getter runs on the original component owner with its code retained.
    pub unsafe fn is_finishing(&self) -> Result<bool, CallbackFailure> {
        self.allocation.component.borrow_on_owner().is_finishing()
    }

    /// # Safety
    /// This actual derived Activity getter runs synchronously on its callback owner.
    pub unsafe fn is_destroyed(&self) -> Result<bool, CallbackFailure> {
        self.allocation.component.borrow_on_owner().is_destroyed()
    }

    /// # Safety
    /// The actual derived getter runs on its original main owner with this root retained.
    pub unsafe fn get_window_manager(&self)
        -> Result<Option<ActivityObjectReference>, CallbackFailure> {
        self.allocation.component.borrow_on_owner().get_window_manager()
            .map(|reference| reference.map(|reference| ActivityObjectReference {
                reference, _activity: self.clone(),
            }))
    }

    /// Calls the actual getWindow override and retains this component independently
    /// through the returned Window projection and any owned failure.
    /// # Safety
    /// This exact component and its image are rooted on their actual main owner.
    pub unsafe fn get_window(&self)
        -> Result<Option<ActivityObjectReference>, CallbackFailure> {
        self.allocation.component.borrow_on_owner().get_window()
            .map(|reference| reference.map(|reference| ActivityObjectReference {
                reference, _activity: self.clone(),
            }))
    }

    /// # Safety
    /// This concrete component's immutable metadata is read on its actual main owner.
    pub unsafe fn actual_class_name(&self) -> Vec<u16> {
        self.allocation.component.borrow_on_owner().actual_class_name().to_vec()
    }

    /// # Safety
    /// This same component and its code remain retained throughout the virtual getter.
    pub unsafe fn get_base_context(&self)
        -> Result<Option<ActivityObjectReference>, CallbackFailure> {
        self.allocation.component.borrow_on_owner().get_base_context()
            .map(|reference| reference.map(|reference| ActivityObjectReference {
                reference, _activity: self.clone(),
            }))
    }

    /// # Safety
    /// The actual original Activity callback is called synchronously on its main owner.
    pub unsafe fn on_create_description(&self) -> Result<Option<Reference>, CallbackFailure> {
        self.allocation.component.borrow_on_owner().on_create_description()
    }

    /// # Safety
    /// Retain the same factory component/code through this original synchronous callback.
    pub(in crate::native_activity) unsafe fn on_top_resumed_activity_changed(&self, is_top_resumed: bool)
        -> Result<(), CallbackFailure> {
        self.allocation.component.borrow_on_owner().on_top_resumed_activity_changed(is_top_resumed)
    }

    /// # Safety
    /// The original Instrumentation.callActivityOnResume is on this component's owner.
    pub(in crate::native_activity) unsafe fn on_resume(&self) -> Result<(), CallbackFailure> {
        self.allocation.component.borrow_on_owner().on_resume()
    }

    /// # Safety
    /// The original synchronous performResume is on this component's owner.
    pub(in crate::native_activity) unsafe fn on_post_resume(&self) -> Result<(), CallbackFailure> {
        self.allocation.component.borrow_on_owner().on_post_resume()
    }

    /// # Safety
    /// Original virtual notification runs on this component's main callback owner;
    /// this reference retains the complete component and code.
    pub unsafe fn on_trim_memory(&self, level:i32)->Result<(),CallbackFailure>{
        self.allocation.component.borrow_on_owner().on_trim_memory(level)
    }

    /// # Safety
    /// Original main-local component callback; the complete component stays rooted.
    pub(in crate::native_activity) unsafe fn on_enter_animation_complete(&self) -> Result<(), CallbackFailure> {
        self.allocation.component.borrow_on_owner().on_enter_animation_complete()
    }

    /// # Safety
    /// The original Instrumentation.callActivityOnStop is on this component's owner.
    pub(in crate::native_activity) unsafe fn on_stop(&self) -> Result<(), CallbackFailure> {
        self.allocation.component.borrow_on_owner().on_stop()
    }

    /// Original virtual onPause, not its Framework superclass body. A successful APP
    /// dispatch does not write mCalled; the actual super API must do that itself.
    /// # Safety
    /// The original Activity perform call is running on this component's owner thread.
    pub(in crate::native_activity) unsafe fn on_pause(&self) -> Result<(), CallbackFailure> {
        self.allocation.component.borrow_on_owner().on_pause()
    }

    /// # Safety
    /// The original synchronous performDestroy call runs on this component's owner.
    pub(in crate::native_activity) unsafe fn on_destroy(&self) -> Result<(), CallbackFailure> {
        self.allocation.component.borrow_on_owner().on_destroy()
    }

    pub(in crate::native_activity) unsafe fn retain_non_configuration_instance(&self) -> Result<Option<Reference>, CallbackFailure> {
        self.allocation.component.borrow_on_owner().retain_non_configuration_instance()
    }
}

struct DeclaredConstructors { activity: ActivityCallbackBinding }
impl crate::native_view::DeclaredViewConstructors for DeclaredConstructors {
    unsafe fn create_view(&self, name: &[u16], context: &crate::native_view::object_abi::ConstructorContext,
        attributes: &XmlParserSdkView)
        -> Result<Option<crate::native_view::DeclaredViewResult>, CallbackFailure> {
        let activity = self.activity.retain()?;
        if let Some(inflation)=&activity.allocation.inflation{
            if let Some(result)=inflation.create_declared_view(name,context,attributes)?{
                return Ok(result);
            }
        }
        activity.allocation.component.borrow_on_owner()
            .create_declared_view(name, context, attributes)
    }
}

// These resident operations retain the original public constructor's actual derived object.
// They introduce no dynamic factory/getter or private C operation. Foreign Rc destruction
// still occurs only through the same existing main queue capability's final release.
// API: C:android.app.Activity#<init>()
unsafe extern "C" fn retain_activity_object(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<ActivityCallbackReference>());
}
// API: C:android.app.Activity#<init>()
unsafe extern "C" fn release_activity_object(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<ActivityCallbackReference>()));
}

/// Same-platform SDK receiver projection for Activity's real APIs. The SDK object can be
/// either the constructor's not-yet-derived base or this paired actual Activity object; only
/// these precise resident operations are recognized, never an arbitrary foreign layout.
/// # Safety
/// reference is a live object lease from this owner's constructor/completed factory pairing.
pub(in crate::native_activity) unsafe fn paired_base(reference: &Reference) -> Option<ActivityBaseReference> {
    if !reference.has_class(native_application_abi::ReferenceClass::ACTIVITY_OBJECT) { return None; }
    Some((&*reference.as_ptr().cast::<ActivityCallbackReference>()).allocation.base.clone())
}

impl Factory2Transport for CallbackLease {
    fn retain_source(self: Arc<Self>) -> Result<Option<native_application_abi::SharedReference>, CallbackFailure> {
        Ok(Some(ActivityCallbackReference::from_allocation(self)?.shared_reference()))
    }
    unsafe fn on_create_view(&self, parent: Option<&crate::native_view::object_abi::View<'_>>, name: &[u16], context: &crate::native_view::object_abi::ConstructorContext,
        attributes: &XmlParserSdkView) -> Result<Option<InflatedViewReference>, CallbackFailure> {
        if let Some(inflation)=&self.inflation{
            return inflation.on_create_view(parent,Some(name),Some(context),Some(attributes));
        }
        self.component.borrow_on_owner().on_create_view(parent, Some(name), Some(context), Some(attributes))
    }
}

impl ActivityCallbackReference {
    pub(super) fn activity_code_source(&self) -> Result<native_application_abi::SourceLease, CallbackFailure> {
        Ok(self.allocation.component.try_borrow_on_owner().map_err(CallbackFailure::new)?.activity_code_source())
    }

    pub(super) unsafe fn on_key_shortcut(&self, code: i32, event: &crate::native_key_event::KeyEvent)
        -> Result<bool, CallbackFailure> {
        self.allocation.component.borrow_on_owner().on_key_shortcut(code, event)
    }
}

struct InheritedModeStart<'a> {
    base: &'a ActivityBaseReference,
    callback: &'a Arc<dyn ModeCallback>,
}

// API: M:android.app.Activity#onWindowStartingActionMode(android.view.ActionMode.Callback)
unsafe extern "C" fn inherit_primary_action_mode(base: *const c_void, present: &mut bool,
    output: *mut Reference) -> *mut c_void {
    let call = &*base.cast::<InheritedModeStart<'_>>();
    let result = (|| {
        let mode = call.base.inherited_primary_action_mode(call.callback.clone())?;
        let mode = mode.as_ref().map(action_mode_sdk::export).transpose()?;
        *present = mode.is_some();
        if let Some(mode) = mode { output.write(mode); }
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

impl crate::native_window::WindowCallback for CallbackLease {
    fn start_primary_action_mode(&self, callback: Arc<dyn ModeCallback>)
        -> Result<Option<Arc<StandaloneActionMode>>, CallbackFailure> {
        if !self.overrides_primary_action_mode {
            return self.base.inherited_primary_action_mode(callback);
        }
        let component = self.component.try_borrow_on_owner().map_err(CallbackFailure::new)?;
        let listener = action_mode_sdk::export_window_callback(callback.clone());
        let inherited = InheritedModeStart { base: &self.base, callback: &callback };
        component.on_window_starting_action_mode(&ActionModeStart {
            listener: &listener,
            base: (&inherited as *const InheritedModeStart<'_>).cast(),
            inherited: inherit_primary_action_mode,
        })
    }

    #[allow(private_interfaces, reason = "The mode is passed to the APP as an owner-local SDK handle")]
    fn action_mode_started(&self, mode: &Arc<crate::native_toolbar::action_mode::StandaloneActionMode>) -> Result<(), CallbackFailure> {
        let reference = crate::native_toolbar::action_mode::sdk::export(mode)?;
        let member = crate::native_toolbar::action_mode::sdk::export_member(mode);
        self.component.try_borrow_on_owner().map_err(CallbackFailure::new)?.action_mode_started(&reference, &member)
    }

    #[allow(private_interfaces, reason = "The mode is passed to the APP as an owner-local SDK handle")]
    fn action_mode_finished(&self, mode: &Arc<crate::native_toolbar::action_mode::StandaloneActionMode>) -> Result<(), CallbackFailure> {
        let reference = crate::native_toolbar::action_mode::sdk::export(mode)?;
        self.component.try_borrow_on_owner().map_err(CallbackFailure::new)?.action_mode_finished(&reference)
    }
    fn create_panel_menu(&self, feature: i32, menu: &crate::native_menu::MenuBuilder) -> Result<bool, CallbackFailure> {
        self.component.try_borrow_on_owner().map_err(CallbackFailure::new)?
            .panel_content(false, feature, None, menu)
    }
    fn prepare_panel(&self, feature: i32, view: Option<&crate::native_view::ViewReference>,
        menu: &crate::native_menu::MenuBuilder) -> Result<bool, CallbackFailure> {
        self.component.try_borrow_on_owner().map_err(CallbackFailure::new)?
            .panel_content(true, feature, view, menu)
    }
    fn create_panel_view(&self, feature: i32) -> Result<Option<crate::native_view::ViewReference>, CallbackFailure> {
        self.component.try_borrow_on_owner().map_err(CallbackFailure::new)?.create_panel_view(feature)
    }
    fn menu_item_selected(&self, feature: i32, item: &Arc<crate::native_menu::MenuItem>) -> Result<bool, CallbackFailure> {
        if !matches!(feature, 0 | 6) { return Ok(false); }
        if let Some(title) = item.title_condensed() {
            use crate::native_event_log_client::{write_event_array, EventItem};

            let title = title.text().string_value()?;
            write_event_array(50000, Some(&[
                EventItem::Int32(i32::from(feature == 6)),
                EventItem::StringUtf16(&title),
            ]));
        }
        if feature == 6 {
            if self.component.try_borrow_on_owner().map_err(CallbackFailure::new)?.context_item(item)? {
                return Ok(true);
            }
            return self.base.fragments().manager().menu_item_selected(item, true);
        }
        let component = self.component.try_borrow_on_owner().map_err(CallbackFailure::new)?;
        if component.options_item(item)? { return Ok(true); }
        if self.base.fragments().manager().menu_item_selected(item, false)? { return Ok(true); }
        if item.id() == crate::native_toolbar::action_bar::HOME_ITEM_ID && self.base.action_bar().is_some_and(|bar|
            bar.display_options() & crate::native_toolbar::action_bar::HOME_AS_UP != 0)
        {
            return component.on_navigate_up();
        }
        Ok(false)
    }
    fn menu_opened(&self, feature: i32, menu: Option<&crate::native_menu::MenuBuilder>) -> Result<bool, CallbackFailure> {
        self.component.try_borrow_on_owner().map_err(CallbackFailure::new)?.panel_menu(true, feature, menu)
    }
    fn panel_closed(&self, feature: i32, menu: Option<&crate::native_menu::MenuBuilder>) -> Result<(), CallbackFailure> {
        self.component.try_borrow_on_owner().map_err(CallbackFailure::new)?.panel_menu(false, feature, menu).map(|_| ())
    }
    unsafe fn dispatch_touch_event(&self, event: &crate::native_motion_event::MotionEvent) -> Result<bool, CallbackFailure> {
        self.component.borrow_on_owner().dispatch_touch_event(event)
    }
    unsafe fn dispatch_key_event(&self, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> {
        self.component.borrow_on_owner().dispatch_key_event(event)
    }
    unsafe fn dispatch_key_shortcut_event(&self, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> {
        self.component.borrow_on_owner().dispatch_key_shortcut_event(event)
    }
    fn retain_source(self: Arc<Self>) -> Result<Option<Reference>, CallbackFailure> {
        Ok(Some(ActivityCallbackReference::from_allocation(self)?.as_reference()))
    }
    unsafe fn on_window_focus_changed(&self, has_focus: bool) -> Result<(), CallbackFailure> {
        self.component.borrow_on_owner().on_window_focus_changed(has_focus)
    }
    unsafe fn on_attached_to_window(&self) -> Result<(), CallbackFailure> {
        self.component.borrow_on_owner().on_attached_to_window()
    }
    unsafe fn on_detached_from_window(&self) -> Result<(), CallbackFailure> {
        self.component.borrow_on_owner().on_detached_from_window()
    }
    unsafe fn on_content_changed(&self) -> Result<(), CallbackFailure> {
        self.component.borrow_on_owner().on_content_changed()
    }
    unsafe fn on_window_attributes_changed(&self, attributes: &WindowAttributesReference)
        -> Result<(), CallbackFailure> {
        self.component.borrow_on_owner().on_window_attributes_changed(attributes)
    }
}

impl ActivityCallbackReference {
    pub(in crate::native_activity) unsafe fn on_key_down(&self, event: &crate::native_key_event::KeyEvent)
        -> Result<bool, CallbackFailure> {
        self.allocation.component.borrow_on_owner().on_key_down(event)
    }

    pub(in crate::native_activity) unsafe fn on_key_up(&self, event: &crate::native_key_event::KeyEvent)
        -> Result<bool, CallbackFailure> {
        self.allocation.component.borrow_on_owner().on_key_up(event)
    }

    pub(in crate::native_activity) unsafe fn on_back_pressed(&self) -> Result<(), CallbackFailure> {
        self.allocation.component.borrow_on_owner().on_back_pressed()
    }
    /// # Safety
    /// This same retained component is invoked on its original MAIN owner.
    pub(in crate::native_activity) unsafe fn on_user_interaction(&self) -> Result<(), CallbackFailure> {
        self.allocation.component.borrow_on_owner().on_user_interaction()
    }
    /// # Safety
    /// Same component and borrowed event through invocation and RETURN.
    pub(in crate::native_activity) unsafe fn on_touch_event(&self, event: &crate::native_motion_event::MotionEvent) -> Result<bool, CallbackFailure> {
        self.allocation.component.borrow_on_owner().on_touch_event(event)
    }
    /// # Safety
    /// Same original MAIN component; invokes its actual finish override.
    pub(in crate::native_activity) unsafe fn finish(&self) -> Result<(), CallbackFailure> {
        self.allocation.component.borrow_on_owner().finish()
    }
}

impl crate::native_window::WindowDismissedCallback for CallbackLease {
    fn retain_source(self: Arc<Self>) -> Result<Option<Reference>, CallbackFailure> {
        Ok(Some(ActivityCallbackReference::from_allocation(self)?.as_reference()))
    }
    unsafe fn on_window_dismissed(&self, _finish_task: bool, _suppress_window_transition: bool)
        -> Result<(), CallbackFailure> {
        // Selected FallbackHome inherits Activity's hidden Window dismissal callback.
        // It must execute finish before optional overridePendingTransition; neither is
        // replaced with dropping the component or marking mFinished here.
        Err(CallbackFailure::new(WindowDismissalUnpaired))
    }
}
#[derive(Debug)]
struct WindowDismissalUnpaired;
impl std::fmt::Display for WindowDismissalUnpaired {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("Activity Window dismissal finish/transition receiver is not paired")
    }
}
impl std::error::Error for WindowDismissalUnpaired {}

#[derive(Debug)]
struct ReleasedActivityCallback;
impl std::fmt::Display for ReleasedActivityCallback {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("Native Activity callback lost its original component capability")
    }
}
impl std::error::Error for ReleasedActivityCallback {}

#[derive(Debug)]
pub(super) struct UnpairedActivityCallback;
impl std::fmt::Display for UnpairedActivityCallback {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("Native Activity has not completed its original factory component pairing")
    }
}
impl std::error::Error for UnpairedActivityCallback {}

/// SharedPreferences API adapter's internal physical Activity provider.
/// This is a Rust owner call, not an APP capture API or full-root admission.
pub fn capture_payload(input: &Reference) -> native_application_abi::fields::PayloadCapture {
    use native_application_abi::fields::{PayloadCapture, PayloadCaptureStatus as Status, PhysicalPayloadPin};
    let base = match unsafe { crate::native_activity::physical_base_pin(input) } {
        Ok(Some(base)) => base,
        Ok(None) => return PayloadCapture { status: Status::TargetRetired, pin: PhysicalPayloadPin::absent() },
        Err(status) => return PayloadCapture { status, pin: PhysicalPayloadPin::absent() },
    };
    let binding = base.0.callback.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    let (status, payload) = match binding {
        Some(binding) => (Status::RequiredContextRetired, binding.try_payload_pin()),
        None => (Status::Unpaired, None),
    };
    let Some(payload) = payload else {
        // Even an unpaired Base can own the last original field/target source.
        // Its actual strong allocation leaves the key mutex as a partial pin.
        return PayloadCapture { status, pin: unsafe { PhysicalPayloadPin::from_partial(
            Arc::into_raw(base.0).cast_mut().cast(), release_partial_activity_base) } };
    };
    // The SAME successful CallbackLease already owns this actual Base. This
    // decrement cannot perform Base/field/foreign retirement under the key lock.
    drop(base);
    PayloadCapture { status: Status::Captured, pin: unsafe { PhysicalPayloadPin::from_raw(
        Arc::into_raw(payload.allocation).cast_mut().cast(), complete_physical_activity, release_physical_activity) } }
}

unsafe fn release_partial_activity_base(data: *mut c_void) {
    // Partial pins never complete. Original base/field local leases retain their
    // own target/code fences, and this final Arc is retired outside key locks.
    drop(Arc::from_raw(data.cast::<crate::native_activity::ActivityBase>()));
}
