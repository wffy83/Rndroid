// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original View allocation and Context constructor used by the cold Decor hierarchy.
//! The Context/RenderNode stay in their own owners; this is not a fabricated View or root.
#[cfg(native_framework_libcore)]
use crate::native_graphics_drawable::DrawableInstanceHandle;
#[cfg(not(native_framework_libcore))]
use native_drawable_factory_client::DrawableInstanceHandle;
#[cfg(native_framework_libcore)]
use crate::native_system_properties;
#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_sdk;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{ResourceReadError, Resources};
use std::cell::Cell;
use std::ffi::c_void;
use std::sync::{Arc, Mutex, Weak};
use std::sync::atomic::AtomicBool;

mod compatibility;
mod construction;
pub(crate) use construction::{drawable_handle, with_drawable};
mod construction_properties;
mod context_menu;
pub(crate) use context_menu::{create_context_menu, ContextMenuListener};
mod drawing_cache;
mod overlay;
pub(crate) use overlay::OverlayViewGroup;
mod overlay_sdk;
mod nested_scroll;
mod nested_scroll_callback_abi;
pub(crate) mod generic_motion;
mod hover;
mod tooltip;
mod tooltip_popup;
mod tooltip_sdk;
pub(crate) use generic_motion::vertical_scroll_pixels;
mod nested_scroll_sdk;
pub(crate) use nested_scroll::SCROLL_AXIS_VERTICAL;
mod scrollbars;
pub(crate) use scrollbars::default_vertical_fading_edge_strengths;
use scrollbars::ScrollabilityCache;
mod state_list_animator;
mod tint;
mod drawable_state;
pub use drawable_state::{InitialDrawableState, merge_drawable_states,
    drawable_state_reference,drawable_state_from_reference};
pub use crate::native_state_set::{DrawableState, new_drawable_state};
mod view_group;
mod layout_params;
pub mod layout_params_sdk;
mod sdk;
mod group_sdk;
pub(crate) mod checkable;
mod transform_sdk;
mod context_services;
pub use sdk::constructor_attributes;
pub(crate) use sdk::constructor_class;
pub mod object_abi;
pub mod object_owner;
pub mod constructor_context;
pub(crate) mod class_abi;
/// Compile-time immutable UTF-16 for actual framework declaration literals.
macro_rules! declaration_name {
    ($name:literal) => {{
        const UNITS: [u16; $name.len()] =
            {
                let bytes = $name.as_bytes();
                let mut units = [0; $name.len()];
                let mut index = 0;
                while index < bytes.len() {
                    assert!(bytes[index].is_ascii());
                    units[index] = bytes[index] as u16;
                    index += 1;
                }
                units
            };
        &UNITS
    }};
}
pub(crate) use declaration_name;

mod capture_sdk;
#[macro_use]
mod view_object_defaults;
mod class_dispatch;
mod owned_class;
pub use class_dispatch::ApplicationClass;
mod property_animator;
mod insets_animation;
mod rtl;
mod root_surface_taker;
mod diagnostic;
mod lifecycle;
mod attach_listeners;
mod item_listeners;
pub mod item_listener_abi;
pub use item_listeners::{OnClickListener,OnTouchListener};
pub(crate) use item_listeners::bind_touch_listener;
mod accessibility_delegate;
pub(crate) use accessibility_delegate::AccessibilityDelegate;
pub mod accessibility_delegate_abi;
mod tag;
mod tag_value;
mod view_tag_target;
pub use tag_value::ViewTag;
mod keyed_tags;
pub mod attach_listener_abi;
mod observer_sdk;
mod window_state_sdk;
pub mod hierarchy_listener_abi;
mod hierarchy_listeners;
pub mod observer_listener_abi;
mod runnable_sdk;
mod drawable_scheduling;
pub mod runnable_abi;
pub mod outline_provider;
pub mod outline_provider_abi;
mod accessibility_node_id;
mod accessibility_events;
mod accessibility_nodes;
mod accessibility_search;
mod accessibility_actions;
pub(crate) use accessibility_nodes::find_accessibility_view;
mod recording;
mod measurement;
mod layout;
mod optical;
mod handler_action_queue;
mod focus;
mod focus_search;
mod motion_coordinates;
mod selection;
mod saved_state;
pub use saved_state::HierarchyState;
mod focus_dispatch;
pub use focus_dispatch::OnFocusChangeListener;
pub use crate::native_view_base_saved_state::BaseSavedState;
mod flags;
mod gesture_rects;
mod text_source;
pub use text_source::InwardViewSource;
mod physical;
pub mod leak_report;
mod root_sdk;
mod enabled;
mod key_dispatch;
pub(crate) mod sound_effect;
mod touch;
mod touch_sdk;
mod group_touch;
mod touch_target;
mod scroll_containers;
pub use scroll_containers::AttachInfoScrollContainers;
pub use key_dispatch::OnKeyListener;
pub mod local_field_value;
mod offsets;
mod layout_transition;
mod relative_projection;
pub use relative_projection::{RelativeRulesCopy, RelativeLayoutParams, RelativeLayoutSuperclass};
pub(crate) use layout_transition::LayoutTransitionListener;
pub use sdk::receiver as acquire_view_reference;
pub(crate) use attach_listeners::AttachStateCallback;
pub(crate) use layout::LayoutChangeCallback;
mod child_array;
pub use child_array::{ChildSlots as ViewArray, ChildArrayLease as ViewArrayLease};
pub use object_owner::ComponentFieldSource;
mod traversal_tracing;
pub use handler_action_queue::{HandlerActionQueue, HandlerActionQueueLease, HandlerActionQueueRead, QueuedActionRoot,
    QueuedViewAction, QueuedViewActionLease};
pub use measurement::{MeasureSpec, resolve_size_and_state};
pub use root_surface_taker::{RootViewSurfaceTaker, SurfaceTakerCallbackReference,
    InputQueueCallbackReference};
pub use insets_animation::OnApplyWindowInsetsListener;
pub use view_group::ViewGroup;
pub(crate) use view_group::dispatch_collect_view_attributes;
pub use crate::native_render_node::RecordingCanvas;
pub use crate::native_render_node::canvas::DrawingCanvas;
pub use layout_params::{LayoutParams, LayoutParamsObject, MarginLayoutParams};
pub use property_animator::ViewPropertyAnimatorReference;

/// View.mLayoutParams retains the exact original parameter object. The native sum
/// carries the two reached original class families without a Java class hierarchy
/// or a copied width/height facade; Window parameters remain the same owner Arc.
#[derive(Clone)]
pub enum ViewLayoutParamsReference {
    /// Original XML/plain/margin/concrete group parameter object.
    Group(Arc<dyn LayoutParamsObject>),
    /// Same WindowManager.LayoutParams from the real shared add/update call.
    Window(crate::native_window_manager_layout_params::WindowAttributesReference),
}
impl ViewLayoutParamsReference {
    /// Original getLayoutParams object identity for window parameters, not a size DTO.
    pub fn window_attributes(&self)
        -> Option<&crate::native_window_manager_layout_params::WindowAttributesReference> {
        match self { Self::Window(params) => Some(params), Self::Group(_) => None }
    }
    /// Same original group parameter allocation, without interpreting Window layout.
    pub fn group_parameters(&self) -> Option<&Arc<dyn LayoutParamsObject>> {
        match self { Self::Group(params) => Some(params), Self::Window(_) => None }
    }
    /// Reads the inherited ViewGroup.LayoutParams dimensions from the actual object.
    pub(crate) fn size(&self) -> (i32, i32) {
        use std::sync::atomic::Ordering::Relaxed;

        match self {
            Self::Group(params) => params.base().size(),
            Self::Window(params) => {
                let attributes = params.attributes();
                (attributes.width.load(Relaxed), attributes.height.load(Relaxed))
            }
        }
    }
    fn resolve_layout_direction(&self, direction: i32) {
        match self {
            Self::Group(params) => params.resolve_layout_direction(direction),
            // WindowManager.LayoutParams does not override the original empty
            // ViewGroup.LayoutParams method. Its getLayoutDirection argument is
            // still evaluated by View before dispatching this same inherited body.
            Self::Window(_) => {},
        }
    }
}

// Original View class state, initially false. The actual core-settings writer must
// update this same owner; no per-Activity value or guessed product default replaces it.
static DEBUG_VIEW_ATTRIBUTES: AtomicBool = AtomicBool::new(false);
mod core_settings;
pub use core_settings::{debug_view_attributes, set_debug_view_attributes,
    set_debug_view_attributes_application_package};

// The same original type, defined once in the View owner's declaration crate.
pub use crate::native_view_context::{ContextOwnerDescriptor, ContextOwnerPayloadPin,ContextPayloadPin, ContextComponentPin, ContextSupport, ContextSupported, ContextSupportBinding, ContextReleaseOwner, ViewContext, DeclaredViewConstructors, DeclaredViewResult};

pub use crate::native_view_context::class_metadata as context_class_metadata;

/// Real framework-res IDs consumed by this constructor; no source/default substitutes.
pub struct ConstructorResources {
    /// Original ViewConfiguration resource inputs.
    pub configuration: crate::native_view_configuration::ResourceIds,
    /// config_useDefaultFocusHighlight from the original second Context resource read.
    pub use_default_focus_highlight: u32,
}

impl ConstructorResources {
    /// Framework's original compiled resource IDs. This is a pure value projection,
    /// shared by real XML constructors and PhoneWindow; it creates no resource owner.
    pub fn framework() -> Self {
        use native_system_resources_client::styleables as r;
        Self {
            configuration: crate::native_view_configuration::ResourceIds {
                scrollbar_size: r::CONFIG_SCROLLBARSIZE,
                ambiguous_gesture_multiplier: r::CONFIG_AMBIGUOUSGESTUREMULTIPLIER,
                override_has_permanent_menu_key: r::CONFIG_OVERRIDEHASPERMANENTMENUKEY,
                fading_marquee: r::CONFIG_UI_ENABLEFADINGMARQUEE,
                touch_slop: r::CONFIG_VIEWCONFIGURATIONTOUCHSLOP,
                handwriting_slop: r::CONFIG_VIEWCONFIGURATIONHANDWRITINGSLOP,
                hover_slop: r::CONFIG_VIEWCONFIGURATIONHOVERSLOP,
                min_scrollbar_touch_target: r::CONFIG_MINSCROLLBARTOUCHTARGET,
                handwriting_gesture_line_margin: r::CONFIG_VIEWCONFIGURATIONHANDWRITINGGESTURELINEMARGIN,
                min_fling_velocity: r::CONFIG_VIEWMINFLINGVELOCITY,
                max_fling_velocity: r::CONFIG_VIEWMAXFLINGVELOCITY,
                min_rotary_fling_velocity: r::CONFIG_VIEWMINROTARYENCODERFLINGVELOCITY,
                max_rotary_fling_velocity: r::CONFIG_VIEWMAXROTARYENCODERFLINGVELOCITY,
                global_actions_key_timeout: r::CONFIG_GLOBALACTIONSKEYTIMEOUT,
                horizontal_scroll_factor: r::CONFIG_HORIZONTALSCROLLFACTOR,
                vertical_scroll_factor: r::CONFIG_VERTICALSCROLLFACTOR,
                show_menu_shortcuts: r::CONFIG_SHOWMENUSHORTCUTSWHENKEYBOARDPRESENT,
                min_scaling_span: r::CONFIG_MINSCALINGSPAN,
                screenshot_chord_key_timeout: r::CONFIG_SCREENSHOTCHORDKEYTIMEOUT,
                smart_selection_initialized_timeout: r::CONFIG_SMARTSELECTIONINITIALIZEDTIMEOUTMILLIS,
                smart_selection_initializing_timeout: r::CONFIG_SMARTSELECTIONINITIALIZINGTIMEOUTMILLIS,
                prefer_keep_clear_for_focus: r::CONFIG_PREFERKEEPCLEARFORFOCUS,
            },
            use_default_focus_highlight: r::CONFIG_USEDEFAULTFOCUSHIGHLIGHT,
        }
    }
}

/// View's actual AccessibilityManager call, also used by the DecorContext override.
/// It owns no singleton/Context state; each constructor resource read invokes this same
/// virtual Context and the original manager client remains the shared cache authority.
/// # Safety
/// Virtual Context methods execute on their original owner with component/image rooted.
pub unsafe fn context_accessibility_manager(context: &dyn ViewContext,
    base: Arc<dyn native_accessibility_manager_client::ConstructorContext + Send + Sync>)
    -> Result<native_accessibility_manager_client::AccessibilityManager, CallbackFailure> {
    struct Constructor<'a> {
        outer: &'a dyn ViewContext,
        base: Arc<dyn native_accessibility_manager_client::ConstructorContext + Send + Sync>,
        original: std::cell::RefCell<Option<CallbackFailure>>,
    }
    impl Constructor<'_> {
        fn resources(&self)
            -> Result<Resources, native_system_resources_client::ResourceReadError> {
            let result = unsafe { self.outer.view_resources().and_then(|resources|
                resources.ok_or_else(native_throwable_sdk::null_pointer_failure)) };
            result.map_err(|failure| {
                // This synchronous exception must not become an invented resource
                // default/Throwable. Keep its original carrier across the legacy
                // ConstructorContext callback and return it before querying isEnabled.
                let original = Some(native_binder_failure_sdk::callback_failure_local_exception(
                    failure.clone()));
                *self.original.borrow_mut() = Some(failure);
                native_system_resources_client::ResourceReadError { not_found: false,
                    message: "original outer Context.getResources failed".to_owned(), original }
            })
        }
    }
    impl native_accessibility_manager_client::ConstructorContext for Constructor<'_> {
        fn check_cross_user_permission(&self, full: bool) -> binder::Result<i32> {
            self.base.check_cross_user_permission(full)
        }
        fn user(&self) -> i32 { self.base.user() }
        fn new_main_handler(&self) -> Option<native_handler_runtime::Handler> {
            self.base.new_main_handler()
        }
        fn dimension(&self, id: u32)
            -> Result<i32, native_system_resources_client::ResourceReadError> {
            self.resources()?.dimension(id)
        }
        fn color(&self, id: u32)
            -> Result<u32, native_system_resources_client::ResourceReadError> {
            self.resources()?.color_with_theme(id, None)
        }
        fn density(&self) -> Result<f32, native_system_resources_client::ResourceReadError> {
            self.resources()?.density()
        }
    }
    let constructor = Constructor { outer: context, base,
        original: std::cell::RefCell::new(None) };
    let manager = native_accessibility_manager_client::AccessibilityManager::get_instance(&constructor);
    if let Some(failure) = constructor.original.borrow_mut().take() {
        // No singleton is published on this failing constructor path. Original
        // unknown/Runtime payload identity wins over any transport-only Status.
        return Err(failure);
    }
    manager.map_err(native_binder_failure_sdk::status_to_callback_failure)
}

/// The same virtual Context constructor and original singleton query used by View.setFlags.
/// # Safety
/// Actual Context/component and resource callback image remain rooted on the original caller.
pub unsafe fn context_accessibility_enabled(context: &dyn ViewContext,
    base: Arc<dyn native_accessibility_manager_client::ConstructorContext + Send + Sync>)
    -> Result<bool, CallbackFailure> {
    context_accessibility_manager(context, base)?.is_enabled()
        .map_err(native_binder_failure_sdk::status_to_callback_failure)
}

/// The original loader controls both Resources getters and the Theme evaluation.
/// # Safety
/// The actual Context/component and image remain rooted on the original calling owner.
pub unsafe fn load_context_interpolator<C: ViewContext + ?Sized>(context: &C, id: u32)
    -> Result<Option<native_interpolator_client::Interpolator>, CallbackFailure> {
    struct ContextBorrow<'a, C: ViewContext + ?Sized>(&'a C);
    impl<C: ViewContext + ?Sized> crate::native_animation_utils_interpolator_client::InterpolatorContext
        for ContextBorrow<'_, C> {
        fn interpolator_resources(&self) -> Result<Option<Resources>, CallbackFailure> {
            unsafe { self.0.view_resources() }
        }
        fn interpolator_theme(&self)
            -> Result<Option<native_system_resources_client::Theme>, CallbackFailure> {
            unsafe { self.0.view_theme() }
        }
    }
    crate::native_animation_utils_interpolator_client::load_interpolator_classified(&ContextBorrow(context), id)
}

/// Same-platform facet of the actual ViewParent, not another ViewRoot or queue owner.
pub trait ViewParent: Send + Sync {
    /// Passes a subtree change on the original View owner while the source is retained.
    unsafe fn notify_subtree_accessibility_state_changed(
        &self, source: &ViewReference, change_type: i32,
    ) -> Result<(), CallbackFailure> {
        let Some(group) = self.inherited_group() else { return Ok(()); };
        unsafe { group.forward_subtree_accessibility_state_changed(source, change_type) }
    }
    /// Original synchronous request from the same child and hierarchy.
    #[allow(private_interfaces)]
    unsafe fn request_send_accessibility_event(
        &self, child: &ViewReference,
        event: &mut crate::native_accessibility_manager::event::AccessibilityEvent,
    ) -> Result<bool, CallbackFailure> {
        let Some(group) = self.inherited_group() else { return Ok(false); };
        unsafe { group.request_send_accessibility_event(child, event) }
    }
    /// Primary ActionMode from the original child. ViewRootImpl returns null.
    #[allow(private_interfaces, reason = "The mode remains owned by Framework")]
    unsafe fn start_primary_action_mode(&self, _child: &ViewReference,
        _callback: Arc<dyn crate::native_toolbar::action_mode::Callback>)
        -> Result<Option<Arc<crate::native_toolbar::action_mode::StandaloneActionMode>>, CallbackFailure> { Ok(None) }
    /// Same ViewGroup superclass for typed parent support; Root has no View facet.
    fn field_view(&self) -> Option<Arc<View>> { None }

    /// Original focus search through the nearest root namespace or ViewRootImpl.
    /// # Safety
    /// The focused View and its actual hierarchy remain on their owning thread.
    unsafe fn focus_search(&self, focused: &ViewReference, direction: i32)
        -> Result<Option<ViewReference>, CallbackFailure>;

    /// Shows a context menu through the original parent chain.
    /// # Safety
    /// Same UI hierarchy and complete original child and parent sources.
    unsafe fn show_context_menu_for_child(&self, child: Option<&ViewReference>, point: Option<[f32; 2]>)
        -> Result<bool, CallbackFailure> {
        let Some(group) = self.inherited_group() else { return Ok(false); };
        unsafe { group.view().reference()?.allocation()?.show_context_menu_for_child(child, point) }
    }

    /// Original View/Root parent branch of View.getWindowInsetsController.
    fn window_insets_controller_reference(&self)->Result<Option<Reference>,CallbackFailure>;
    /// Original ViewParent.requestChildRectangleOnScreen; `rect` is in the child's
    /// content coordinates and may be adjusted by the parent.
    /// # Safety
    /// Same UI hierarchy and child source through callback RETURN.
    unsafe fn request_child_rectangle_on_screen(&self, child: &ViewReference, rect: &mut [i32; 4],
        immediate: bool) -> Result<bool, CallbackFailure>;
    /// Same original parent allocation identity, not Android class metadata.
    fn source_allocation_identity(&self) -> usize;
    /// SAME parent allocation/code for an escaped child field graph. Concrete
    /// Group/Root implementations do not reconstruct it from current UI state.
    fn source_root_independent(&self)
        -> Result<native_application_abi::SourceLease, CallbackFailure>;
    /// The complete hierarchy and both View references remain on their UI owner.
    unsafe fn on_start_nested_scroll(&self, _child: &ViewReference, _target: &ViewReference,
        _axes: i32) -> Result<bool, CallbackFailure> { Ok(false) }
    /// Notifies this ancestor after its acceptance is stored on the original child.
    /// # Safety
    /// Same owning Looper and full child and target sources through return.
    unsafe fn on_nested_scroll_accepted(&self, _child: &ViewReference, _target: &ViewReference,
        _axes: i32) -> Result<(), CallbackFailure> { Ok(()) }
    /// Notifies the accepted ancestor of consumed and remaining deltas.
    /// # Safety
    /// Same hierarchy and target source are retained on the UI owner.
    unsafe fn on_nested_scroll(&self, _target: &ViewReference, _consumed: [i32; 2],
        _unconsumed: [i32; 2]) -> Result<(), CallbackFailure> { Ok(()) }
    /// Offers a delta to the accepted ancestor before the target moves.
    /// # Safety
    /// Same hierarchy, target and exclusive result on the UI owner.
    unsafe fn on_nested_pre_scroll(&self, _target: &ViewReference, _delta: [i32; 2],
        _consumed: &mut [i32; 2]) -> Result<(), CallbackFailure> { Ok(()) }
    /// Reports the original target's fling and whether it consumed the velocity.
    /// # Safety
    /// Same hierarchy and target source are retained on the UI owner.
    unsafe fn on_nested_fling(&self, _target: &ViewReference, _velocity: [f32; 2],
        _consumed: bool) -> Result<bool, CallbackFailure> { Ok(false) }
    /// Lets the accepted ancestor take the fling before the target starts one.
    /// # Safety
    /// Same hierarchy and target source are retained on the UI owner.
    unsafe fn on_nested_pre_fling(&self, _target: &ViewReference, _velocity: [f32; 2])
        -> Result<bool, CallbackFailure> { Ok(false) }
    /// Original same-parent nested-scroll completion before the child clears its field.
    /// # Safety
    /// Same UI hierarchy and child source through callback RETURN.
    unsafe fn on_stop_nested_scroll(&self, child: &ViewReference) -> Result<(), CallbackFailure>;
    /// Original parent interception request, including real Group overrides.
    /// # Safety
    /// Same UI hierarchy and original parent source through RETURN.
    unsafe fn request_disallow_intercept_touch_event(&self, disallow: bool) -> Result<(), CallbackFailure>;
    /// Original focus propagation on the same parent/hierarchy.
    /// # Safety
    /// Same UI owner, child/focused allocations and source to RETURN.
    unsafe fn request_child_focus(&self, child:&ViewReference, focused:Option<&ViewReference>)->Result<(),CallbackFailure>;
    /// Original parent focus clear after the child has cleared its focused flag.
    /// # Safety
    /// Same UI hierarchy, sources and virtual callbacks through RETURN.
    unsafe fn clear_child_focus(&self, child:&ViewReference)->Result<(),CallbackFailure>;
    /// Original newly-focusable child notification, at its original setFlags point.
    /// # Safety
    /// Same serialized hierarchy and independently rooted input View to RETURN.
    unsafe fn focusable_view_available(&self, view:&ViewReference)->Result<(),CallbackFailure>;
    /// Original invalidation callbacks on this same serialized hierarchy.
    /// Inputs are borrowed synchronously; only the original Root scheduling
    /// boundary accepts queued work. Dirty is the same reusable AttachInfo Rect.
    fn invalidate_child(&self, child: &View, dirty: &Arc<Mutex<crate::native_rect::Rect>>)
        -> Result<(), CallbackFailure>;
    /// Original same-parent software loop; location and dirty are shared AttachInfo objects.
    /// Returning null terminates propagation, not a successful rendering assertion.
    fn invalidate_child_in_parent(&self, location: Option<&Arc<Mutex<[i32; 2]>>>,
        dirty: Option<&Arc<Mutex<crate::native_rect::Rect>>>)
        -> Result<Option<Arc<dyn ViewParent>>, CallbackFailure>;
    /// Original instanceof ViewRootImpl animation assignment; non-Root parents do nothing.
    fn mark_root_is_animating(&self) {}
    /// Original nullable dirty overload; ViewRoot supplies its full invalidation branch.
    fn invalidate_child_nullable(&self, child: &View,
        dirty: Option<&Arc<Mutex<crate::native_rect::Rect>>>) -> Result<(), CallbackFailure> {
        match dirty { Some(dirty) => self.invalidate_child(child, dirty),
            None => Err(construction::unpaired("ViewParent nullable invalidateChild")) }
    }
    /// Original hardware damage propagation preserves the descendant receiver.
    fn on_descendant_invalidated(&self, child: &View, descendant: &View)
        -> Result<(), CallbackFailure>;
    /// Original descendant request propagates the same View input-source fields.
    fn on_descendant_unbuffered_requested(&self) -> Result<(), CallbackFailure>;
    /// Original parent resolution queries; concrete implementations supply their
    /// own View/Root values, without borrowing another hierarchy's flags.
    fn can_resolve_layout_direction(&self) -> Result<bool, CallbackFailure>;
    /// Original parent's layout-direction resolved bit.
    fn is_layout_direction_resolved(&self) -> bool;
    /// Original parent's current resolved direction.
    fn layout_direction(&self) -> Result<i32, CallbackFailure>;
    /// Original parent text-direction resolution predicate.
    fn can_resolve_text_direction(&self) -> Result<bool, CallbackFailure>;
    /// Original parent's text-direction resolved bit.
    fn is_text_direction_resolved(&self) -> bool;
    /// Original parent's current resolved text direction.
    fn text_direction(&self) -> i32;
    /// Original parent text-alignment resolution predicate.
    fn can_resolve_text_alignment(&self) -> Result<bool, CallbackFailure>;
    /// Original parent's text-alignment resolved bit.
    fn is_text_alignment_resolved(&self) -> bool;
    /// Original parent's current resolved text alignment.
    fn text_alignment(&self) -> i32;
    /// Actual instanceof ViewGroup projection; ViewRootImpl returns null here.
    fn inherited_group(&self) -> Option<Arc<ViewGroup>>;
    /// Original instanceof ViewRootImpl branch used after transforming View parents.
    fn root_scroll_y(&self) -> Option<i32>;
    /// Original getChildVisibleRect on this same parent, with caller-owned
    /// geometry. Partial writes precede the next parent call.
    /// # Safety
    /// Serialized original View hierarchy and child/component/image sources.
    unsafe fn child_visible_rect(&self, child: &View,
        rect: &mut crate::native_rect::Rect, offset: Option<&mut [i32; 2]>)
        -> Result<bool, CallbackFailure>;
    /// Original recomputeViewAttributes(this), called after the View field was committed.
    fn recompute_view_attributes(&self, view: &View) -> Result<(), CallbackFailure>;
    /// Original parent query made only after this View committed FORCE_LAYOUT.
    fn is_layout_requested(&self) -> Result<bool, CallbackFailure>;
    /// Original parent request, synchronous and outside the child's field guard.
    fn request_layout(&self) -> Result<(), CallbackFailure>;
    /// Original requestFitSystemWindows propagation; no alternate ViewRoot is created.
    fn request_fit_system_windows(&self) -> Result<(), CallbackFailure>;
    /// Original child transient-state propagation on this same hierarchy.
    fn child_has_transient_state_changed(&self, child: &View, has_state: bool)
        -> Result<(), CallbackFailure>;
    /// Original childDrawableStateChanged after the child's virtual state update.
    fn child_drawable_state_changed(&self, child: &ViewReadLoan<'_>) -> Result<(), CallbackFailure>;
}

/// Borrow of the exact same receiver for the declaring owner's shared bodies.
/// This carries no independent lifetime or state; it preserves the concrete
/// allocation and its original virtual overrides.
#[doc(hidden)]
pub trait AsViewObject {
    /// Same most-derived receiver, never its inherited View fields or a wrapper.
    fn as_view_object(&self) -> &dyn ViewObject;
}
impl<T: ViewObject> AsViewObject for T {
    #[inline(always)]
    fn as_view_object(&self) -> &dyn ViewObject { self }
}

/// Same-platform virtual View facet. A hierarchy owns the complete concrete
/// View allocation (FrameLayout, DecorView, etc.), not just its inherited fields.
/// The inward superclass link is weak; escaped API references root this same
/// allocation and the actual Context/component image independently.
pub trait ViewObject: AsViewObject + Send + Sync {
    view_object_defaults!();

    /// Original platform requestLayout override using this receiver's inherited View.
    fn request_layout_override(&self, view: &View) -> Result<(), CallbackFailure> {
        view.request_layout_super()
    }

    /// Original View fading-edge defaults, based on virtual scroll metrics.
    /// # Safety
    /// The receiver is on its hierarchy thread and retained through callbacks.
    unsafe fn vertical_fading_edge_strengths(&self) -> Result<[f32; 2], CallbackFailure> {
        unsafe { default_vertical_fading_edge_strengths(self.as_view_object()) }
    }

    /// Original solid background hint used by the fading-edge renderer.
    fn solid_color(&self) -> u32 { 0 }

    /// Actual native declaration used by diagnostics, independent of XML
    /// requests and accessibility's possibly overridden class name.
    fn declaration_name(&self) -> std::result::Result<&'static [u16], CallbackFailure> {
        Ok(crate::native_view::declaration_name!("android.view.View"))
    }
    /// Original accessibility class exposed by this View's platform superclass.
    fn accessibility_class_name(&self) -> &'static [u16] {
        if let Some(text) = self.text_view_superclass() { return text.text_accessibility_class_name(); }
        if self.inherited_group().is_some() {
            crate::native_view::declaration_name!("android.view.ViewGroup")
        } else {
            crate::native_view::declaration_name!("android.view.View")
        }
    }
    /// Original inherited View object, with no copied flags or Context.
    fn inherited_view(&self) -> Arc<View>;
    /// The original ViewGroup superclass, or null for a View that is not a group.
    fn inherited_group(&self) -> Option<Arc<ViewGroup>>;
    /// The concrete ListView allocation when this hierarchy inherits ListView.
    fn list_view_superclass(&self) -> Option<&crate::native_adapter::list_view::ListView> {
        None
    }
    /// Original Spinner allocation when this View belongs to the Spinner family.
    #[allow(private_interfaces, reason = "APPs use the checked Spinner SDK")]
    fn spinner_superclass(&self) -> Option<&crate::native_adapter::spinner::Spinner> { None }
    /// Original concrete row of the menu layouts and adapter.
    fn list_menu_item_view(&self) -> Option<&crate::native_menu::row::ListMenuItemView> { None }
    /// Concrete icon-menu panel produced by the original internal XML.
    #[allow(private_interfaces, reason = "IconMenuView stays in Framework")]
    fn icon_menu_view(&self) -> Option<&crate::native_menu::icon_view::IconMenuView> { None }
    /// Original ActionMenuChildView divider and text rules for generated items.
    #[allow(private_interfaces, reason = "ActionMenuItemView is internal to Framework")]
    fn action_menu_item_view(&self) -> Option<&crate::native_toolbar::action_menu::ActionMenuItemView> { None }
    /// Original ActionMenuView projection on the same View allocation.
    #[allow(private_interfaces, reason = "APPs use the checked ActionMenuView SDK")]
    fn action_menu_view(&self) -> Option<&crate::native_toolbar::action_menu::ActionMenuView> { None }
    /// Original Toolbar owner, used when the Activity installs it as its action bar.
    fn native_toolbar(&self) -> Option<&crate::native_toolbar::Toolbar> { None }
    /// The original ActionBarContainer facet on this same decor child.
    #[allow(private_interfaces, reason = "ActionBarContainer stays in Framework")]
    fn native_action_bar_container(&self) -> Option<&crate::native_toolbar::action_bar_container::ActionBarContainer> { None }
    /// The original ActionBarOverlayLayout facet supplied by Material decor.
    #[allow(private_interfaces, reason = "Material decor stays in Framework")]
    fn native_action_bar_overlay_layout(&self) -> Option<&crate::native_toolbar::action_bar_overlay_layout::ActionBarOverlayLayout> { None }
    /// The concrete ViewStub that owns replacement of this View.
    fn view_stub(&self) -> Option<&crate::native_view_stub::ViewStub> { None }
    /// The original contextual bar found by Decor after inflating its stub.
    #[allow(private_interfaces, reason = "ActionBarContextView is internal to Framework")]
    fn native_action_bar_context_view(&self) -> Option<&crate::native_toolbar::context_view::ActionBarContextView> { None }
    /// Original ViewGroup forwarding to its parent, or Decor's primary start.
    #[allow(private_interfaces, reason = "The mode remains owned by Framework")]
    unsafe fn start_primary_action_mode_for_child(&self, child: &ViewReference,
        callback: Arc<dyn crate::native_toolbar::action_mode::Callback>)
        -> Result<Option<Arc<crate::native_toolbar::action_mode::StandaloneActionMode>>, CallbackFailure> {
        match self.inherited_view().parent()? {
            Some(parent) => parent.start_primary_action_mode(child, callback),
            None => Ok(None),
        }
    }
    /// Original View shortcut dispatch to the focused descendant or the view itself.
    ///
    /// # Safety
    /// The original View hierarchy and event must remain live on their UI owner.
    unsafe fn dispatch_key_shortcut_event(&self, event: &crate::native_key_event::KeyEvent)
        -> Result<bool, CallbackFailure> {
        if let Some(group) = self.inherited_group() {
            return group.dispatch_key_shortcut_event_super(self.as_view_object(), event);
        }
        self.on_key_shortcut(event)
    }
    /// Last chance for the focused child chain to consume an unhandled direction.
    /// # Safety
    /// The focused view and this hierarchy remain on their common owner Looper.
    unsafe fn dispatch_unhandled_move(&self, focused: &ViewReference, direction: i32)
        -> Result<bool, CallbackFailure> {
        match self.inherited_group() {
            Some(group) => unsafe { group.dispatch_unhandled_move(focused, direction) },
            None => Ok(false),
        }
    }
    /// Original View.onKeyShortcut on the same focused receiver.
    ///
    /// # Safety
    /// The event and its original View are on the UI owner during virtual dispatch.
    unsafe fn on_key_shortcut(&self, event: &crate::native_key_event::KeyEvent)
        -> Result<bool, CallbackFailure> {
        let view = self.inherited_view();
        view.application_class().and_then(|class| class.on_key_shortcut(&view, event)).unwrap_or(Ok(false))
    }
    /// Actual group class's LayoutParams constructors, or null for a non-group.
    fn group_layout(&self) -> Option<&dyn ViewGroupLayout>;
    /// Original virtual onFinishInflate. View's base implementation is empty;
    /// concrete subclasses with a real override must provide that override.
    fn on_finish_inflate(&self) -> Result<(), CallbackFailure>;
    /// View.onCloseSystemDialogs is empty unless the receiver overrides it.
    ///
    /// # Safety
    /// Dispatch on this View's attached owner thread.
    unsafe fn on_close_system_dialogs(&self, _reason: Option<&[u16]>) -> Result<(), CallbackFailure> {
        Ok(())
    }
    /// Actual virtual onSetAlpha, not a guessed result for an unknown subclass.
    fn on_set_alpha(&self, alpha: i32) -> Result<bool, CallbackFailure>;
    /// Original virtual resolveLayoutParams, including the ViewGroup override.
    fn resolve_layout_params(&self) -> Result<(), CallbackFailure>;
    /// ViewGroup includes its original child count in this virtual query.
    fn has_transient_state(&self) -> bool;
    /// Invalidates the original Drawable on this callback's owning View.
    /// # Safety
    /// `who` borrows a live Drawable identity issued by this Framework owner.
    /// The caller preserves the original UI owner and retains the receiver,
    /// Drawable and supplying code/source through callback and release RETURN.
    unsafe fn invalidate_drawable(&self, who: *const c_void) -> Result<(), CallbackFailure>;
}


/// Original View.OnSystemUiVisibilityChangeListener. A concrete implementation
/// retains any independent callback/image root; View owns this same listener,
/// not a registration ID or a copied callback function.
pub trait SystemUiVisibilityChangeListener: Send + Sync {
    /// # Safety
    /// Invoke on the actual View callback owner with its complete source retained.
    unsafe fn on_system_ui_visibility_change(&self, visibility: i32)
        -> Result<(), CallbackFailure>;
}

/// Original concrete ViewGroup's parameter-construction virtual methods.
/// This synchronous class facet owns no hierarchy, callback registry, or defaults.
/// Actual TextView super methods used by its declaring APP subclass. All
/// state remains in that SAME TextView; no client decodes the owner's layout.
/// An operation's read is this exact already-held receiver on MAIN. After an
/// original callback, implementations select current fields under their own
/// storage lock; an entry snapshot/old text is not substituted for that read.
pub trait TextViewSuperclass {
    /// The same allocating TextView shared by Framework widget subclasses.
    fn text_view_owner(&self) -> &crate::native_text_view::TextView;
    /// Original TextView or its concrete built-in subclass accessibility class.
    fn text_accessibility_class_name(&self) -> &'static [u16];
    /// Original TextView.getFocusedRect on the live layout and selection.
    /// # Safety
    /// The reading loan names this TextView on its hierarchy owner.
    unsafe fn text_focus_rect(&self, read: &ViewReadLoan<'_>) -> Result<[i32; 4], CallbackFailure>;
    /// Original final getCurrentTextColor on this actual TextView's fields.
    fn current_text_color_super(&self)->u32;
    /// Original getExtendedPaddingTop, including lazy same-Layout creation.
    /// # Safety
    /// Same MAIN TextView/Context/text sources through Layout/error RETURN.
    unsafe fn extended_padding_top_super(&self,read:&ViewReadLoan<'_>)->Result<i32,CallbackFailure>;
    /// Original TextView fading rectangle and horizontal scroll distances.
    /// # Safety
    /// The same drawing owner and live Layout leases as onDraw.
    unsafe fn horizontal_fading_edges(&self, read: &ViewReadLoan<'_>)
        -> Result<([i32; 4], Option<[f32; 2]>), CallbackFailure>;
    /// Original setShadowLayer updates the same Paint/TextView/Editor fields.
    /// # Safety
    /// Same complete receiver, main/graphics owner and original sources to RETURN.
    unsafe fn set_text_shadow_layer(&self,radius:f32,dx:f32,dy:f32,color:u32)->Result<(),CallbackFailure>;
    /// Original EditText ancestry and the actual nullable Editor properties.
    fn autofill_is_edit_text(&self) -> bool;
    /// Same TextView.getMinLines, including the original non-lines -1 value.
    fn autofill_min_lines(&self) -> i32;
    /// Same nullable Editor.getImeOptions read, without creating its fields.
    fn autofill_ime_options(&self) -> i32;
    /// Original EditText.getText emptiness for automatic filling.
    fn autofill_text_is_empty(&self) -> Result<bool, CallbackFailure>;
    /// Original TextView text assignment using the same nullable incoming CharSequence.
    /// # Safety
    /// The actual TextView/Editor, text and watcher/component/code sources remain
    /// on their original serialized caller through filters, callbacks, failure and release RETURN.
    unsafe fn set_text_sequence_super(&self,value:Option<crate::native_spannable::TextLease>,read:&ViewReadLoan<'_>)->Result<(),CallbackFailure>;
    /// The inherited native TextView class verifies its actual drawable slots.
    /// # Safety
    /// The original drawable and complete TextView remain live on the UI owner.
    unsafe fn verify_text_drawable_super(&self, who: *const c_void) -> Result<bool, CallbackFailure>;
    /// Same TextView's nullable original text ColorStateList, retained by its owner.
    fn text_colors_super(&self)->Option<native_color_state_list_client::ColorStateList>;
    /// Original same Layout's line count, or zero while that TextView has no Layout.
    fn line_count_super(&self,read:&ViewReadLoan<'_>)->Result<i32,CallbackFailure>;
    /// Same actual Editor's inputType, or zero when this TextView has no Editor.
    fn input_type_super(&self)->i32;
    /// Original setInputType on the same TextView/Editor and transformation state.
    /// # Safety
    /// Retain this complete TextView, original text/listener sources and code on
    /// their serialized caller through relayout, callbacks, CF and foreign release RETURN.
    unsafe fn set_input_type_super(&self,value:i32,read:&ViewReadLoan<'_>)->Result<(),CallbackFailure>;
    /// Immutable actual Native superclass fact, never a requested XML name.
    fn is_button(&self)->bool;
    /// Returns this same TextView's original text or nullable hint with its actual
    /// TextLease sources, preserving failure rather than flattening to copied
    /// characters. The same held View supplies this field read; the returned
    /// text/hint still receives its own complete independent Text acceptance.
    fn original_text_super(&self, hint: bool, read: &ViewReadLoan<'_>) -> Result<Option<crate::native_spannable::TextLease>, CallbackFailure>;
    /// # Safety
    /// Same original serialized TextView, incoming buffer and callback roots.
    unsafe fn set_text_hint_super(&self, hint: Option<crate::native_spannable::TextLease>, read: &ViewReadLoan<'_>) -> Result<(), CallbackFailure>;
    /// # Safety
    /// Same original TextView/Editor fields and listener on the View's Looper.
    unsafe fn set_editor_action_super(&self, listener: Option<&crate::native_text_view::listener_abi::EditorActionInput>, read: &ViewReadLoan<'_>)
        -> Result<(), CallbackFailure>;
    /// # Safety
    /// Same original complete TextView/Editor and actual serialized hierarchy.
    unsafe fn layout_text_super(&self, changed: bool, bounds: [i32; 4], read: &ViewReadLoan<'_>) -> Result<(), CallbackFailure>;
    /// Exact TextView superclass body, not APP redispatch or plain View attach.
    /// # Safety
    /// Use the same complete TextView/Editor on its original attach caller; retain
    /// View, callbacks and component/code through attachment and failure release RETURN.
    unsafe fn attached_text_super(&self, read: &ViewReadLoan<'_>) -> Result<(), CallbackFailure>;
    /// Explicit original TextView body, without reentering an APP override.
    /// # Safety
    /// This actual TextView and its Layout/Drawables stay on their original RTL
    /// caller, with complete callback/component/code sources retained through release RETURN.
    unsafe fn rtl_text_super(&self,direction:i32)->Result<(),CallbackFailure>;
    /// Original TextView.mListeners store using the declared TextWatcher.
    /// # Safety
    /// Same actual receiver/listener fields on the View's Looper and complete source to RETURN.
    unsafe fn change_text_watcher_super(&self, value: Option<&crate::native_text_view::listener_abi::TextWatcherInput>, add: bool)
        -> Result<(), CallbackFailure>;
    /// Whether this TextView already owns a callback that must remain on its Looper.
    fn has_owner_bound_text_callbacks(&self) -> bool;
    /// Same TextView override reached from View.scrollTo/onScrollChanged.
    /// # Safety
    /// Same serialized View/Editor and actual component/image through return.
    unsafe fn on_text_scroll_changed(&self, position: [i32; 2], old: [i32; 2]) -> Result<(), CallbackFailure>;
    /// Original setSingleLine on the same TextView, including transformation
    /// and constraint changes rather than a client-side layout flag.
    /// # Safety
    /// Same serialized TextView/main owner through original callbacks.
    unsafe fn set_text_single_line(&self,value:bool,read:&ViewReadLoan<'_>)->Result<(),CallbackFailure>;
    /// Original setMaxLines updates this same TextView's constraints and existing
    /// layout/request path; it is not a separate client-side line-count field.
    fn set_text_max_lines(&self,value:i32)->Result<(),CallbackFailure>;
    /// Same getText().toString() result at the original selected callsite.
    fn text_string_super(&self)->Result<Arc<Vec<u16>>,CallbackFailure>;
    /// # Safety
    /// Same original TextView/Paint/layout owner through relayout callbacks.
    unsafe fn set_text_letter_spacing(&self,value:f32)->Result<(),CallbackFailure>;
    /// # Safety
    /// Explicit same TextView superclass callback, not APP redispatch.
    unsafe fn visibility_text_super(&self,visible:bool)->Result<(),CallbackFailure>;
    /// Same nullable Drawables.mDrawablePadding, default zero.
    fn text_compound_drawable_padding(&self)->i32;
    /// Same original final TextPaint/its inherited Paint API object, not a copy.
    fn text_paint_super(&self)->(*mut c_void,Reference);
    /// # Safety
    /// Same main hierarchy, full receiver/Context/image until return.
    unsafe fn measure_text_super(&self,width:i32,height:i32,read:&ViewReadLoan<'_>)->Result<(),CallbackFailure>;
    /// # Safety
    /// Same real Canvas and original TextView callback owner.
    unsafe fn draw_text_super(&self,canvas:&DrawingCanvas<'_>,read:&ViewReadLoan<'_>)->Result<(),CallbackFailure>;
    /// Original protected superclass array creator, not getDrawableState's cache.
    fn create_text_state_super(&self,extra:i32)->Result<Option<DrawableState>,CallbackFailure>;
    /// # Safety
    /// Same serialized TextView and each original child Drawable/source.
    unsafe fn set_text_compound_super(&self,values:[Option<DrawableReference>;4],relative:bool)
        ->Result<(),CallbackFailure>;
    /// Original setCompoundDrawablePadding property on this same allocation.
    fn set_text_compound_padding(&self,padding:i32)->Result<(),CallbackFailure>;
    /// # Safety
    /// Same original text/Paint/layout owner through hierarchy calls.
    unsafe fn set_text_size_super(&self,unit:i32,size:f32)->Result<(),CallbackFailure>;
    /// Original setTextAppearance(int) on this TextView's own Context.
    /// # Safety
    /// Same main hierarchy/Context through the synchronous style read and apply.
    unsafe fn set_text_appearance_super(&self,resource:i32,read:&ViewReadLoan<'_>)->Result<(),CallbackFailure>;
    /// # Safety
    /// Same original nullable plain String argument and callback owner.
    unsafe fn set_text_plain(&self,text:Option<&[u16]>,read:&ViewReadLoan<'_>)->Result<(),CallbackFailure>;
    /// Original ColorStateList object and same updateTextColors dispatch.
    fn set_text_color_super(&self,color:Option<native_color_state_list_client::ColorStateList>,read:&ViewReadLoan<'_>)
        ->Result<(),CallbackFailure>;
    /// # Safety
    /// Same native text layout and main hierarchy owner.
    unsafe fn set_text_ellipsize(&self,method:Option<crate::native_spannable::TruncateAt>)
        ->Result<(),CallbackFailure>;
}

/// Original concrete ViewGroup's LayoutParams construction and child callbacks.
/// This facet keeps the same chosen group/Context and parameter allocations;
/// it does not provide a default class replacement or a second hierarchy owner.
pub trait ViewGroupLayout: Send + Sync {
    /// Original class addView overload's prefix. ViewGroup itself has no
    /// additional check; ScrollView preserves its single-child override.
    fn check_add_view(&self, _group: &ViewGroup) -> Result<(), CallbackFailure> { Ok(()) }

    /// Actual generateDefaultLayoutParams override. Only the original selected
    /// class supplies this; a missing subclass implementation is not silently
    /// replaced with the generic ViewGroup constructor.
    fn default_layout_params(&self)->Result<Option<Arc<dyn LayoutParamsObject>>,CallbackFailure>{
        Err(construction::unpaired("selected ViewGroup generateDefaultLayoutParams override"))
    }
    /// Original ViewGroup.onViewAdded superclass is empty; APP subclasses may override.
    /// Forward the caller's same complete parent/child sources when held.
    /// None preserves an internal call's original independent acceptance.
    fn on_view_added(&self,_child:&Arc<dyn ViewObject>,_receiver:Option<&ViewReference>,
        _child_source:Option<&ViewReference>)->Result<(),CallbackFailure>{Ok(())}
    /// Actual original class onViewRemoved callback, before the hierarchy listener.
    fn on_view_removed(&self, child: &Arc<dyn ViewObject>, receiver:Option<&ViewReference>,
        child_source:Option<&ViewReference>) -> Result<(), CallbackFailure>;
    /// The actual class's XML constructor, using this group Context.
    /// # Safety
    /// Same caller, live parser cursor and Context/component root.
    unsafe fn generate_layout_params(&self, parser: &mut native_system_resources_client::XmlResourceParser)
        -> Result<Arc<dyn LayoutParamsObject>, CallbackFailure>;
    /// Original instanceof/non-null check, not a width/height heuristic.
    fn check_layout_params(&self, params: &Arc<dyn LayoutParamsObject>) -> Result<bool,CallbackFailure>;
    /// Actual class conversion when checkLayoutParams returns false.
    fn copy_layout_params(&self, params: &Arc<dyn LayoutParamsObject>)
        -> Result<Arc<dyn LayoutParamsObject>, CallbackFailure>;

    /// Copies the plain inherited dimensions when the concrete parent rejects Window params.
    fn copy_window_layout_params(&self, _size: (i32, i32))
        -> Result<Arc<dyn LayoutParamsObject>, CallbackFailure> {
        Err(construction::unpaired("ViewGroup addView existing WindowManager.LayoutParams conversion"))
    }
}

/// Real virtual methods called during View's superclass construction. This
/// synchronous borrowed projection has no factory or object state. Inherited
/// methods retain their original View body; FrameLayout/Decor supply overrides.
pub trait ViewConstructorOverrides {
    /// The real declaring APP class, if this original constructor has one.
    /// Native Framework constructors retain their existing no-subclass path.
    fn application_class(&self) -> Option<Arc<ApplicationClass>> { None }
    /// Original inherited View.onScrollChanged during these constructors. TextView's
    /// later Editor field is still null at this superclass point; an actual override
    /// must provide its pre-initializer body here, not publish a substitute allocation.
    /// # Safety
    /// Same synchronous construction owner with the complete constructing source alive.
    unsafe fn on_scroll_changed(&self, view: &View, position: [i32; 2], old: [i32; 2])
        -> Result<(), CallbackFailure> { view.on_constructor_scroll_changed(position, old) }
    /// Original inherited View.onSetAlpha for current constructors. A concrete
    /// class with an override supplies that exact pre-initializer dispatch.
    fn on_set_alpha(&self, _view: &View, _alpha: i32) -> Result<bool, CallbackFailure> { Ok(false) }
    /// Current ViewGroup subclasses see their original null mFocused before their
    /// initializer; the inherited View flag is already live during super.
    fn has_focus(&self, view: &View) -> Result<bool, CallbackFailure> { Ok(view.is_focused()) }
    /// Original instanceof FrameLayout in the pre-M foreground attribute guard.
    fn is_frame_layout(&self) -> bool;
    /// # Safety
    /// Runs synchronously during this actual View allocation's constructor.
    unsafe fn set_background(&self, view: &Arc<View>, background: Option<DrawableReference>)
        -> Result<(), CallbackFailure>;
    /// # Safety
    /// Same constructor owner, with no field guard across this virtual method.
    unsafe fn set_foreground_gravity(&self, view: &Arc<View>, gravity: i32)
        -> Result<(), CallbackFailure>;
}

/// Same Root/hierarchy shared AttachInfo allocation and original attached-window members.
pub struct AttachInfo {
    /// Same nullable original mSession; constructing this object does not open a session.
    pub session: Option<crate::native_window_session_client::WindowSession>,
    /// Same original IWindow, including its Binder identity and weak Root receiver.
    pub window: crate::native_view_root_impl::ViewRootWindow,
    /// Mutable original display member, not a snapshot of DisplayInfo.
    pub display: Mutex<Option<native_display_client::Display>>,
    /// Same already-created ViewRootHandler, never a replacement Handler/queue.
    pub handler: native_handler_runtime::Handler,
    /// Actual ViewTreeObserver allocated at the end of this constructor.
    pub tree_observer: Arc<crate::native_view_tree_observer::ViewTreeObserver>,
    /// Original mRecomputeGlobalAttributes, read by hierarchy propagation.
    pub recompute_global_attributes: AtomicBool,
    // Same actual Root; its external owner/queued uses retain strong leases. This
    // resident reverse edge must not close Root -> hierarchy -> Root ownership.
    view_root: crate::native_view_root_impl::ViewRootBinding,
    // Original AttachInfo.mSystemUiVisibility; written by its actual Root dispatch.
    /// Original shared mSystemUiVisibility.
    pub system_ui_visibility: std::sync::atomic::AtomicI32,
    // Same IWindow Binder supplied by the actual AttachInfo constructor. Detached
    // Views have no AttachInfo; this is not the Activity/application window token.
    window_token: binder::SpIBinder,
    /// Original live mHasWindowFocus, distinct from Root's app visibility.
    pub has_window_focus: AtomicBool,
    /// Original same KeyEvent.DispatcherState for this attached hierarchy.
    pub key_dispatch_state: Arc<crate::native_key_event::DispatcherState>,
    /// Original final mGivenInternalInsets shared with this tree's listeners.
    /// No AttachInfo storage guard or exclusive object loan crosses dispatch.
    pub given_internal_insets: crate::native_view_tree_observer::InternalInsetsInfo,
    /// Original nullable root/panel members and mutable setView/attach fields.
    pub fields: Mutex<AttachInfoFields>,
    // Root owns the original list. Its elements point back to this same Ai,
    // so Ai keeps only this weak association, never another owning list.
    scroll_containers: Weak<AttachInfoScrollContainers>,
}

// A synchronous Ai local: the same physical Ai, its actual Root pinned at the
// read and the reading receiver. It is not an independent Ai API/owner.
#[derive(Clone)]
pub(in crate::native_view) struct AttachRead {
    info: Arc<AttachInfo>, _root: Option<crate::native_view_root_impl::ViewRootPin>, _receiver: native_application_abi::SourceLease,
}
impl std::ops::Deref for AttachRead {
    type Target = AttachInfo;
    fn deref(&self) -> &AttachInfo { &self.info }
}
impl AttachRead {
}

/// Original AttachInfo fields consumed by Root's creation and attach path.
/// These values remain on this one shared AttachInfo, not duplicated per View.
pub struct AttachInfoFields {
    /// Original nullable mRootView, pointing inward to the same hierarchy allocation.
    pub root_view: Option<ViewWeakBinding>,
    /// Original AccessibilityWindowInfo.UNDEFINED_WINDOW_ID; connection
    /// registration writes this same AttachInfo member, not a Root-side ID.
    pub accessibility_window_id: i32,
    /// Original mAccessibilityFetchFlags, shared with the actual query owner.
    /// The AttachInfo constructor leaves it zero; inclusion reads this live field.
    pub accessibility_fetch_flags: i32,
    /// Original nullable mPanelParentWindowToken.
    pub panel_parent_window_token: Option<binder::SpIBinder>,
    /// Original mHardwareAccelerated.
    pub hardware_accelerated: bool,
    /// Original mHardwareAccelerationRequested.
    pub hardware_acceleration_requested: bool,
    /// Same actual ThreadedRenderer allocation; only a strong field lease lives
    /// in this leaf edge, with no copied renderer or View authority.
    pub threaded_renderer: Option<crate::native_threaded_renderer_reference::ThreadedRendererReference>,
    /// Original live mDisplayState.
    pub display_state: i32,
    /// Original mApplicationScale.
    pub application_scale: f32,
    /// Original mScalingRequired.
    pub scaling_required: bool,
    /// Original mWindowLeft.
    pub window_left: i32,
    /// Original mWindowTop.
    pub window_top: i32,
    /// Original mAlwaysConsumeSystemBars.
    pub always_consume_system_bars: bool,
    /// Original mWindowVisibility.
    pub window_visibility: i32,
    /// Original mUse32BitDrawingCache.
    pub use_32_bit_drawing_cache: bool,
    drawing_cache_canvas: Option<Arc<crate::native_canvas::Canvas>>,
    /// Original mutable mCaptionInsets.
    pub caption_insets: crate::native_rect::Rect,
    /// Original mHasNonEmptyGivenInternalInsets.
    pub has_non_empty_given_internal_insets: bool,
    /// Original mInTouchMode.
    pub in_touch_mode: bool,
    /// Original ViewPostIme pointer-dispatch scope, shared by all attached Views.
    pub handling_pointer_event: bool,
    /// Original requestUnbufferedDispatch(MotionEvent) request in that scope.
    pub unbuffered_dispatch_requested: bool,
    /// Original mDebugLayout.
    pub debug_layout: bool,
    /// Original mKeepScreenOn.
    pub keep_screen_on: bool,
    /// Original mNeedsUpdateLightCenter.
    pub needs_update_light_center: bool,
    /// Original mDisabledSystemUiVisibility.
    pub disabled_system_ui_visibility: i32,
    /// Original mHasSystemUiListeners.
    pub has_system_ui_listeners: bool,
    /// Original mViewVisibilityChanged.
    pub view_visibility_changed: bool,
    /// Original mForceReportNewAttributes.
    pub force_report_new_attributes: bool,
    /// Original mutable mContentInsets.
    pub content_insets: crate::native_rect::Rect,
    /// Original mutable mStableInsets.
    pub stable_insets: crate::native_rect::Rect,
    /// Original mutable mVisibleInsets.
    pub visible_insets: crate::native_rect::Rect,
    /// Same original nullable content insets listener.
    pub content_on_apply_window_insets_listener:
        Option<Arc<dyn crate::native_window_content_insets::OnContentApplyWindowInsetsListener>>,
    /// Original false initializer; Root's real post-layout writer sets this.
    pub ready_for_content_capture_updates: bool,
    /// Original nullable mContentCaptureManager. The positive lazy Context
    /// service producer is not paired yet; null is this actual field's initial
    /// value, not a repeated query forced to return false.
    pub content_capture_manager: Option<crate::native_handler_runtime_owner::LooperLocalLease<Reference>>,
    /// Original nullable content-capture event collection lease.
    pub content_capture_events: Option<crate::native_handler_runtime_owner::LooperLocalLease<Reference>>,
    /// Same reusable Outline used by every View on this hierarchy's main owner.
    pub tmp_outline: Arc<crate::native_graphics_outline::Outline>,
    /// Original AttachInfo.mTmpInvalRect shared across synchronous invalidation.
    pub tmp_inval_rect: Arc<Mutex<crate::native_rect::Rect>>,
    /// Same original mInvalidateChildLocation array, reused across parent callbacks.
    pub invalidate_child_location: Arc<Mutex<[i32; 2]>>,
    /// Same original mTmpTransformRect, reused by child and parent matrix mappings.
    pub tmp_transform_rect: Arc<Mutex<crate::native_graphics_matrix_client::RectF>>,
    /// Original nullable list for RenderNode animators started before renderer creation.
    pub pending_animating_render_nodes: Option<Vec<crate::native_render_node::RenderNode>>,
    /// Original nullable lazily-themed accessibility focus Drawable.
    pub accessibility_focus_drawable: Option<DrawableReference>,
    /// Original mDrawingTime assigned by Root.draw, queried by its children.
    pub drawing_time: i64,
    /// Original scroll-to writer flags the same AttachInfo before Root.draw.
    pub view_scroll_changed: bool,
    /// Same inward mViewRequestingLayout identity. Some preserves the original
    /// non-null marker even after an error without a View→AttachInfo→View cycle.
    /// This weak identity is not promoted into an outward View consumer.
    pub view_requesting_layout: Option<Weak<View>>,
    /// Original nullable tooltip host, pointing inward to its actual View.
    pub tooltip_host: Option<ViewWeakBinding>,
}
impl AttachInfo {
    pub(in crate::native_view) fn add_scroll_container(&self, target: ViewBinding) -> Result<(), CallbackFailure> {
        self.scroll_containers.upgrade().ok_or_else(||
            construction::unpaired("actual AttachInfo scroll-container owner retired"))?.add(target)
    }
    pub(in crate::native_view) fn remove_scroll_container(&self, target: &Arc<View>) -> Result<(), CallbackFailure> {
        self.scroll_containers.upgrade().ok_or_else(||
            construction::unpaired("actual AttachInfo scroll-container owner retired"))?.remove(target);
        Ok(())
    }
    /// Promotes this same original Root inward field for an actual active consumer.
    pub fn view_root(&self) -> Result<Option<crate::native_view_root_impl::ViewRootReference>, CallbackFailure> {
        self.view_root.rooted().map(|root| root.into_owned()).transpose()
    }
    /// Original View.AttachInfo constructor. The debug-layout field initializer
    /// runs before assignments; the virtual target-SDK getter for mTreeObserver
    /// runs after them. Failure never publishes a partially attached hierarchy.
    pub fn new(session: Option<crate::native_window_session_client::WindowSession>,
        window: crate::native_view_root_impl::ViewRootWindow, display: native_display_client::Display,
        root: &crate::native_view_root_impl::ViewRootPin, handler: native_handler_runtime::Handler,
        context: &dyn ViewContext, scroll_containers: &Arc<AttachInfoScrollContainers>)
        -> Result<Arc<Self>, CallbackFailure> {
        let given_internal_insets = crate::native_view_tree_observer::InternalInsetsInfo::new();
        let key_dispatch_state = Arc::new(crate::native_key_event::DispatcherState::new());
        let raw_debug = native_system_properties::get("debug.layout")
            .map_err(CallbackFailure::new)?;
        // DisplayProperties' generated Boolean parser accepts only 0/1 and
        // case-insensitive false/true, unlike SystemProperties.getBoolean.
        let debug_layout = raw_debug == "1" || raw_debug.eq_ignore_ascii_case("true");
        let window_token = window.as_binder();
        let view_root = root.inward_binding();
        let tree_observer = crate::native_view_tree_observer::ViewTreeObserver::new(
            || context.application_target_sdk())?;
        Ok(Arc::new(Self { session, window, display: Mutex::new(Some(display)), handler,
            tree_observer, view_root, window_token,
            scroll_containers: Arc::downgrade(scroll_containers),
            recompute_global_attributes: AtomicBool::new(false),
            system_ui_visibility: std::sync::atomic::AtomicI32::new(0),
            has_window_focus: AtomicBool::new(false), key_dispatch_state, given_internal_insets,
            fields: Mutex::new(AttachInfoFields { root_view: None,
                accessibility_window_id: -1, accessibility_fetch_flags: 0,
                panel_parent_window_token: None, hardware_accelerated: false,
                hardware_acceleration_requested: false, display_state: 0,
                threaded_renderer: None,
                application_scale: 0.0, scaling_required: false, window_left: 0,
                window_top: 0, always_consume_system_bars: false, window_visibility: 0,
                use_32_bit_drawing_cache: false, drawing_cache_canvas: None,
                caption_insets: crate::native_rect::Rect::default(),
                has_non_empty_given_internal_insets: false,
                in_touch_mode: false, handling_pointer_event: false, unbuffered_dispatch_requested: false,
                debug_layout, keep_screen_on: false,
                needs_update_light_center: false, disabled_system_ui_visibility: 0,
                has_system_ui_listeners: false, view_visibility_changed: false,
                force_report_new_attributes: false,
                content_insets: crate::native_rect::Rect::default(),
                stable_insets: crate::native_rect::Rect::default(),
                visible_insets: crate::native_rect::Rect::default(),
                content_on_apply_window_insets_listener: None,
                ready_for_content_capture_updates: false,
                content_capture_manager: None, content_capture_events: None,
                tmp_outline: Arc::new(crate::native_graphics_outline::Outline::default()),
                tmp_inval_rect: Arc::new(Mutex::new(crate::native_rect::Rect::default())),
                invalidate_child_location: Arc::new(Mutex::new([0; 2])),
                tmp_transform_rect: Arc::new(Mutex::new(crate::native_graphics_matrix_client::RectF::default())),
                pending_animating_render_nodes: None, accessibility_focus_drawable: None,
                drawing_time: 0, view_scroll_changed: false, view_requesting_layout: None,
                tooltip_host: None }) }))
    }
}

/// One original unique Drawable, retained by same-object View fields and active borrows.
/// The field guard is never held across a real Drawable callback.
pub type DrawableReference = Arc<Mutex<DrawableInstanceHandle>>;

/// Same original ImageView storage for an API call or a declaring subclass's super call.
pub trait ImageViewSuperclass {
    /// Current Drawable retained from this same ImageView's storage.
    fn image_drawable(&self) -> Option<DrawableReference>;
    /// # Safety
    /// Main owner, complete View source and original Drawable through return.
    unsafe fn set_image_drawable_super(&self, drawable: Option<DrawableReference>) -> Result<(), CallbackFailure>;
    /// # Safety
    /// Main owner and complete View source through the Drawable's level callback.
    unsafe fn set_image_level_super(&self, level: i32) -> Result<(), CallbackFailure>;
    /// # Safety
    /// Main owner and complete ImageView through mutations of the current Drawable.
    unsafe fn set_image_tint_list_super(&self, tint: Option<native_color_state_list_client::ColorStateList>)
        -> Result<(), CallbackFailure>;
    /// # Safety
    /// Main owner and complete View source. The scale type is a checked enum value.
    unsafe fn set_image_scale_type_super(&self, scale_type: i32) -> Result<(), CallbackFailure>;
    /// # Safety
    /// Main owner and this View's actual onDraw recording surface.
    unsafe fn draw_image_super(&self, canvas: &crate::native_render_node::canvas::DrawingCanvas<'_>) -> Result<(), CallbackFailure>;
}
/// Same original ProgressBar storage for its SDK APIs.
pub trait ProgressBarSuperclass {
    /// Original ProgressBar.setIndeterminate(boolean).
    /// # Safety
    /// Main owner and complete ProgressBar source through return.
    unsafe fn set_indeterminate_api(&self, indeterminate: bool) -> Result<(), CallbackFailure>;
    /// Original ProgressBar.setProgress(int).
    /// # Safety
    /// Main owner and complete ProgressBar source through return.
    unsafe fn set_progress_api(&self, progress: i32) -> Result<(), CallbackFailure>;
}
struct ForegroundInfo {
    drawable: Option<DrawableReference>,
    tint: Option<Arc<Mutex<BackgroundTint>>>,
    gravity: i32,
    inside_padding: bool,
    bounds_changed: bool,
}
impl Default for ForegroundInfo {
    fn default() -> Self {
        Self { drawable: None, tint: None, gravity: 0x77, inside_padding: true,
            bounds_changed: true }
    }
}

#[allow(dead_code)]
struct Fields {
    detached_owner: std::thread::ThreadId,
    resources: Option<Resources>,
    view_flags: i32,
    private_flags: i32,
    sending_hover_accessibility_events: bool,
    private_flags2: i32,
    private_flags3: i32,
    private_flags4: i32,
    traversal_tracing: Option<Arc<traversal_tracing::TracingStrings>>,
    touch_slop: i32,
    ambiguous_gesture_multiplier: f32,
    over_scroll_mode: i32,
    user_padding_start: i32,
    user_padding_end: i32,
    system_ui_visibility: i32,
    window_insets_animation_callback: Option<Arc<dyn crate::native_window_insets_animation::Callback>>,
    on_apply_window_insets_listener: Option<Arc<dyn insets_animation::OnApplyWindowInsetsListener>>,
    id: i32,
    content_description: Option<crate::native_spannable::TextRef>,
    tooltip: Option<Box<tooltip::TooltipInfo>>,
    pointer_icon_type: Option<i32>,
    state_description: Option<crate::native_spannable::TextRef>,
    accessibility_pane_title: Option<crate::native_spannable::TextRef>,
    accessibility_delegate:Option<Arc<accessibility_delegate::AccessibilityDelegate>>,
    tag: Option<tag::StoredTag>,
    keyed_tags:Option<crate::native_sparse_array::SparseArray<Arc<keyed_tags::Entry>>>,
    transition_name: Option<Arc<Vec<u16>>>,
    next_focus_ids: [i32; 6],
    accessibility_traversal: [i32; 2],
    label_for_id: i32,
    explicit_accessibility_data_sensitive: i32,
    inferred_accessibility_data_sensitive: i32,
    vertical_scrollbar_position: i32,
    // Accepted ancestor / weak hierarchy back edge / nested callbacks / stop, disable or detach.
    // Java strongly retains it. A retired ancestor can no longer receive Native callbacks.
    nested_scrolling_parent: Option<Weak<dyn ViewParent>>,
    accessibility_view_id: i32,
    accessibility_id_registered: bool,
    accessibility_throttles: Option<Box<accessibility_events::EventThrottles>>,
    window_attach_count: i32,
    autofill_id: Option<Arc<crate::native_autofill_id::AutofillId>>,
    autofill_view_id: i32,
    autofill_hints: Option<crate::native_autofill_manager_reference::AutofillHints>,
    autofill_visibility_handler: Option<native_handler_runtime::Handler>,
    start_activity_request_who: Option<Arc<Vec<u16>>>,
    unbuffered_input_source: i32,
    parent: Option<Weak<dyn ViewParent>>,
    layout_params: Option<ViewLayoutParamsReference>,
    unhandled_key_listeners: Option<Vec<crate::native_handler_runtime_owner::LooperLocalLease<Reference>>>,
    system_ui_listener: Option<Arc<dyn SystemUiVisibilityChangeListener>>,
    listener_info_initialized: bool,
    attach_state_listeners: Option<Arc<Vec<Option<Arc<attach_listeners::Listener>>>>>,
    gesture_info: gesture_rects::ListenerInfo,
    attach_info: Option<Arc<AttachInfo>>,
    floating_tree_observer: Option<Arc<crate::native_view_tree_observer::ViewTreeObserver>>,
    render_node: Option<crate::native_render_node::RenderNode>,
    background_render_node: Option<crate::native_render_node::RenderNode>,
    layer_type: i32,
    layer_paint: Option<crate::native_graphics_paint::SharedPaint>,
    recreate_display_list: bool,
    outline_provider: Option<Arc<dyn outline_provider::ViewOutlineProvider>>,
    source_layout_id: u32,
    padding: [i32; 4],
    user_padding_left_initial: i32,
    user_padding_right_initial: i32,
    user_padding_left: i32,
    user_padding_right: i32,
    user_padding_bottom: i32,
    left_padding_defined: bool,
    right_padding_defined: bool,
    minimum_width: i32,
    minimum_height: i32,
    handwriting_bounds_offsets: [f32; 4],
    last_is_opaque: bool,
    content_capture_session_cached: bool,
    drawable_state: Option<crate::native_state_set::DrawableState>,
    background: Option<DrawableReference>,
    background_resource: u32,
    scroll_indicator_drawable: Option<DrawableReference>,
    background_size_changed: bool,
    layout_insets: Option<crate::native_graphics_drawable::Insets>,
    background_tint: Option<Arc<Mutex<BackgroundTint>>>,
    default_focus_highlight: Option<DrawableReference>,
    default_focus_highlight_cache: Option<DrawableReference>,
    default_focus_highlight_enabled: bool,
    focus_change_listener: Option<Arc<dyn focus_dispatch::OnFocusChangeListener>>,
    key_listener: Option<Arc<dyn OnKeyListener>>,
    click_listener: Option<Arc<dyn item_listeners::OnClickListener>>,
    long_click_listener:Option<Arc<dyn item_listeners::OnLongClickListener>>,
    context_menu_listener: Option<Arc<context_menu::ContextMenuListener>>,
    touch_listener:Option<Arc<dyn item_listeners::OnTouchListener>>,
    foreground_info: Option<ForegroundInfo>,
    scroll_cache: Option<Arc<ScrollabilityCache>>,
    drawing_cache_background_color: i32,
    drawing_cache: Option<Arc<crate::native_bitmap::Bitmap>>,
    unscaled_drawing_cache: Option<Arc<crate::native_bitmap::Bitmap>>,
    caching_failed: bool,
    state_list_animator: Option<Arc<crate::native_value_animator::state_list_animator::StateListAnimator>>,
    scroll: [i32; 2],
    bounds: [i32; 4],
    ghost_view: Option<crate::native_handler_runtime_owner::LooperLocalLease<Reference>>,
    /// OverlayViewGroup / retained / host drawing layer / release with this View.
    overlay: Option<Arc<overlay::OverlayViewGroup>>,
    current_animation: Option<crate::native_handler_runtime_owner::LooperLocalLease<Reference>>,
    transformation_info: Option<TransformationInfo>,
    transient_state_count: i32,
    property_animator: Option<Arc<property_animator::ViewPropertyAnimator>>,
    // Original mShouldFakeFocus, written even before the actual attach dispatch.
    should_fake_focus: bool,
    // Original mRunQueue; inner actions use weak resident enclosing edges.
    run_queue: Option<Arc<HandlerActionQueue>>,
    pending_check_for_long_press: Option<Arc<key_dispatch::CheckForLongPress>>,
    long_click_x: f32, long_click_y: f32,
    perform_click:Option<Arc<touch::TouchAction>>,
    unset_pressed_state:Option<Arc<touch::TouchAction>>,
    in_context_button_press:bool, ignore_next_up_event:bool,
    has_performed_long_press: bool,
    pending_check_for_tap: Option<Arc<touch::TouchAction>>,
    // Original private primitive sparse cache; clear keeps its physical backing.
    measure_cache: Option<crate::native_sparse_array::LongSparseLongArray>,
    measured_width: i32,
    measured_height: i32,
    old_width_measure_spec: i32,
    old_height_measure_spec: i32,
    clip_bounds: Option<crate::native_rect::Rect>,
    default_focus_highlight_size_changed: bool,
    round_scrollbar_renderer: Option<crate::native_handler_runtime_owner::LooperLocalLease<Reference>>,
    layout_change_listeners: Option<Vec<layout::LayoutChangeListener>>,
    handwriting_delegator_callback: Option<crate::native_handler_runtime_owner::LooperLocalLease<Reference>>,
    is_handwriting_delegate: bool,
}

#[allow(dead_code)]
struct TransformationInfo {
    alpha: f32, transition_alpha: f32,
    matrix: Arc<Mutex<crate::native_graphics_matrix_client::Matrix>>,
    inverse_matrix: Option<Arc<Mutex<crate::native_graphics_matrix_client::Matrix>>>,
}

#[derive(Default)]
struct BackgroundTint {
    tint: Option<native_color_state_list_client::ColorStateList>,
    blend_mode: Option<i32>,
    has_tint: bool,
    has_blend_mode: bool,
}

/// Original View state shared by the concrete FrameLayout/Decor object, never cloned.
#[repr(transparent)]
pub struct View {
    storage: std::mem::ManuallyDrop<ViewData>,
}

// Keep automatic field destruction in the declaring crate. An empty Drop impl
// would still expand those field drops in every Arc<View> consumer. Storage is
// inline: no second allocation, refcount, registry or lifetime relationship.
// Fields retain their original declaration order and are destroyed exactly once,
// including Rust's normal cleanup of remaining fields during unwinding.
#[doc(hidden)]
pub struct ViewData {
    self_reference: Weak<View>,
    // One lazy Object hash slot for this same actual instance. Every subclass
    // and SDK/member alias uses its one original View base, never a new slot.
    identity_hash: std::sync::atomic::AtomicI32,
    // One original View object, including its most-derived complete allocation.
    // Superclass/SDK aliases share this metadata; binding a derived class is
    // not construction of another Android object.
    object_token: native_handler_runtime::ObjectToken,
    // Installed with the View allocation, before any constructor override can
    // observe it. Physical capture can test presence without retaining the class.
    application_class: Option<Arc<ApplicationClass>>,
    context: Option<Arc<dyn ViewContext>>,
    class_name: Vec<u16>,
    allocation: Mutex<Option<Weak<dyn ViewObject>>>,
    physical_pins: Mutex<physical::PhysicalPins>,
    initial_drawable_state: Mutex<Option<Arc<dyn InitialDrawableState>>>,
    fields: Mutex<Fields>,
}
impl std::ops::Deref for View {
    type Target = ViewData;
    fn deref(&self) -> &ViewData { &self.storage }
}
impl Drop for View {
    #[inline(never)]
    fn drop(&mut self) {
        let fields = self.storage.fields.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.accessibility_id_registered {
            let id = fields.accessibility_view_id;
            let allocation = self.storage.allocation.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(allocation) = allocation {
                accessibility_node_id::retire(id, allocation);
            } else {
                let base: Weak<dyn ViewObject> = self.storage.self_reference.clone();
                accessibility_node_id::retire(id, &base);
            }
        }
        // This private slot is initialized by the only constructor, never taken
        // or exposed mutably, and is not read again after this final Drop call.
        unsafe { std::mem::ManuallyDrop::drop(&mut self.storage); }
    }
}

// Original java.lang.Math.round(float), including negative ties, NaN and saturation.
fn round_location(value: f32) -> i32 {
    let bits = value.to_bits() as i32;
    let shift = 149 - ((bits & 0x7f80_0000) >> 23);
    if (0..32).contains(&shift) {
        let mut significand = (bits & 0x007f_ffff) | 0x0080_0000;
        if bits < 0 { significand = -significand; }
        ((significand >> shift) + 1) >> 1
    } else { value as i32 }
}
impl ViewObject for View {
    fn inherited_view(&self) -> Arc<View> {
        self.self_reference.upgrade().expect("live original View allocation")
    }
    fn inherited_group(&self) -> Option<Arc<ViewGroup>> { None }
    fn group_layout(&self) -> Option<&dyn ViewGroupLayout> { None }
    fn on_finish_inflate(&self) -> Result<(), CallbackFailure> {
        if let Some(result) = unsafe { self.application_class().and_then(|class|
            class.on_finish_inflate(&self.inherited_view())) } { return result; }
        // The actual View.onFinishInflate base body is empty.
        Ok(())
    }
    fn on_set_alpha(&self, alpha: i32) -> Result<bool, CallbackFailure> {
        unsafe { self.application_class().and_then(|class|
            class.on_set_alpha(&self.inherited_view(), alpha)).unwrap_or(Ok(false)) }
    }
    fn resolve_layout_params(&self) -> Result<(), CallbackFailure> {
        self.resolve_layout_params_super()
    }
    fn has_transient_state(&self) -> bool { self.has_transient_state() }
    unsafe fn invalidate_drawable(&self, who: *const c_void) -> Result<(), CallbackFailure> {
        self.invalidate_drawable_class(who)
    }
}

impl View {
    /// Same declaring-class facet; no field guard spans a foreign APP method.
    pub fn application_class(&self) -> Option<Arc<ApplicationClass>> {
        self.application_class.clone()
    }
    /// Dispatches the original CollapsibleActionView callback on its actual UI owner.
    pub(crate) unsafe fn dispatch_collapsible_action_view(self: &Arc<Self>, expanded: bool)
        -> Result<(), CallbackFailure> {
        let Some(class) = self.application_class.as_ref() else { return Ok(()); };
        let dispatched = if expanded { class.on_action_view_expanded(self) }
        else { class.on_action_view_collapsed(self) };
        dispatched.unwrap_or(Ok(()))
    }
    /// Same class-wide compatibility bit used by the two original layout subclasses.
    pub fn preserve_margin_params_in_layout_param_conversion() -> bool {
        compatibility::preserve_margin_conversion()
    }
    /// PhoneWindow.setTitle asks the attached ViewRootImpl to report its attributes
    /// on the next traversal. The Decor and its root share this AttachInfo.
    pub fn notify_window_title_changed_if_attached(&self) -> Result<(), CallbackFailure> {
        if let Some(attach) = self.attach_info() {
            attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .force_report_new_attributes = true;
        }
        Ok(())
    }

    /// Original hasWindowFocus returns false for this constructor-null AttachInfo.
    /// It does not infer focus from visibility, an Activity token or a global display.
    pub fn has_window_focus(&self) -> Result<bool, CallbackFailure> {
        let info = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .attach_info.clone();
        Ok(info.as_ref().map_or(false, |info| info.has_window_focus
            .load(std::sync::atomic::Ordering::Relaxed)))
    }
    /// LayoutInflater's original getViewRootImpl guard and synchronous notification
    /// on this same attached Root. An unattached View does not create a renderer.
    pub fn notify_renderer_of_expensive_frame_if_attached(&self) -> Result<(), CallbackFailure> {
        if let Some(root) = self.view_root()? {
            // SAFETY: original hierarchy/renderer caller, with the complete
            // same Root retained and no View field guard across native work.
            unsafe { root.notify_renderer_of_expensive_frame(); }
        }
        Ok(())
    }
    /// Original View class compatibility bit read by DecorView.setWindowBackground.
    pub fn broken_window_background() -> bool { compatibility::broken_window_background() }

    /// Reads the original View class compatibility flag for inset-driven layout.
    pub fn force_layout_when_insets_changed() -> bool {
        compatibility::force_layout_when_insets_changed()
    }

    /// The original base body is a local flag/cache operation, not a parent
    /// request or virtual APP callback. Root dispatches the actual class first.
    pub fn force_layout_super(&self) {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(cache) = fields.measure_cache.as_mut() { cache.clear(); }
        fields.private_flags |= 0x1000 | i32::MIN;
    }

    fn update_local_system_ui_visibility_super(self: &Arc<Self>, value: i32, changes: i32)
        -> Result<bool, CallbackFailure> {
        let previous = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .system_ui_visibility;
        let updated = (previous & !changes) | (value & changes);
        if updated == previous { return Ok(false); }
        self.set_system_ui_visibility(updated)?;
        Ok(true)
    }

    unsafe fn dispatch_system_ui_visibility_changed_super(&self, visibility: i32)
        -> Result<(), CallbackFailure> {
        let listener = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .system_ui_listener.clone();
        if let Some(listener) = listener {
            listener.on_system_ui_visibility_change(visibility & 0x0000_3ff7)?;
        }
        Ok(())
    }

    /// Stores the original listener and propagates the same parent's attribute-update request.
    pub fn set_on_system_ui_visibility_change_listener(self: &Arc<Self>,
        listener: Option<Arc<dyn SystemUiVisibilityChangeListener>>) -> Result<(), CallbackFailure> {
        let (old, parent) = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let old = std::mem::replace(&mut fields.system_ui_listener, listener);
            fields.listener_info_initialized = true;
            let parent = match (&fields.parent, &fields.attach_info) {
                (Some(parent), Some(info)) if !info.recompute_global_attributes
                    .load(std::sync::atomic::Ordering::Relaxed) => Some(parent.clone()),
                _ => None,
            };
            (old, parent)
        };
        drop(old);
        if let Some(parent) = parent {
            let parent = parent.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedViewParent))?;
            self.with_physical_receiver(|view| parent.recompute_view_attributes(view))?;
        }
        Ok(())
    }

    /// View(Context)'s actual initialization order. The supplied class name is that
    /// concrete constructor's getClass().getName (Decor/FrameLayout), not a VM class cache.
    /// This method does not apply the four-argument constructor's styled attributes.
    /// # Safety
    /// Any APP Context methods run synchronously on their original caller. The caller
    /// retains that component/image throughout construction, including all failure paths.
    pub unsafe fn new_context(context: Option<Arc<dyn ViewContext>>, class_name: &[u16],
        ids: &ConstructorResources) -> Result<Arc<Self>, CallbackFailure> {
        Self::new_context_with_class(context, class_name, ids, None)
    }

    /// Original View(Context) when called by a declared subclass.
    /// # Safety
    /// Same constructor Context and the original subclass source through return.
    pub unsafe fn new_context_with_class(context: Option<Arc<dyn ViewContext>>, class_name: &[u16],
        ids: &ConstructorResources, application_class: Option<Arc<ApplicationClass>>)
        -> Result<Arc<Self>, CallbackFailure> {
        let resources = context.as_ref().map(|context| context.view_resources()).transpose()?
            .flatten();
        let view = Arc::new_cyclic(|self_reference| Self { storage: std::mem::ManuallyDrop::new(ViewData { self_reference: self_reference.clone(),
            identity_hash:std::sync::atomic::AtomicI32::new(0),
            object_token: native_handler_runtime::ObjectToken::new(),
            application_class,
            context, class_name: class_name.to_vec(),
            allocation: Mutex::new(None),
            physical_pins: Mutex::new(physical::PhysicalPins::default()),
            initial_drawable_state: Mutex::new(None),
            fields: Mutex::new(Fields { resources, detached_owner: std::thread::current().id(),
                view_flags: 0x0800_0000 | 0x1000_0000 | 0x10,
                private_flags: 0,
                sending_hover_accessibility_events: false,
                private_flags2: (2 << 2) | (1 << 10) | (1 << 13) | (1 << 17),
                private_flags3: 0, private_flags4: 0x0001_0000, traversal_tracing: None,
                touch_slop: 0, ambiguous_gesture_multiplier: 0.0, over_scroll_mode: 0,
                user_padding_start: 0, user_padding_end: 0, system_ui_visibility: 0,
                on_apply_window_insets_listener: None,
                window_insets_animation_callback: None,
                id: -1, content_description: None, tooltip: None, pointer_icon_type: None,
                state_description: None, accessibility_pane_title: None,accessibility_delegate:None,tag:None,keyed_tags:None, transition_name: None, next_focus_ids: [-1; 6],
                accessibility_traversal: [-1; 2], label_for_id: -1,
                explicit_accessibility_data_sensitive: 0, inferred_accessibility_data_sensitive: 0,
                vertical_scrollbar_position: 0, nested_scrolling_parent: None,
                accessibility_view_id: -1, accessibility_id_registered: false,
                accessibility_throttles: None,
                window_attach_count: 0,
                autofill_id: None, autofill_view_id: -1, autofill_hints: None,
                autofill_visibility_handler: None, start_activity_request_who: None,
                unbuffered_input_source: 0, parent: None,
                layout_params: None, unhandled_key_listeners: None,
                system_ui_listener: None, listener_info_initialized: false,
                attach_state_listeners:None,
                gesture_info: gesture_rects::ListenerInfo::default(), floating_tree_observer: None,
                attach_info: None, render_node: None, background_render_node: None, layer_type: 0, layer_paint: None,
                recreate_display_list: false,
                outline_provider: Some(outline_provider::background()),
                source_layout_id: 0, padding: [0; 4], user_padding_left_initial: 0,
                user_padding_right_initial: 0, user_padding_bottom: 0,
                user_padding_left: 0, user_padding_right: 0,
                left_padding_defined: false, right_padding_defined: false,
                minimum_width: 0, minimum_height: 0, handwriting_bounds_offsets: [0.0; 4],
                last_is_opaque: false,
                content_capture_session_cached: false, drawable_state: None,
                background: None, background_resource: 0, scroll_indicator_drawable: None, background_size_changed: false, layout_insets: None,
                background_tint: None, default_focus_highlight: None, foreground_info: None,
                default_focus_highlight_cache: None, default_focus_highlight_enabled: true,
                focus_change_listener: None,
                key_listener: None, click_listener:None,long_click_listener:None,touch_listener:None,
                context_menu_listener: None,
                scroll_cache: None, drawing_cache_background_color: 0, drawing_cache: None,
                unscaled_drawing_cache: None, caching_failed: false,
                state_list_animator: None, scroll: [0; 2], bounds: [0; 4],
                ghost_view: None, overlay: None, current_animation: None, transformation_info: None,
                transient_state_count: 0, property_animator: None, should_fake_focus: false,
                run_queue: None, pending_check_for_long_press: None, long_click_x: f32::NAN, long_click_y: f32::NAN, perform_click:None,unset_pressed_state:None,in_context_button_press:false,ignore_next_up_event:false,has_performed_long_press: false,
                pending_check_for_tap: None,
                measure_cache: None, measured_width: 0, measured_height: 0,
                old_width_measure_spec: i32::MIN, old_height_measure_spec: i32::MIN,
                clip_bounds: None, default_focus_highlight_size_changed: false,
                round_scrollbar_renderer: None, layout_change_listeners: None,
                handwriting_delegator_callback: None, is_handwriting_delegate: false }) }) });
        // This is the original first dereference after mContext/mResources and the flag
        // prefix. A null Context is not exchanged for a process System/Activity context.
        let context = view.context.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let configuration = crate::native_view_configuration::ViewConfiguration::get(
            context.as_ref(), &ids.configuration)?;
        {
            let mut fields = view.fields.lock().unwrap_or_else(|error| error.into_inner());
            fields.touch_slop = configuration.scaled_touch_slop();
            fields.ambiguous_gesture_multiplier = configuration.scaled_ambiguous_gesture_multiplier();
        }
        view.set_over_scroll_mode(1)?;
        {
            let mut fields = view.fields.lock().unwrap_or_else(|error| error.into_inner());
            fields.user_padding_start = i32::MIN;
            fields.user_padding_end = i32::MIN;
        }
        // Bridge keeps only this inward GC edge. Returned/active RenderNode host references
        // independently retain this same View and its actual Context/component lifetime.
        let bridge = Arc::new(ViewAnimationHostBridge { view: Arc::downgrade(&view) });
        let host = crate::native_render_node::AnimationHostReference::new(bridge);
        let node = crate::native_render_node::RenderNode::create(Some(&view.class_name), Some(host))?;
        view.fields.lock().unwrap_or_else(|error| error.into_inner()).render_node = Some(node);
        compatibility::initialize(context.as_ref(), ids.use_default_focus_highlight)?;
        Ok(view)
    }

    /// Original setOverScrollMode range check before its one field write.
    pub fn set_over_scroll_mode(&self, mode: i32) -> Result<(), CallbackFailure> {
        if !(0..=2).contains(&mode) {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &format!("Invalid overscroll mode {mode}").to_utf16_vec())));
        }
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).over_scroll_mode = mode;
        Ok(())
    }


    /// Original detached requestLayout field changes. The real parent/AttachInfo path
    /// cannot be replaced by setting FORCE_LAYOUT and reporting success.
    pub fn request_layout(&self) -> Result<(), CallbackFailure> {
        self.request_layout_with_read(None)
    }
    // Only the same synchronous receiver is forwarded to its requestLayout
    // override. Parent propagation and Root requester acceptance stay below
    // in the original super body and retain their own sources.
    pub(in crate::native_view) fn request_layout_in_read(&self, read: &ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        if !std::ptr::eq(read.view(), self) {
            return Err(construction::unpaired("requestLayout read names another actual View"));
        }
        self.request_layout_with_read(Some(read))
    }
    fn request_layout_with_read(&self, read: Option<&ViewReadLoan<'_>>) -> Result<(), CallbackFailure> {
        if let Some(class) = self.application_class() {
            let view = ViewObject::inherited_view(self);
            let result = unsafe { match read {
                Some(read) => class.request_layout_in_read(&view, read),
                None => class.request_layout(&view),
            }};
            if let Some(result) = result { return result; }
        }
        let allocation=self.allocation.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(allocation)=allocation.and_then(|allocation|allocation.upgrade()) {
            return allocation.request_layout_override(self);
        }
        self.request_layout_super()
    }
    /// The original explicit super.requestLayout. An actual APP override can
    /// suppress the call before trace/flags, without recursively redispatching.
    pub fn request_layout_super(&self)->Result<(),CallbackFailure>{
        self.trace_request_layout()?;
        {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(cache) = fields.measure_cache.as_mut() { cache.clear(); }
        }
        if let Some(attach) = self.attach_info() {
            let first_requester = attach.fields.lock().unwrap_or_else(|e| e.into_inner())
                .view_requesting_layout.is_none();
            if first_requester {
                if let Some(root) = self.get_view_root_impl()? {
                    if root.is_in_layout() && !unsafe {
                        root.request_layout_during_layout(&self.reference()?.as_reference())?
                    } { return Ok(()); }
                }
                let current = self.attach_info().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                current.fields.lock().unwrap_or_else(|e| e.into_inner()).view_requesting_layout = Some(self.self_reference.clone());
            }
        }
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags |= 0x1000 | i32::MIN;
        let parent = self.fields.lock().unwrap_or_else(|e| e.into_inner()).parent.clone();
        if let Some(parent) = parent {
            let parent = parent.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedViewParent))?;
            if !parent.is_layout_requested()? { parent.request_layout()?; }
        }
        if let Some(attach) = self.attach_info() {
            let mut fields = attach.fields.lock().unwrap_or_else(|e| e.into_inner());
            if fields.view_requesting_layout.as_ref().map_or(false, |view| Weak::ptr_eq(view, &self.self_reference)) {
                fields.view_requesting_layout = None;
            }
        }
        Ok(())
    }

    /// Original PFLAG_FORCE_LAYOUT query, not the INVALIDATED or measured-size bits.
    pub fn is_layout_requested(&self) -> bool {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).private_flags & 0x1000 != 0
    }

    /// Original ViewRootImpl.getValidLayoutRequesters clears only FORCE_LAYOUT,
    /// including on ancestors of requesters omitted from the valid result.
    pub fn clear_force_layout_flag(&self) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags &= !0x1000;
    }

    /// Original invalidateOutline: rebuild first, then accessibility notification
    /// and view-property invalidation on this same View.
    /// No temporary Outline or RenderNode setter is fabricated for an unattached View.
    /// # Safety
    /// The Context's actual virtual operations run on this View's synchronous owner.
    pub unsafe fn invalidate_outline(&self) -> Result<(), CallbackFailure> {
        self.rebuild_outline()?;
        self.notify_subtree_accessibility_state_changed()?;
        self.invalidate_view_property(false, false)
    }


    /// Actual superclass drawableStateChanged with the same StateSet array and current
    /// Drawable fields. Every subsequent field read stays after any preceding callback.
    #[inline(always)]
    unsafe fn constructor_drawable_state_changed_in_source<O: ViewObject + ?Sized>(&self, receiver: &O,
        source: Option<&ViewReadLoan<'_>>) -> Result<(), CallbackFailure> {
        self.constructor_drawable_state_changed_in_source_shared(receiver.as_view_object(), source)
    }
    #[inline(never)]
    unsafe fn constructor_drawable_state_changed_in_source_shared(&self, receiver: &dyn ViewObject,
        source: Option<&ViewReadLoan<'_>>) -> Result<(), CallbackFailure> {
        let state = self.drawable_state_in_source(source)?;
        let mut changed = false;
        for slot in 0..4 {
            let drawable = {
                let fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
                match slot {
                    0 => fields.background.clone(),
                    1 => fields.default_focus_highlight.clone(),
                    2 => fields.foreground_info.as_ref().and_then(|foreground| foreground.drawable.clone()),
                    _ => fields.scroll_cache.as_ref().and_then(|cache| cache.scroll_bar()),
                }
            };
            if let Some(drawable) = drawable {
                if construction::with_drawable(&drawable, |drawable| drawable.is_stateful())? {
                    let drawable_changed = construction::with_drawable(&drawable,
                        |drawable| drawable.set_state(state.clone()))?;
                    if slot == 3 && drawable_changed {
                        let cache_on = self.fields.lock().unwrap_or_else(|error| error.into_inner())
                            .scroll_cache.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.is_on();
                        changed |= cache_on;
                    } else { changed |= drawable_changed; }
                }
            }
        }
        let animator = self.fields.lock().unwrap_or_else(|error| error.into_inner())
            .state_list_animator.clone();
        if let Some(animator) = animator {
            let result = animator.set_state(state.as_ref());
            result?;
        }
        if self.fields.lock().unwrap_or_else(|error| error.into_inner()).private_flags3 & 0x2000_0000 == 0 {
            // Original virtual call, after setState/animator and before
            // invalidate. The earlier onAttached jump cannot replace it.
            receiver.jump_drawables_to_current_state(source)?;
        }
        if changed { self.invalidate_detached(true, true)?; }
        Ok(())
    }

    fn invalidate_detached(&self, invalidate_cache: bool, full_invalidate: bool)
        -> Result<(), CallbackFailure> {
        let bounds = {
            let fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            [0, 0, fields.bounds[2].wrapping_sub(fields.bounds[0]),
                fields.bounds[3].wrapping_sub(fields.bounds[1])]
        };
        self.invalidate_detached_rect(bounds, invalidate_cache, full_invalidate)
    }

    fn invalidate_detached_rect(&self, bounds: [i32; 4], invalidate_cache: bool,
        full_invalidate: bool) -> Result<(), CallbackFailure> {
        self.invalidate_detached_rect_super(bounds, invalidate_cache, full_invalidate)?;
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).parent.is_none() {
            if let Some(host) = self.overlay_host() {
                host.invalidate_detached_rect(bounds, invalidate_cache, full_invalidate)?;
            }
        }
        Ok(())
    }

    fn invalidate_detached_rect_super(&self, bounds: [i32; 4], invalidate_cache: bool,
        full_invalidate: bool) -> Result<(), CallbackFailure> {
        let skip_candidate = {
            let fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            if fields.ghost_view.is_some() {
                return Err(construction::unpaired("GhostView.invalidate"));
            }
            fields.view_flags & 0x0c != 0 && fields.current_animation.is_none()
        };
        if skip_candidate {
            let transitioning = match self.parent()? {
                Some(parent) => parent.inherited_group()
                    .map_or(false, |group| group.is_view_transitioning(self)),
                None => false,
            };
            if !transitioning { return Ok(()); }
        }
        let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
        fields.private_flags4 &= !0xc0;
        fields.content_capture_session_cached = false;
        let final_alpha = fields.transformation_info.as_ref()
            .map_or(1.0, |info| info.alpha * info.transition_alpha);
        let opaque = fields.private_flags & 0x0180_0000 == 0x0180_0000 && final_alpha >= 1.0;
        if fields.private_flags & 0x30 == 0x30
            || (invalidate_cache && fields.private_flags & 0x8000 != 0)
            || fields.private_flags & i32::MIN == 0
            || (full_invalidate && opaque != fields.last_is_opaque) {
            if full_invalidate {
                fields.last_is_opaque = opaque;
                fields.private_flags &= !0x20;
            }
            fields.private_flags |= 0x0020_0000;
            if invalidate_cache { fields.private_flags |= i32::MIN; fields.private_flags &= !0x8000; }
            let attach = fields.attach_info.clone();
            let parent = fields.parent.clone();
            drop(fields);
            if let (Some(parent), Some(attach)) = (parent, attach) {
                if bounds[0] < bounds[2] && bounds[1] < bounds[3] {
                    let damage = attach.fields.lock().unwrap_or_else(|e| e.into_inner()).tmp_inval_rect.clone();
                    *damage.lock().unwrap_or_else(|e| e.into_inner()) = crate::native_rect::Rect {
                        left: bounds[0], top: bounds[1], right: bounds[2], bottom: bounds[3] };
                    let parent = parent.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedViewParent))?;
                    self.with_physical_receiver(|child| parent.invalidate_child(child, &damage))?;
                }
            }
            // Original mBackground read follows the parent callback and may be
            // changed by reentrant code in that same synchronous callback.
            let background = self.background();
            if let Some(background) = background {
                let projected = unsafe {
                    construction::with_drawable(&background, |drawable| drawable.is_projected())
                }?;
                if projected {
                    // Original getProjectionReceiver starts AFTER isProjected returns,
                    // walks current parents, and selects the first View with a background.
                    let mut parent = self.parent()?;
                    while let Some(current) = parent {
                        let Some(receiver) = current.field_view() else { break; };
                        if receiver.background().is_some() {
                            receiver.damage_in_parent()?;
                            break;
                        }
                        parent = receiver.parent()?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Same original package-private flags, read by parent hardware invalidation.
    pub fn draw_animation_flag(&self) -> bool {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).private_flags & 0x40 != 0
    }

    /// Same original getSystemUiVisibility field read used by FallbackHome's listener.
    pub fn system_ui_visibility(&self) -> i32 {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).system_ui_visibility
    }
    /// Original getWindowSystemUiVisibility reads this View's actual AttachInfo.
    /// A detached View has no window-level flags, independently of its own View flags.
    pub fn window_system_ui_visibility(&self) -> i32 {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).attach_info
            .as_ref().map_or(0, |info| info.system_ui_visibility
                .load(std::sync::atomic::Ordering::Relaxed))
    }

    /// Original package-private mAttachInfo read by the real Root detach path.
    /// This retains that same shared AttachInfo, not a copied readiness flag.
    pub fn attach_info(&self) -> Option<Arc<AttachInfo>> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).attach_info.clone()
    }

    /// Original getKeyDispatcherState returns this SAME AttachInfo's state,
    /// or null when detached. A returned State is not reset or reconstructed.
    pub fn key_dispatcher_state(&self) -> Option<Arc<crate::native_key_event::DispatcherState>> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .attach_info.as_ref().map(|info| info.key_dispatch_state.clone())
    }

    /// Original View.getViewRootImpl: only an absent AttachInfo yields null.
    /// No Root allocation, owner lookup or attach operation is performed here.
    pub fn view_root(&self) -> Result<Option<crate::native_view_root_impl::ViewRootReference>, CallbackFailure> {
        let (present, root) = {
            let fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            (fields.attach_info.is_some(), fields.attach_info.as_ref().and_then(|info| info.view_root.rooted()))
        };
        if !present { return Ok(None); }
        // Pure sameRoot promotion occurred in the actual AttachInfo loan,
        // before detach may clear the slot and retire WMG's external root.
        root.ok_or_else(|| construction::unpaired("retired actual View.mAttachInfo.mViewRootImpl"))?
            .into_owned().map(Some)
    }

    /// Original View.getWindowToken reads the actual AttachInfo, not H's Record token.
    pub fn get_window_token(&self) -> Result<Option<binder::SpIBinder>, CallbackFailure> {
        Ok(self.window_token())
    }
    /// Same nonvirtual AttachInfo field read for the original Root Host. This
    /// infallible typed projection performs no Context or APP virtual callback.
    pub fn window_token(&self) -> Option<binder::SpIBinder> {
        self.fields.lock().unwrap_or_else(|error| error.into_inner())
            .attach_info.as_ref().map(|info| info.window_token.clone())
    }

    /// Original nonvirtual getViewRootImpl, with the same detached-null/expired distinction.
    pub fn get_view_root_impl(&self)
        -> Result<Option<crate::native_view_root_impl::ViewRootReference>, CallbackFailure> {
        self.view_root()
    }

    /// Original isAttachedToWindow is precisely this same mAttachInfo null test.
    pub fn is_attached_to_window(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).attach_info.is_some()
    }

    pub(crate) fn window_attach_count(&self) -> i32 {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).window_attach_count
    }

    /// Original deferred request only sets mShouldFakeFocus. It does not synthesize
    /// attachment, a focus event or a ViewRoot when the View is still detached.
    pub fn fake_focus_after_attaching_to_window(&self) {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).should_fake_focus = true;
    }

    /// Original getAlpha reads the lazily allocated TransformationInfo.
    pub fn alpha(&self) -> f32 {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).transformation_info
            .as_ref().map_or(1.0, |info| info.alpha)
    }

    pub(crate) fn transition_alpha(&self) -> f32 {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .transformation_info.as_ref().map_or(1.0, |info| info.transition_alpha)
    }

    /// # Safety
    /// The original View/RenderNode are live on the hierarchy owner.
    pub(crate) unsafe fn set_transition_alpha(&self, alpha: f32) -> Result<(), CallbackFailure> {
        self.ensure_transformation_info();
        if self.transition_alpha() == alpha { return Ok(()); }
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.transformation_info.as_mut().expect("original ensureTransformationInfo").transition_alpha = alpha;
            fields.private_flags &= !0x40000;
        }
        self.invalidate_view_property(true, false)?;
        unsafe { self.write_render_node_alpha() }
    }

    pub(crate) fn set_transition_visibility(&self, visibility: i32) {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.view_flags = (fields.view_flags & !0x0c) | visibility;
    }

    pub(crate) fn transition_clip_bounds(&self) -> Option<crate::native_rect::Rect> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clip_bounds
    }

    fn ensure_transformation_info(&self) {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).transformation_info
            .get_or_insert_with(|| TransformationInfo { alpha: 1.0, transition_alpha: 1.0,
                matrix: Arc::new(Mutex::new(crate::native_graphics_matrix_client::Matrix::new())),inverse_matrix:None });
    }

    /// Original getMatrix updates and returns this View's same TransformationInfo Matrix.
    /// No temporary RenderNode/identity replacement is returned.
    /// # Safety
    /// Use this same View/node on its original serialized hierarchy owner.
    pub(in crate::native_view) unsafe fn get_matrix(&self)
        -> Result<Arc<Mutex<crate::native_graphics_matrix_client::Matrix>>, CallbackFailure> {
        self.ensure_transformation_info();
        let (matrix, node) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.transformation_info.as_ref().expect("original ensureTransformationInfo").matrix.clone(),
                fields.render_node.clone())
        };
        let node = node.ok_or_else(|| construction::unpaired("View constructor RenderNode"))?;
        node.get_matrix(&mut matrix.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        Ok(matrix)
    }

    pub(in crate::native_view) unsafe fn get_inverse_matrix(&self)
        ->Result<Arc<Mutex<crate::native_graphics_matrix_client::Matrix>>,CallbackFailure> {
        self.ensure_transformation_info();
        let (matrix,node)={
            let mut fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let matrix=fields.transformation_info.as_mut().expect("same transformation info").inverse_matrix
                .get_or_insert_with(||Arc::new(Mutex::new(crate::native_graphics_matrix_client::Matrix::new()))).clone();
            (matrix,fields.render_node.clone())
        };
        let node=node.ok_or_else(||construction::unpaired("View constructor RenderNode"))?;
        node.get_inverse_matrix(&mut matrix.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        Ok(matrix)
    }
    /// Original View.getHitRect in parent coordinates. A transformed attached View needs the
    /// matrix-mapped rectangle, which is not paired here.
    /// # Safety
    /// Same serialized View owner through the RenderNode matrix read.
    pub unsafe fn hit_rect(&self) -> Result<[i32; 4], CallbackFailure> {
        if self.is_attached_to_window() && !self.has_identity_matrix()? {
            return Err(construction::unpaired("View.getHitRect transformed matrix mapRect"));
        }
        Ok(self.bounds())
    }
    pub(in crate::native_view) unsafe fn has_identity_matrix(&self)->Result<bool,CallbackFailure>{
        let node=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).render_node.clone()
            .ok_or_else(||construction::unpaired("View constructor RenderNode"))?;
        Ok(node.has_identity_matrix())
    }

    unsafe fn set_alpha_internal(&self, alpha: f32) -> Result<(), CallbackFailure> {
        let old = {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            let info = fields.transformation_info.as_mut()
                .expect("original ensureTransformationInfo precedes alpha assignment");
            let old = info.alpha;
            info.alpha = alpha;
            old
        };
        if (alpha == 0.0) ^ (old == 0.0) {
            // Original AccessibilityManager query is evaluated even when detached.
            let context = self.context.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if context.accessibility_enabled()? {
                let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
                if fields.attach_info.is_some() && fields.private_flags2 & 0x0800_0000 == 0 {
                    fields.private_flags2 |= 0x0800_0000;
                    let has_parent = fields.parent.is_some();
                    drop(fields);
                    if has_parent {
                        return Err(construction::unpaired("attached Accessibility subtree notification"));
                    }
                }
            }
        }
        Ok(())
    }

    /// Original setAlpha including the concrete subclass's onSetAlpha dispatch.
    /// # Safety
    /// Invoke on this View's serialized owner with its full allocation/image rooted.
    pub unsafe fn set_alpha(self: &Arc<Self>, alpha: f32) -> Result<(), CallbackFailure> {
        self.ensure_transformation_info();
        if self.alpha() != alpha {
            self.set_alpha_internal(alpha)?;
            let allocation = self.original_allocation_for_rtl()?;
            if allocation.on_set_alpha((alpha * 255.0) as i32)? {
                self.fields.lock().unwrap_or_else(|error| error.into_inner()).private_flags |= 0x40000;
                self.invalidate_parent_caches()?;
                self.invalidate_detached(true, true)?;
            } else {
                self.fields.lock().unwrap_or_else(|error| error.into_inner()).private_flags &= !0x40000;
                self.invalidate_view_property(true, false)?;
                self.write_render_node_alpha()?;
            }
        }
        Ok(())
    }

    unsafe fn set_alpha_no_invalidation(self: &Arc<Self>, alpha: f32)
        -> Result<bool, CallbackFailure> {
        self.ensure_transformation_info();
        if self.alpha() != alpha {
            self.set_alpha_internal(alpha)?;
            let allocation = self.original_allocation_for_rtl()?;
            if allocation.on_set_alpha((alpha * 255.0) as i32)? {
                self.fields.lock().unwrap_or_else(|error| error.into_inner()).private_flags |= 0x40000;
                return Ok(true);
            }
            self.fields.lock().unwrap_or_else(|error| error.into_inner()).private_flags &= !0x40000;
            self.write_render_node_alpha()?;
        }
        Ok(false)
    }

    unsafe fn write_render_node_alpha(&self) -> Result<(), CallbackFailure> {
        let fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
        let final_alpha = fields.transformation_info.as_ref()
            .map_or(1.0, |info| info.alpha * info.transition_alpha);
        fields.render_node.as_ref().ok_or_else(||
            construction::unpaired("View constructor RenderNode"))?.set_alpha(final_alpha);
        Ok(())
    }

    fn invalidate_parent_caches(&self) -> Result<(), CallbackFailure> {
        if let Some(parent) = self.parent()? {
            if let Some(group) = parent.inherited_group() {
                group.view().fields.lock().unwrap_or_else(|error| error.into_inner())
                    .private_flags |= i32::MIN;
            }
        } else if let Some(host) = self.overlay_host() {
            host.invalidate_parent_caches()?;
        }
        Ok(())
    }

    /// Original base View transient-state flag; ViewGroup's virtual query adds its
    /// live child count without copying this superclass state.
    pub fn has_transient_state(&self) -> bool {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).private_flags2 & i32::MIN != 0
    }

    /// Reads this original View's requested unbuffered input-source classes.
    pub fn unbuffered_input_source(&self) -> i32 {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .unbuffered_input_source
    }

    /// Original requestUnbufferedDispatch(int): commit before notifying the live parent.
    pub fn request_unbuffered_dispatch_source(&self, source: i32) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.unbuffered_input_source == source { return Ok(()); }
            fields.unbuffered_input_source = source;
        }
        if let Some(parent) = self.parent()? {
            parent.on_descendant_unbuffered_requested()?;
        }
        Ok(())
    }

    /// Original MotionEvent overload: an attached DOWN/MOVE touch may request
    /// immediate consumption on this same AttachInfo/Root.
    pub fn request_unbuffered_dispatch_event(&self, event: &crate::native_motion_event::MotionEvent) {
        let action = event.action();
        let attach = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .attach_info.clone();
        if let Some(attach) = attach.filter(|_| matches!(action, 0 | 2)) {
            if event.is_touch_event() {
                attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .unbuffered_dispatch_requested = true;
            }
        }
    }

    /// Original forceHasOverlappingRendering stores the override in this same
    /// View's mPrivateFlags3, without asking a renderer or altering alpha now.
    pub fn force_has_overlapping_rendering(&self, has_overlapping_rendering: bool) {
        let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
        fields.private_flags3 |= 0x0100_0000;
        if has_overlapping_rendering { fields.private_flags3 |= 0x0080_0000; }
        else { fields.private_flags3 &= !0x0080_0000; }
    }

    /// Original pure mPrivateFlags3 query, before TextView's automatic YES assignment.
    pub fn important_for_autofill(&self) -> i32 {
        (self.fields.lock().unwrap_or_else(|error| error.into_inner()).private_flags3
            & 0x0078_0000) >> 19
    }

    /// Original same-field mask/shift; no Autofill service is queried by this setter.
    pub fn set_important_for_autofill(&self, mode: i32) {
        let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
        fields.private_flags3 = (fields.private_flags3 & !0x0078_0000)
            | ((mode << 19) & 0x0078_0000);
    }

    /// Original pure low mPrivateFlags4 bits; ContentCapture state remains separate.
    pub fn important_for_content_capture(&self) -> i32 {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).private_flags4 & 0x0f
    }

    /// Original same-field mask, with no synthetic session or subtree state.
    pub fn set_important_for_content_capture(&self, mode: i32) {
        let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
        fields.private_flags4 = (fields.private_flags4 & !0x0f) | (mode & 0x0f);
    }

    /// Reads the same inherited private flag used by TextView's constructor.
    pub fn important_for_accessibility(&self) -> i32 {
        (self.fields.lock().unwrap_or_else(|error| error.into_inner()).private_flags2
            & 0x0070_0000) >> 20
    }

    // Original includeForAccessibility(false), used for state notifications.
    // Node-tree privacy/tool filtering belongs only to the distinct true entry.
    // No View/AttachInfo storage loan spans a parent read or notification.
    fn include_for_accessibility_events(&self) -> Result<bool, CallbackFailure> {
        self.include_for_accessibility(false)
    }

    fn include_for_accessibility(&self, for_node_tree: bool) -> Result<bool, CallbackFailure> {
        let Some(info) = self.attach_info() else { return Ok(false); };
        let flags = info.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .accessibility_fetch_flags;
        if for_node_tree && flags & 0x200 == 0 && self.is_accessibility_data_sensitive() {
            return Ok(false);
        }
        if flags & 0x80 != 0 { return Ok(true); }
        self.is_important_for_accessibility()
    }

    fn is_important_for_accessibility(&self) -> Result<bool, CallbackFailure> {
        let mode = self.important_for_accessibility();
        if mode == 2 || mode == 4 { return Ok(false); }
        let mut parent = self.parent()?;
        while let Some(view) = parent.as_ref().and_then(|parent| parent.field_view()) {
            if view.important_for_accessibility() == 4 { return Ok(false); }
            parent = view.parent()?;
        }
        if mode == 1 { return Ok(true); }
        // All current native ViewObject implementations inherit these same
        // clickable/long-clickable fields; isFocusable is final in View.java.
        if self.is_clickable() || self.is_long_clickable()
            || self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .view_flags & 1 != 0 { return Ok(true); }
        let listeners = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            // Original getListenerInfo() occurs only after actionable is false.
            // The other interaction-listener setters/TouchDelegate have no
            // selected native producer; do not substitute unrelated listeners.
            fields.listener_info_initialized = true;
            fields.key_listener.is_some() || fields.touch_listener.is_some()
        };
        if listeners { return Ok(true); }
        if self.accessibility_delegate().is_some_and(|delegate| delegate.requires_provider_dispatch()) {
            // This is the original virtual provider call point, before live
            // region/pane. A foreign delegate has no paired provider slot yet;
            // neither an attached View nor delegate presence proves null.
            return Err(construction::unpaired("AccessibilityDelegate.getAccessibilityNodeProvider"));
        }
        // Original base getAccessibilityNodeProvider() is null. The remaining
        // operands are read at their original points, not a pre-callback copy.
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .private_flags2 & 0x0180_0000 != 0 { return Ok(true); }
        Ok(self.is_accessibility_pane())
    }

    /// Original importance update: old inclusion precedes the mode commit;
    /// new inclusion then selects subtree versus local state notification.
    /// # Safety
    /// Same View/Context owner through the real AccessibilityManager call.
    pub unsafe fn set_important_for_accessibility(&self, mode: i32)
        -> Result<(), CallbackFailure> {
        let old_mode = self.important_for_accessibility();
        if mode == old_mode { return Ok(()); }
        if mode == 2 || mode == 4 {
            let focused = self.fields.lock().unwrap_or_else(|error| error.into_inner())
                .private_flags2 & 0x0400_0000 != 0;
            let identity = self as *const Self as usize;
            // Original isAccessibilityFocusedViewOrHost: the View's own flag
            // short-circuits the actual same-Root host query.
            let is_host = focused || self.view_root()?.map_or(false, |root|
                root.is_accessibility_focused_host(identity));
            if is_host {
                self.clear_accessibility_focus()?;
            } else if mode == 4 {
                // Original findAccessibilityFocusHost re-reads getViewRootImpl
                // for descendants. The Root facet keeps that captured host
                // local through its parent walk, clear and failure release.
                if let Some(root) = self.view_root()? {
                    let result = root.clear_accessibility_focus_host_in_descendants(identity);
                    result?;
                }
            }
        }
        let may_skip = old_mode == 0 || mode == 0;
        let old_include = may_skip && self.include_for_accessibility_events()?;
        {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            fields.private_flags2 = (fields.private_flags2 & !0x0070_0000)
                | ((mode << 20) & 0x0070_0000);
        }
        if !may_skip || old_include != self.include_for_accessibility_events()? {
            self.notify_subtree_accessibility_state_changed()
        } else { self.notify_accessibility_state_changed(0) }
    }

    /// Original transient-state reference count, live virtual before/after
    /// queries and conditional parent propagation on this same allocation.
    pub fn set_has_transient_state(self: &Arc<Self>, has_state: bool) -> Result<(), CallbackFailure> {
        let old = self.reference()?.allocation()?.has_transient_state();
        let propagate = {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            fields.transient_state_count = if has_state { fields.transient_state_count.wrapping_add(1) }
                else { fields.transient_state_count.wrapping_sub(1) };
            if fields.transient_state_count < 0 {
                fields.transient_state_count = 0;
                drop(fields);
                crate::native_log_output::error(crate::native_log_output::MAIN, "View",
                    "hasTransientState decremented below 0: unmatched pair of setHasTransientState calls");
                false
            } else if (has_state && fields.transient_state_count == 1)
                || (!has_state && fields.transient_state_count == 0) {
                fields.private_flags2 = (fields.private_flags2 & !i32::MIN)
                    | if has_state { i32::MIN } else { 0 };
                true
            } else { false }
        };
        if propagate {
            let new = self.reference()?.allocation()?.has_transient_state();
            if let Some(parent) = self.parent()? {
                if new != old {
                    self.with_physical_receiver(|view| parent.child_has_transient_state_changed(view, new))?;
                }
            }
        }
        Ok(())
    }

    /// Original cached ViewPropertyAnimator; escaped references retain the complete
    /// same View/Context/image while this member's back-edge remains weak.
    pub fn animate(self: &Arc<Self>) -> Result<ViewPropertyAnimatorReference, CallbackFailure> {
        let existing = self.fields.lock().unwrap_or_else(|error| error.into_inner())
            .property_animator.clone();
        let animator = match existing {
            Some(animator) => animator,
            None => {
                self.ensure_transformation_info();
                let animator = property_animator::ViewPropertyAnimator::new(self);
                self.fields.lock().unwrap_or_else(|error| error.into_inner()).property_animator = Some(animator.clone());
                animator
            }
        };
        Ok(ViewPropertyAnimatorReference::new(animator, self.reference()?))
    }

    fn remove_animation_starter(&self, animator: &Arc<property_animator::ViewPropertyAnimator>, read: &ViewReadLoan<'_>)
        -> Result<(), CallbackFailure> {
        read.remove_queued_action(animator.starter_action().as_ref()).map(|_| ())
    }

    /// Original View.postOnAnimation on its actual attached Choreographer or
    /// detached HandlerActionQueue; no Handler-immediate replacement.
    unsafe fn post_animation_action(&self, action: Arc<dyn QueuedViewAction>, delay: i64, source:&Reference, read: &ViewReadLoan<'_>)
        -> Result<(),CallbackFailure> {
        if let Some(info)=self.attach_info(){
            let root=info.view_root.rooted().ok_or_else(||
                construction::unpaired("attached View lost original Root"))?.into_owned()?;
            let outward=action.snapshot_root()?;
            let callback=action.choreographer_callback().ok_or_else(||
                construction::unpaired("original View Runnable Choreographer facet"))?;
            let source = native_application_abi::SharedReference::from_owned(source.clone());
            let source = native_application_abi::SourceLease::Rust(Arc::new((action.clone(), outward, root.clone(), source)));
            root.choreographer().post_delayed_callback_with_source(1, callback, delay, &source)
        }else{
            self.queue_in_read(read)?.post_delayed(Some(action), delay)
        }
    }

    fn post_animation_starter(&self, animator: &Arc<property_animator::ViewPropertyAnimator>, read: &ViewReadLoan<'_>)
        -> Result<(), CallbackFailure> {
        if let Some(info) = self.attach_info() {
            let root = info.view_root.rooted().ok_or_else(||
                construction::unpaired("attached View lost original Root"))?.into_owned()?;
            let source = Arc::new((root.clone(), read.rooted()?));
            root.choreographer().post_callback_with_source(1, animator.starter_callback(),
                &native_application_abi::SourceLease::Rust(source))?;
        } else {
            unsafe { self.queue_in_read(read)? }.post_delayed(Some(animator.starter_action()), 0)?;
        }
        Ok(())
    }

    unsafe fn queue_in_read(&self, read: &ViewReadLoan<'_>)
        -> Result<HandlerActionQueueRead, CallbackFailure> {
        if !std::ptr::eq(read.view(), self) { return Err(construction::unpaired("queue read names another View")); }
        self.detached_run_queue()
    }

    fn detached_run_queue(&self) -> Result<HandlerActionQueueRead, CallbackFailure> {
        // The View field owns its detached queue; the queue owns its actions.
        let queue = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .run_queue.get_or_insert_with(HandlerActionQueue::new).clone();
        Ok(queue.rooted()?.read())
    }

    fn post_action(&self, action: Option<Arc<dyn QueuedViewAction>>, delay: i64)
        -> Result<bool, CallbackFailure>
    {
        if let Some(info) = self.attach_info() {
            let root = info.view_root.rooted()
                .ok_or_else(|| construction::unpaired("attached View lost original Root"))?.into_owned()?;
            unsafe { HandlerActionQueue::post_on_handler(&root.handler()?, action, delay) }
        } else {
            self.detached_run_queue()?.post_delayed(action, delay)?;
            Ok(true)
        }
    }

    // Attach's original normal-only mRunQueue=null. Reentrant execute may have
    // replaced the field; take the LIVE value at this actual assignment point.
    fn clear_run_queue(&self) -> Result<(), CallbackFailure> {
        let previous = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).run_queue.take();
        drop(previous);
        Ok(())
    }

    /// Original staging property of this View's constructor-created RenderNode.
    /// # Safety
    /// Same serialized View owner, or the original ViewCapture's finite SA
    /// getter path with its previously admitted complete source. This calls
    /// the unchanged mature HWUI getter, not an APP borrow or MAIN snapshot;
    /// retaining a bare View alone still grants no general worker access.
    pub unsafe fn elevation(&self) -> Result<f32, CallbackFailure> {
        let fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
        Ok(fields.render_node.as_ref().ok_or_else(||
            construction::unpaired("View constructor RenderNode"))?.get_elevation())
    }
    /// Original View.getZ reads elevation before translationZ from this same RenderNode.
    /// # Safety
    /// Same original main staging owner; the actual View/image/node is retained.
    pub unsafe fn z(&self) -> Result<f32, CallbackFailure> {
        let elevation = self.elevation()?;
        let translation = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .render_node.as_ref().ok_or_else(|| construction::unpaired("View constructor RenderNode"))?
            .get_translation_z();
        Ok(elevation + translation)
    }

    /// Original setElevation sequence. The two invalidations surround the actual
    /// node write; detached construction does not ask for a synthetic display list.
    /// # Safety
    /// Invoke on this View's original serialized staging/Context owner.
    pub unsafe fn set_elevation(&self, elevation: f32) -> Result<(), CallbackFailure> {
        if elevation != self.elevation()? {
            let elevation = sanitize_elevation(elevation)?;
            self.invalidate_view_property(true, false)?;
            {
                let fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
                fields.render_node.as_ref().ok_or_else(||
                    construction::unpaired("View constructor RenderNode"))?.set_elevation(elevation);
            }
            self.invalidate_view_property(false, true)?;
            self.invalidate_parent_if_quick_rejected()?;
        }
        Ok(())
    }

    /// Actual RenderNode clip staging value, not a second View flag.
    /// # Safety
    /// Read on the same serialized View owner.
    pub unsafe fn clip_to_outline(&self) -> Result<bool, CallbackFailure> {
        let fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
        Ok(fields.render_node.as_ref().ok_or_else(||
            construction::unpaired("View constructor RenderNode"))?.get_clip_to_outline())
    }

    /// Original unconditional damageInParent precedes the equal-value guard.
    /// # Safety
    /// This View and its node stay on their original serialized owner.
    pub unsafe fn set_clip_to_outline(&self, clip: bool) -> Result<(), CallbackFailure> {
        self.damage_in_parent()?;
        if self.clip_to_outline()? != clip {
            let fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            fields.render_node.as_ref().ok_or_else(||
                construction::unpaired("View constructor RenderNode"))?.set_clip_to_outline(clip);
        }
        Ok(())
    }

    fn invalidate_view_property(&self, invalidate_parent: bool, force_redraw: bool)
        -> Result<(), CallbackFailure> {
        // Preserve original short-circuit reads: the RenderNode is not queried
        // for a software or detached View.
        if self.is_hardware_accelerated() {
            let node = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.render_node.clone()
            };
            // SAFETY: This property mutation is serialized on the same View's
            // original UI/staging owner; the actual RenderNode lease stays live.
            if unsafe { node.ok_or_else(native_throwable_sdk::null_pointer_failure)?.has_display_list() }
                && self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .private_flags & 0x40 == 0 {
                return self.damage_in_parent();
            }
        }
        if invalidate_parent { self.invalidate_parent_caches()?; }
        if force_redraw {
            self.fields.lock().unwrap_or_else(|error| error.into_inner()).private_flags |= 0x20;
        }
        self.invalidate_detached(false, true)
    }

    /// Original AttachInfo hardware flag, independent of any current Canvas.
    pub fn is_hardware_accelerated(&self) -> bool {
        self.attach_info().map_or(false, |info| info.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).hardware_accelerated)
    }

    /// Pin this same physical allocation, Context and release code for a synchronous
    /// native operation and its escaped failure, without issuing a complete field graph.
    /// This does not grant an independent field source: callbacks or retained values
    /// still acquire their original source at the actual outward acceptance boundary.
    pub fn with_physical_receiver<T>(&self,
        operation: impl FnOnce(&View) -> Result<T, CallbackFailure>) -> Result<T, CallbackFailure> {
        let _pin = physical::PhysicalViewLease::new(ViewBinding::from_view(self.inherited_view())?)?;
        operation(self)
    }

    fn damage_in_parent(&self) -> Result<(), CallbackFailure> {
        let parent = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.attach_info.is_none() { return Ok(()); }
            fields.parent.clone()
        };
        if let Some(parent) = parent {
            let parent = parent.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedViewParent))?;
            self.with_physical_receiver(|view| parent.on_descendant_invalidated(view, view))?;
        } else if let Some(host) = self.overlay_host() {
            host.damage_in_parent()?;
        }
        Ok(())
    }

    /// Original View root-namespace bit, used by PhoneWindow.installDecor.
    pub fn set_is_root_namespace(&self, root: bool) {
        let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
        if root { fields.private_flags |= 0x8; }
        else { fields.private_flags &= !0x8; }
    }

    /// Original boundary for focus searches in an independently rooted hierarchy.
    pub fn is_root_namespace(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags & 0x8 != 0
    }

    /// Original getFitsSystemWindows on this same View.
    pub fn fits_system_windows(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view_flags & 2 != 0
    }

    /// Original framework-optional fits-system-windows flag; no layout pass runs here.
    pub fn make_framework_optional_fits_system_windows(&self) {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).private_flags4 |= 0x100;
    }

    /// The original same background reference, not a new Drawable or value snapshot.
    pub fn background(&self) -> Option<DrawableReference> {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).background.clone()
    }
    /// Original View flag predicate; no Canvas or ScrollabilityCache state.
    pub fn is_horizontal_fading_edge_enabled(&self) -> bool {
        self.fading_edge_enabled(true)
    }

    /// Original View.getContext field, without replacing the nullable constructor input.
    pub fn context(&self) -> Option<&Arc<dyn ViewContext>> { self.context.as_ref() }
    /// Original getApplicationWindowToken: a nullable panel-parent token precedes
    /// this AttachInfo's actual IWindow token; an unattached View returns null.
    pub fn application_window_token(&self) -> Option<binder::SpIBinder> {
        let attach = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .attach_info.clone()?;
        let parent = attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .panel_parent_window_token.clone();
        Some(parent.unwrap_or_else(|| attach.window_token.clone()))
    }

    fn perform_collect_view_attributes(&self, attach: &AttachInfo, visibility: i32) {
        if visibility & 0x0c != 0 { return; }
        let (keep_screen_on, visibility, listener) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.view_flags & 0x0400_0000 != 0, fields.system_ui_visibility,
                fields.system_ui_listener.is_some())
        };
        if keep_screen_on {
            attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).keep_screen_on = true;
        }
        attach.system_ui_visibility.fetch_or(visibility, std::sync::atomic::Ordering::Relaxed);
        if listener {
            attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .has_system_ui_listeners = true;
        }
    }

    /// Original View.getHandler: detached is null; an attached getter returns
    /// the same inner ViewRootHandler with its complete enclosing Root lease.
    /// The short field guard never spans promotion or final reference release.
    pub fn handler(&self) -> Result<Option<native_handler_runtime::Handler>, CallbackFailure> {
        self.view_root()?.map(|root| root.handler()).transpose()
    }

    /// Original detached-null or attached same Root.getWindowInsets(false).
    /// # Safety
    /// This View, its actual Root/Context and APP image are live on their main
    /// owner through the synchronous resource and insets operations.
    pub unsafe fn get_root_window_insets(&self)
        -> Result<Option<Arc<crate::native_window_insets::WindowInsets>>, CallbackFailure> {
        self.view_root()?.map(|root| root.get_window_insets(false)).transpose()
    }

    /// Original getRootView first reads the attached root, then walks only View parents.
    pub fn root_view(self: &Arc<Self>) -> Result<ViewReference, CallbackFailure> {
        if let Some(attached) = self.attach_info() {
            let (present, root) = {
                let fields = attached.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (fields.root_view.is_some(), fields.root_view.as_ref().and_then(ViewWeakBinding::binding))
            };
            if present {
                let root = root.ok_or_else(|| construction::unpaired("actual AttachInfo root View retired"))?;
                return root.rooted();
            }
        }
        let mut view = self.clone();
        while let Some(group) = view.parent()?.and_then(|parent| parent.inherited_group()) {
            view = group.view().clone();
        }
        view.reference()
    }

    /// # Safety
    /// Keep the complete View and original hierarchy owner live through the frame query.
    pub(crate) unsafe fn window_display_frame(&self, visible: bool)
        -> Result<crate::native_rect::Rect, CallbackFailure> {
        if let Some(root) = self.view_root()? {
            return unsafe { root.window_display_frame(visible) };
        }
        // Detached Views have no AttachInfo Display. The original path uses the
        // default display with default adjustments and its application metrics.
        use crate::native_display::MetricsError;
        use crate::native_display_manager_global::{display_metrics, display_query_failure, get_compatible_display};
        let display = get_compatible_display(0, None)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut metrics = crate::native_display_metrics_value::DisplayMetrics::new();
        display_metrics(&display, &mut metrics).map_err(|failure| match failure {
            MetricsError::Query(status) => display_query_failure(status),
            MetricsError::Resources(message) => CallbackFailure::new(std::io::Error::other(message)),
            MetricsError::UnsupportedAdjustments(message) => CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Unsupported, message)),
        })?;
        Ok(crate::native_rect::Rect { left: 0, top: 0, right: metrics.width_pixels, bottom: metrics.height_pixels })
    }

    /// Original getLocationOnScreen: first its actual window-space operation,
    /// then this same live AttachInfo and Root compatibility offset.
    /// # Safety
    /// Complete original View/hierarchy source on its serialized owner.
    pub unsafe fn location_on_screen(self: &Arc<Self>, mut output: Option<&mut [i32]>)
        -> Result<(), CallbackFailure> {
        self.location_in_window(output.as_deref_mut())?;
        if let Some(info) = self.attach_info() {
            let output = output.expect("getLocationInWindow already checked original array");
            let (left, top) = {
                let fields = info.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (fields.window_left, fields.window_top)
            };
            output[0] = output[0].wrapping_add(left);
            output[1] = output[1].wrapping_add(top);
            info.view_root()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .apply_view_location_sandboxing(output)?;
        }
        Ok(())
    }

    /// Original attached View.getBoundsOnScreen(Rect), with unclipped parent transforms.
    /// A detached View leaves the caller's output untouched.
    /// # Safety
    /// This View and its original parent hierarchy stay live on the serialized UI owner.
    pub unsafe fn bounds_on_screen(self: &Arc<Self>) -> Result<Option<[i32; 4]>, CallbackFailure> {
        let Some(info) = self.attach_info() else { return Ok(None); };
        let rect = self.bounds_to_window(false)?;
        self.bounds_window_to_screen(&info, rect).map(Some)
    }

    unsafe fn bounds_window_to_screen(&self, info: &AttachInfo, mut rect: [f32; 4])
        -> Result<[i32; 4], CallbackFailure> {
        let (window_left, window_top) = {
            let fields = info.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.window_left, fields.window_top)
        };
        for (edge, offset) in rect.iter_mut().zip([window_left, window_top, window_left, window_top]) {
            *edge += offset as f32;
        }
        let mut sandbox = [0, 0];
        info.view_root()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .apply_view_location_sandboxing(&mut sandbox)?;
        let [left, top, right, bottom] = rect.map(round_location);
        Ok([left.wrapping_add(sandbox[0]), top.wrapping_add(sandbox[1]),
            right.wrapping_add(sandbox[0]), bottom.wrapping_add(sandbox[1])])
    }

    unsafe fn bounds_to_window(&self, clip_to_parent: bool) -> Result<[f32; 4], CallbackFailure> {
        let [left, top, right, bottom] = self.bounds();
        let mut rect = [0., 0., right.wrapping_sub(left) as f32, bottom.wrapping_sub(top) as f32];
        let offset = |rect: &mut [f32; 4], x: f32, y: f32| {
            rect[0] += x;
            rect[1] += y;
            rect[2] += x;
            rect[3] += y;
        };
        self.map_visible_rect(&mut rect)?;
        offset(&mut rect, left as f32, top as f32);
        let mut parent = self.parent()?;
        while let Some(group) = parent.as_ref().and_then(|parent| parent.inherited_group()) {
            let view = group.view();
            let [scroll_x, scroll_y] = view.scroll();
            offset(&mut rect, scroll_x.wrapping_neg() as f32, scroll_y.wrapping_neg() as f32);
            let [parent_left, parent_top, parent_right, parent_bottom] = view.bounds();
            if clip_to_parent {
                rect[0] = rect[0].max(0.0);
                rect[1] = rect[1].max(0.0);
                rect[2] = rect[2].min(parent_right.wrapping_sub(parent_left) as f32);
                rect[3] = rect[3].min(parent_bottom.wrapping_sub(parent_top) as f32);
            }
            view.map_visible_rect(&mut rect)?;
            offset(&mut rect, parent_left as f32, parent_top as f32);
            parent = view.parent()?;
        }
        if let Some(scroll_y) = parent.and_then(|parent| parent.root_scroll_y()) {
            offset(&mut rect, 0., scroll_y.wrapping_neg() as f32);
        }
        Ok(rect)
    }

    /// Original getLocationInWindow/transformFromViewToWindowSpace.
    /// # Safety
    /// This actual View/root/component is retained on its serialized staging owner.
    pub unsafe fn location_in_window(self: &Arc<Self>, output: Option<&mut [i32]>)
        -> Result<(), CallbackFailure> {
        let output = output.filter(|output| output.len() >= 2).ok_or_else(||
            native_throwable_sdk::illegal_argument_message(Some(
                &"outLocation must be an array of two integers".to_utf16_vec())))?;
        output[0] = 0; output[1] = 0;
        if self.attach_info().is_none() { return Ok(()); }
        let mut point = [[0.0, 0.0]];
        self.map_points(&mut point)?;
        let bounds = self.bounds();
        point[0][0] += bounds[0] as f32; point[0][1] += bounds[1] as f32;
        let mut parent = self.parent()?;
        while let Some(group) = parent.as_ref().and_then(|parent| parent.inherited_group()) {
            let view = group.view();
            let scroll = view.scroll();
            point[0][0] -= scroll[0] as f32; point[0][1] -= scroll[1] as f32;
            view.map_points(&mut point)?;
            let bounds = view.bounds();
            point[0][0] += bounds[0] as f32; point[0][1] += bounds[1] as f32;
            parent = view.parent()?;
        }
        if let Some(scroll) = parent.and_then(|parent| parent.root_scroll_y()) {
            point[0][1] -= scroll as f32;
        }
        output[0] = round_location(point[0][0]); output[1] = round_location(point[0][1]);
        Ok(())
    }

    unsafe fn map_points(&self, points: &mut [[f32; 2]]) -> Result<(), CallbackFailure> {
        let node = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .render_node.clone().ok_or_else(|| construction::unpaired("View constructor RenderNode"))?;
        if !node.has_identity_matrix() { node.map_points_for_view(points); }
        Ok(())
    }
    unsafe fn map_visible_rect(&self, rect: &mut [f32; 4]) -> Result<(), CallbackFailure> {
        let node = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .render_node.clone().ok_or_else(|| construction::unpaired("View constructor RenderNode"))?;
        if !node.has_identity_matrix() { node.map_rect_for_view(rect); }
        Ok(())
    }

    // Original AttachInfo store. AttachInfo owns its Observer and key state;
    // readers pin its actual Root at use. The old value retires outside the lock.
    fn publish_attach_info(&self, value: Option<Arc<AttachInfo>>) -> Result<(), CallbackFailure> {
        let retired = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).attach_info, value);
        drop(retired);
        Ok(())
    }

    /// Original attached-observer return, or lazy floating observer. No observer
    /// is copied from AttachInfo; its class flag changes only on a true new ctor.
    /// # Safety
    /// The same outer Context resources/component and APP image remain live on main.
    pub unsafe fn get_view_tree_observer_super(&self, source: &ViewReference)
        -> Result<crate::native_view_tree_observer::ViewTreeObserverLease, CallbackFailure> {
        if !std::ptr::eq(source.view().as_ref(), self) {
            return Err(construction::unpaired("View.getViewTreeObserver names another actual receiver"));
        }
        self.capture_tree_observer()
    }

    /// One actual attached/floating field read and the Observer's own acceptance.
    /// Called outside View storage locks, with the caller's physical receiver.
    unsafe fn capture_tree_observer(&self)
        -> Result<crate::native_view_tree_observer::ViewTreeObserverLease, CallbackFailure> {
        loop {
            let observer = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.attach_info.as_ref().map(|info| info.tree_observer.clone())
                    .or_else(|| fields.floating_tree_observer.clone())
            };
            if let Some(observer) = observer {
                return crate::native_view_tree_observer::ViewTreeObserver::escaping(observer);
            }
            self.create_floating_tree_observer()?;
        }
    }

    unsafe fn create_floating_tree_observer(&self) -> Result<(), CallbackFailure> {
        let context = self.context.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let observer = crate::native_view_tree_observer::ViewTreeObserver::new(|| context.application_target_sdk())?;
        // The original lazy allocation/store owns this same Observer. No
        // listener capture or field publisher is needed to save the value.
        let retired = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .floating_tree_observer.replace(observer);
        drop(retired);
        Ok(())
    }

    /// Accept the same Observer as the original getter, without expanding this
    /// View's other fields. Internal registration and outward callers use the
    /// same Observer lifetime contract, including later listener mutations.
    /// # Safety
    /// read names this actual View on its original UI owner and keeps the
    /// physical receiver and its code alive through acceptance/RETURN.
    pub unsafe fn observer_in_read(&self, read: &ViewReadLoan<'_>)
        -> Result<crate::native_view_tree_observer::ViewTreeObserverLease, CallbackFailure> {
        if !std::ptr::eq(read.view(), self) {
            return Err(construction::unpaired("observer read names another actual View receiver"));
        }
        self.capture_tree_observer()
    }

    /// Original current parent. An expired non-null Native inward link is not
    /// an original null parent and must not silently allow a second adoption.
    pub fn parent(&self) -> Result<Option<Arc<dyn ViewParent>>, CallbackFailure> {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).parent.clone()
            .map(|parent| parent.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedViewParent)))
            .transpose()
    }

    /// Same original nullable mLayoutParams object, not a size snapshot.
    pub fn layout_params(&self) -> Option<ViewLayoutParamsReference> {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).layout_params.clone()
    }

    /// Original setLayoutParams commit, direction resolution, group notification,
    /// then requestLayout. No object/field guard spans a true owner callback.
    pub fn set_layout_params(&self, params: Option<Arc<dyn LayoutParamsObject>>)
        -> Result<(), CallbackFailure> {
        self.set_original_layout_params(params.map(ViewLayoutParamsReference::Group))
    }

    /// Same original setLayoutParams called by WMG with the exact retained Window
    /// class allocation; it does not copy a ViewGroup width/height object.
    pub fn set_window_layout_params(&self,
        params: &crate::native_window_manager_layout_params::WindowAttributesReference)
        -> Result<(), CallbackFailure> {
        self.set_original_layout_params(Some(ViewLayoutParamsReference::Window(params.clone())))
    }

    fn set_original_layout_params(&self, params: Option<ViewLayoutParamsReference>)
        -> Result<(), CallbackFailure> {
        let params = params.ok_or_else(|| native_throwable_sdk::null_pointer_message(
            Some(&"Layout parameters cannot be null".to_utf16_vec())))?;
        self.replace_layout_params_field(Some(params))?;
        self.resolve_layout_params()?;
        if let Some(parent) = self.parent()? {
            if let Some(group) = parent.inherited_group() {
                group.view().request_layout()?;
            }
        }
        self.request_layout()
    }
    /// Original direct mLayoutParams assignment used by attachViewToParent;
    /// it must NOT acquire setLayoutParams' resolve/parent/requestLayout suffix.
    fn replace_layout_params_field(&self,params:Option<ViewLayoutParamsReference>)->Result<(),CallbackFailure>{
        let old = {
            let mut fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::replace(&mut fields.layout_params,params)
        };
        // The real field owns the parameters. Retire the old declaring payload
        // outside storage, before setLayoutParams' original virtual suffix.
        drop(old);
        Ok(())
    }

    /// Dispatch the original virtual method to this same concrete allocation.
    /// The actual Context/component root is retained by the synchronous caller.
    pub fn resolve_layout_params(&self) -> Result<(), CallbackFailure> {
        self.resolve_layout_params_in_read(None)
    }
    fn resolve_layout_params_in_read(&self, read: Option<&ViewReadLoan<'_>>) -> Result<(), CallbackFailure> {
        let allocation = self.allocation.lock().unwrap_or_else(|error| error.into_inner()).clone();
        match allocation {
            Some(allocation) => {
                let allocation = allocation.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedViewAllocation))?;
                match read {
                    Some(read) => allocation.resolve_layout_params_in_read(read),
                    None => allocation.resolve_layout_params(),
                }
            },
            None if self.class_name == declaration_name!("android.view.View") =>
                self.resolve_layout_params_super(),
            None => Err(CallbackFailure::new(ReleasedViewAllocation)),
        }
    }

    /// Original View superclass body. Read the current nullable parameter
    /// receiver before evaluating getLayoutDirection, outside its field guard.
    pub fn resolve_layout_params_super(&self) -> Result<(), CallbackFailure> {
        if let Some(params) = self.layout_params() {
            params.resolve_layout_direction(self.layout_direction()?);
        }
        Ok(())
    }

    /// Original getLayoutDirection reads ApplicationInfo on every invocation;
    /// target < 17 writes the resolved bit before returning LTR.
    pub fn layout_direction(&self) -> Result<i32, CallbackFailure> {
        let context = self.context.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if context.application_target_sdk()? < 17 {
            self.fields.lock().unwrap_or_else(|error| error.into_inner()).private_flags2 |= 0x20;
            return Ok(0);
        }
        Ok(if self.fields.lock().unwrap_or_else(|error| error.into_inner()).private_flags2 & 0x10 != 0 {
            1
        } else { 0 })
    }

    /// Original raw inherited-direction test, without forcing resolution.
    pub fn is_layout_direction_inherited(&self) -> bool {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).private_flags2 & 0x0c == 0x08
    }
    /// Original getRawLayoutDirection without resolution or Context/target-SDK reads.
    pub fn raw_layout_direction(&self) -> i32 {
        (self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .private_flags2 & 0x0c) >> 2
    }

    /// Original virtual reset sequence. The concrete groups recurse separately
    /// for each property, using its own original raw inheritance predicate.
    pub fn reset_rtl_properties(&self) -> Result<(), CallbackFailure> {
        self.reset_rtl_properties_in_source(None)
    }

    fn reset_rtl_properties_in_source(&self, source: Option<&ViewReference>)
        -> Result<(), CallbackFailure> {
        match source {
            Some(source) => source.with_read(|read| self.reset_rtl_properties_in_read(Some(read.receiver))),
            None => self.reset_rtl_properties_in_read(None),
        }
    }

    // Same five resets on an already selected actual child. This synchronous
    // read never becomes an independent API/queue/member receiver.
    fn reset_rtl_properties_in_read(&self, source: Option<&ViewReadSource>)
        -> Result<(), CallbackFailure> {
        if source.map_or(false, |source| !std::ptr::eq(self, source.receiver.inherited_view().as_ref())) {
            return Err(construction::unpaired("RTL read belongs to another actual child"));
        }
        for property in 0..5 { self.reset_rtl_property(property, source)?; }
        Ok(())
    }

    fn reset_rtl_property(&self, property: u8, source: Option<&ViewReadSource>)
        -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            match property {
                0 => fields.private_flags2 &= !0x30,
                1 => { fields.private_flags2 &= !(0x0200 | 0x1c00); fields.private_flags2 |= 0x0400; }
                2 => { fields.private_flags2 &= !(0x1_0000 | 0xe_0000); fields.private_flags2 |= 0x2_0000; }
                3 => fields.private_flags2 &= !0x2000_0000,
                4 => fields.private_flags2 &= !0x4000_0000,
                _ => unreachable!("original five RTL reset methods"),
            }
        }
        let allocation = self.original_allocation_for_rtl()?;
        if let Some(group) = allocation.inherited_group() {
            let count = group.child_count();
            for index in 0..count {
                let reset = |child: Option<&ViewReadSource>| {
                    let child = child.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let view = child.receiver.inherited_view();
                    let inherited = {
                        let fields = view.fields.lock().unwrap_or_else(|error| error.into_inner());
                        match property {
                            1 => fields.private_flags2 & 0x01c0 == 0,
                            2 => fields.private_flags2 & 0xe000 == 0,
                            _ => fields.private_flags2 & 0x0c == 0x08,
                        }
                    };
                    if inherited { view.reset_rtl_property(property, Some(child))?; }
                    Ok(())
                };
                if let Some(source) = source {
                    // Same actual functional receiver, including a selected
                    // child; keep its slot/prior through synchronous recursion.
                    unsafe { group.with_child_at_loan(index, source, reset)?; }
                } else {
                    // This original internal caller supplied no complete source.
                    // Preserve its independent first child admission, then reuse
                    // that completed root for synchronous deeper RTL reads.
                    group.with_child_at_rooted(index, |_child, source| {
                        match source {
                            Some(source) => source.with_read(|read| reset(Some(read.receiver))),
                            None => reset(None),
                        }
                    })?;
                }
            }
        }
        Ok(())
    }

    /// Original hasOnClickListeners reads the actual nullable ListenerInfo field.
    pub fn has_on_click_listeners(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).click_listener.is_some()
    }
    fn has_unhandled_key_listener(&self) -> bool {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).unhandled_key_listeners
            .as_ref().map_or(false, |listeners| !listeners.is_empty())
    }

    /// Actual null AccessibilityNodeProvider base body. ViewStub/Frame/Linear
    /// have no override; foreign/custom allocations are never substituted here.
    pub fn accessibility_node_provider(&self) -> Option<Reference> { None }

    /// Original invalidate() overload on this same View; no bounds or drawing is invented.
    pub fn invalidate(&self) -> Result<(), CallbackFailure> {
        self.invalidate_detached(true, true)
    }
    /// Original postInvalidate delegates to postInvalidateDelayed(0). A detached
    /// View does not create a Root, Runnable, Handler or pending invalidation.
    pub fn post_invalidate(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.post_invalidate_delayed(0)
    }
    /// Original attach-info snapshot precedes asynchronous Root dispatch.
    pub fn post_invalidate_delayed(self: &Arc<Self>, delay_millis: i64) -> Result<(), CallbackFailure> {
        if let Some(info) = self.attach_info() {
            let root = info.view_root.rooted()
                .ok_or_else(|| construction::unpaired("postInvalidate lost original Root"))?.into_owned()?;
            root.dispatch_invalidate_delayed(&self.reference()?.as_reference(), delay_millis)?;
        }
        Ok(())
    }
    /// Original no-rectangle postInvalidateOnAnimation. A detached View does
    /// not create a callback or Root. An attached admission retains this SAME
    /// complete View/component until dispatch, cancellation or failure release.
    pub fn post_invalidate_on_animation(&self) -> Result<(), CallbackFailure> {
        if let Some(info) = self.attach_info() {
            let root = info.view_root.rooted()
                .ok_or_else(|| construction::unpaired("postInvalidateOnAnimation lost original Root"))?.into_owned()?;
            let view = self.reference()?;
            root.dispatch_invalidate_on_animation(&view.as_reference())?;
        }
        Ok(())
    }
    /// Original View drawableStateChanged superclass, also used by actual widgets.
    /// # Safety
    /// receiver is this View's actual derived allocation. Retain that same
    /// serialized View/component through virtual jump, callbacks and CF RETURN.
    pub unsafe fn drawable_state_changed_super<O: ViewObject + ?Sized>(&self, receiver: &O,
        source: Option<&ViewReadLoan<'_>>) -> Result<(), CallbackFailure> {
        self.constructor_drawable_state_changed_in_source(receiver, source)
    }

    /// Original inherited destroyHardwareResources checks Overlay before Ghost.
    /// # Safety
    /// The same main View/allocation/image remains alive across virtual calls.
    pub unsafe fn destroy_hardware_resources_super(&self) -> Result<(), CallbackFailure> {
        let overlay = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .overlay.clone();
        if let Some(overlay) = overlay {
            unsafe { overlay.destroy_hardware_resources()? };
        }
        let ghost = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .ghost_view.clone();
        if ghost.is_some() { return Err(construction::unpaired("GhostView.destroyHardwareResources")); }
        Ok(())
    }

    /// Original invalidate(left,top,right,bottom) subtracts the current scroll
    /// before the same inherited invalidateInternal body. ProgressBar calls this
    /// overload, not View.invalidateDrawable's dirty-bounds/outline suffix.
    pub fn invalidate_rect(&self, bounds: [i32; 4]) -> Result<(), CallbackFailure> {
        let scroll = self.fields.lock().unwrap_or_else(|error| error.into_inner()).scroll;
        self.invalidate_detached_rect([bounds[0].wrapping_sub(scroll[0]),
            bounds[1].wrapping_sub(scroll[1]), bounds[2].wrapping_sub(scroll[0]),
            bounds[3].wrapping_sub(scroll[1])], true, false)
    }

    /// Same inherited coordinate fields at each original ProgressBar read point.
    pub fn padding(&self) -> [i32; 4] {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).padding
    }

    /// Same View.mScrollX/mScrollY fields, without retaining a field guard.
    pub fn scroll(&self) -> [i32; 2] {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).scroll
    }
    /// Original onScrollChanged virtual call without altering mScrollX/Y.
    /// # Safety
    /// Complete same hierarchy/declaring object on its original serialized owner.
    pub unsafe fn on_scroll_changed(&self,position:[i32;2],old:[i32;2])->Result<(),CallbackFailure>{
        let view=self.inherited_view();
        match self.application_class().and_then(|class|class.on_scroll_changed(&view,position,old)){
            Some(result)=>result,None=>{
                let allocation = self.allocation.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
                let allocation = allocation.and_then(|value| value.upgrade());
                match allocation.as_ref().and_then(|value| value.text_view_superclass()) {
                    Some(owner) => owner.on_text_scroll_changed(position, old),
                    None => self.on_constructor_scroll_changed(position,old),
                }
            },
        }
    }
    /// Original clearAnimation's actual null branch and parent invalidation.
    /// # Safety
    /// Same staging/hierarchy owner; a real legacy Animation must supply detach.
    pub unsafe fn clear_animation(&self)->Result<(),CallbackFailure>{
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).current_animation.is_some(){
            return Err(construction::unpaired("View.clearAnimation original Animation.detach"));
        }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).current_animation=None;
        if self.is_hardware_accelerated(){
            if let Some(parent)=self.parent()?.and_then(|parent|parent.inherited_group()){
                parent.view().invalidate_detached(true,true)?;
            }
        }
        Ok(())
    }
    /// Original scrollTo's unchanged-state branch and mutation prefix.
    /// # Safety
    /// The actual serialized View/root/image survives the virtual scroll path.
    pub unsafe fn scroll_to(&self, x: i32, y: i32) -> Result<(), CallbackFailure> {
        let old={
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            if fields.scroll == [x, y] { return Ok(()); }
            std::mem::replace(&mut fields.scroll,[x,y])
        };
        self.invalidate_parent_caches()?;
        self.on_scroll_changed([x,y],old)?;
        if !self.awaken_scroll_bars()?{self.post_invalidate_on_animation()?;}
        Ok(())
    }

    /// Original animated ScrollView.onOverScrolled commit before notification.
    /// # Safety
    /// Same complete View and original drawing/animation owner.
    pub(crate) unsafe fn set_animated_scroll(&self, position: [i32; 2]) -> Result<(), CallbackFailure> {
        let old = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).scroll, position);
        if self.is_hardware_accelerated() {
            if let Some(parent) = self.parent()?.and_then(|parent| parent.field_view()) {
                parent.invalidate_detached(true, true)?;
            }
        }
        unsafe { self.on_scroll_changed(position, old) }
    }
    /// Original ScrollView.onLayout writes mScrollY directly before its final scrollTo.
    pub(crate) fn set_scroll_y_during_layout(&self, y: i32) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).scroll[1] = y;
    }
    /// Original live left/top/right/bottom fields of this same View.
    pub fn bounds(&self) -> [i32; 4] { self.fields.lock().unwrap_or_else(|e| e.into_inner()).bounds }
    /// Original View.getDrawingRect in this View's own scroll coordinates.
    pub(crate) fn drawing_rect(&self) -> [i32; 4] {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let [x, y] = fields.scroll;
        let [left, top, right, bottom] = fields.bounds;
        [x, y, x.wrapping_add(right.wrapping_sub(left)), y.wrapping_add(bottom.wrapping_sub(top))]
    }
    /// Original child-to-parent translation shared by ViewGroup and ScrollView.
    pub(crate) fn offset_content_rect_into_parent(&self, rect: &mut [i32; 4]) {
        let [x, y] = self.content_offset_in_parent();
        *rect = [rect[0].wrapping_add(x), rect[1].wrapping_add(y),
            rect[2].wrapping_add(x), rect[3].wrapping_add(y)];
    }
    fn content_offset_in_parent(&self) -> [i32; 2] {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        [
            fields.bounds[0].wrapping_sub(fields.scroll[0]),
            fields.bounds[1].wrapping_sub(fields.scroll[1]),
        ]
    }
    /// Original parent content coordinates projected into a child's content.
    pub(crate) fn offset_parent_rect_into_content(&self, rect: &mut [i32; 4]) {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let x = fields.scroll[0].wrapping_sub(fields.bounds[0]);
        let y = fields.scroll[1].wrapping_sub(fields.bounds[1]);
        *rect = [rect[0].wrapping_add(x), rect[1].wrapping_add(y),
            rect[2].wrapping_add(x), rect[3].wrapping_add(y)];
    }
    /// Original getX: read mLeft, then the same RenderNode's translation.
    /// # Safety
    /// Retain this same View/RenderNode and its complete component/code throughout
    /// the original caller's serialized staging access; no APP payload borrow is introduced.
    pub unsafe fn x(&self) -> Result<f32, CallbackFailure> {
        let left = self.bounds()[0];
        let node = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).render_node.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(left as f32 + node.get_translation_x())
    }

    /// View.getWidth over its actual left/right fields.
    pub fn width(&self) -> i32 {
        let fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
        fields.bounds[2].wrapping_sub(fields.bounds[0])
    }

    /// View.getHeight over its actual top/bottom fields.
    pub fn height(&self) -> i32 {
        let fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
        fields.bounds[3].wrapping_sub(fields.bounds[1])
    }

    /// Original resetResolvedDrawablesInternal field write.
    pub fn reset_resolved_drawables(&self) {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).private_flags2 &= !0x4000_0000;
    }

    /// Original resolveDrawables, followed by the actual subclass's synchronous
    /// onResolveDrawables. No field guard spans a Drawable or subclass callback.
    /// # Safety
    /// Invoke on the same serialized View/Context owner with its allocation rooted.
    pub unsafe fn resolve_drawables(&self, on_resolve: impl FnOnce(i32) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let (resolved, raw) = {
            let fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            (fields.private_flags2 & 0x20 != 0, (fields.private_flags2 & 0x0c) >> 2)
        };
        if !resolved && raw == 2 { return Ok(()); }
        let direction = if resolved { self.layout_direction()? } else { raw };
        for index in 0..3 {
            let drawable = {
                let fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
                match index {
                    0 => fields.background.clone(),
                    1 => fields.foreground_info.as_ref().and_then(|info| info.drawable.clone()),
                    _ => fields.default_focus_highlight.clone(),
                }
            };
            if let Some(drawable) = drawable {
                if !matches!(direction, 0 | 1) {
                    return Err(construction::unpaired("Drawable raw LOCALE layout direction"));
                }
                construction::with_drawable(&drawable,
                    |drawable| drawable.set_layout_direction(direction == 1))?;
            }
        }
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).private_flags2 |= 0x4000_0000;
        on_resolve(direction)
    }

    /// Original requestApplyInsets delegates to requestFitSystemWindows on the same
    /// parent. A detached hierarchy's null root is not a replacement WindowRoot.
    pub fn request_apply_insets(&self) -> Result<(), CallbackFailure> {
        if let Some(parent) = self.parent()? { parent.request_fit_system_windows()?; }
        Ok(())
    }

    /// Original accessibility-focus flag, invalidation and attached-Root path.
    /// # Safety
    /// Run on the original View/main owner, retaining this complete hierarchy,
    /// Context and component/code through invalidation, Root calls and failure release.
    pub unsafe fn clear_accessibility_focus(&self) -> Result<(), CallbackFailure> {
        self.clear_accessibility_focus_no_callbacks(0)?;
        // The original Root query follows even when this View itself was not
        // focused: a descendant may be the SAME Root's focus host. This direct
        // Rust facet compares the live base-View identity only; it neither
        // dereferences nor publishes the identity outside this synchronous call.
        if let Some(root) = self.view_root()? {
            let result = root.clear_accessibility_focus_if_descendant(self as *const Self as usize);
            result?;
        }
        Ok(())
    }

    /// Original nonvirtual clearAccessibilityFocusNoCallbacks, also called by
    /// the same Root when moving/clearing its current host. The enabled-event
    /// branch still needs its original AccessibilityEvent/delegate owner.
    /// # Safety
    /// Same View/main owner and complete hierarchy/Context/code lease as above.
    pub unsafe fn clear_accessibility_focus_no_callbacks(&self, action: i32)
        -> Result<(), CallbackFailure> {
        let focused = {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            let focused = fields.private_flags2 & 0x0400_0000 != 0;
            if focused { fields.private_flags2 &= !0x0400_0000; }
            focused
        };
        if focused {
            self.invalidate()?;
            let context = self.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if context.accessibility_enabled()? {
                let mut event = crate::native_accessibility_manager::event::AccessibilityEvent::new(0x10000);
                event.action = action;
                unsafe { self.send_accessibility_event_unchecked(event)?; }
            }
            self.update_prefer_keep_clear_for_focus()?;
        }
        Ok(())
    }

    /// The original nullable foreground reference from this View's ForegroundInfo.
    pub fn foreground(&self) -> Option<DrawableReference> {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).foreground_info.as_ref()
            .and_then(|info| info.drawable.clone())
    }
    /// Original default true, or the same ForegroundInfo.mInsidePadding field.
    pub fn is_foreground_inside_padding(&self) -> bool {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).foreground_info.as_ref()
            .map_or(true, |info| info.inside_padding)
    }

    /// Original default gravity is FILL before ForegroundInfo has been allocated.
    pub fn foreground_gravity(&self) -> i32 {
        self.fields.lock().unwrap_or_else(|error| error.into_inner())
            .foreground_info.as_ref().map_or(0x77, |info| info.gravity)
    }

    /// Original field write precedes any attached parent's recompute call. The constructor's
    /// real parent/AttachInfo-null branch does not ask WMS or invent an attached state.
    pub fn set_system_ui_visibility(self: &Arc<Self>, visibility: i32)
        -> Result<(), CallbackFailure> {
        let parent = {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            if visibility == fields.system_ui_visibility { return Ok(()); }
            fields.system_ui_visibility = visibility;
            match (&fields.parent, &fields.attach_info) {
                (Some(parent), Some(info)) if !info.recompute_global_attributes
                    .load(std::sync::atomic::Ordering::Relaxed) => Some(parent.clone()),
                _ => None,
            }
        };
        if let Some(parent) = parent {
            let parent = parent.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedViewParent))?;
            self.with_physical_receiver(|view| parent.recompute_view_attributes(view))?;
        }
        Ok(())
    }

    /// One outward SDK lease roots this physical View and actual Context/image.
    /// It neither copies the object nor subscribes to its recursive field graph.
    /// A borrowed superclass promotes its constructor-issued self edge and
    /// retains its actual current allocation and declared fields.
    #[track_caller]
    pub fn reference(&self) -> Result<ViewReference, CallbackFailure> {
        let view = self.self_reference.upgrade()
            .ok_or_else(|| CallbackFailure::new(ReleasedViewAllocation))?;
        let allocation = view.allocation.lock().unwrap_or_else(|error| error.into_inner())
            .clone().map(|allocation| allocation.upgrade()
                .ok_or_else(|| CallbackFailure::new(ReleasedViewAllocation))).transpose()?;
        view.reference_with_allocation(allocation)
    }

    #[track_caller]
    fn reference_with_allocation(self: &Arc<Self>,
        allocation: Option<Arc<dyn ViewObject>>) -> Result<ViewReference, CallbackFailure> {
        let target = ViewBinding { view: self.clone(), allocation };
        let physical = physical::PhysicalViewLease::new(target)?;
        // Physical pins follow constructor facet publication through the same
        // owner hook. No field tree or weak complete-source cache is published.
        let current = self.allocation.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let retired = current.as_ref().and_then(Weak::upgrade)
            .and_then(|current| physical.refresh_allocation(&current));
        drop(current);
        drop(retired);
        Ok(ViewReference(physical))
    }

    /// Binds this inherited View to its actual complete constructor allocation.
    /// The constructor retains that allocation locally; this inward edge must not
    /// retain an outward Context lease or close Activity -> Decor -> Activity.
    pub fn bind_allocation(&self, allocation: &Arc<dyn ViewObject>) {
        let mut current = self.allocation.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let retired = physical::refresh_allocation(self, allocation);
        *current = Some(Arc::downgrade(allocation));
        drop(current);
        drop(retired);
        let initial = self.initial_drawable_state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(initial);
    }

    /// Original getId, including the constructor's NO_ID (-1).
    pub fn id(&self) -> i32 {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).id
    }

    /// Original final isSelected field read, used by TextView's own
    /// accessibility visibility condition after its focused short-circuit.
    pub fn is_selected(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .private_flags & 4 != 0
    }

    /// Reads the original selected, pressed and force-layout flags together before row setup.
    pub(crate) fn selection_press_and_layout_request(&self) -> (bool, bool, bool) {
        let flags = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .private_flags;
        (flags & 4 != 0, flags & 0x4000 != 0, flags & 0x1000 != 0)
    }

    /// Original getPaddingLeft/Right resolve lazily, before the selected
    /// batch of ordinary scalar getters. Raw protected-field reads keep padding().
    /// # Safety
    /// Same actual hierarchy/Context owner through RTL/Drawable callbacks.
    pub unsafe fn resolved_padding(&self) -> Result<[i32; 4], CallbackFailure> {
        let unresolved = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .private_flags2 & 0x2000_0000 == 0;
        if unresolved { self.resolve_padding()?; }
        Ok(self.padding())
    }
    /// Original setMinimumHeight stores unconditionally before requesting layout.
    /// # Safety
    /// Same actual hierarchy owner/source through original parent callbacks.
    pub unsafe fn set_minimum_height(&self, height: i32) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).minimum_height = height;
        self.request_layout()
    }
    /// # Safety
    /// Same hierarchy owner and source through the layout request.
    pub(crate) unsafe fn set_minimum_width(&self, width: i32) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).minimum_width = width;
        self.request_layout()
    }

    pub(crate) fn scrollbar_style_and_position(&self) -> (i32, i32) {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        (fields.view_flags & 0x0300_0000, fields.vertical_scrollbar_position)
    }
    /// Original Context.getDrawable, preserving Resources then Theme evaluation
    /// and the nullable canonical Drawable. No system/default Context is selected.
    /// # Safety
    /// Keep the original View and Context source on their hierarchy owner.
    pub unsafe fn context_resource_drawable(&self, resource: u32) -> Result<Option<DrawableReference>, CallbackFailure> {
        let context = self.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let resources = context.view_resources()?;
        let theme = context.view_theme()?;
        crate::native_system_resources::reference_drawable_for_density(
            resources.ok_or_else(native_throwable_sdk::null_pointer_failure)?.borrowed_handle(), resource, 0,
            theme.as_ref().map_or(std::ptr::null(), native_system_resources_client::Theme::borrowed_handle))
            .map(|drawable| drawable.map(|drawable| Arc::new(Mutex::new(drawable))))
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)
    }
    /// Original View.setBackgroundResource, with the nonzero-same-ID early
    /// return and normal-only resource field store after virtual background work.
    /// # Safety
    /// Same actual View/Context owner and source through Drawable callbacks/RETURN.
    pub unsafe fn set_background_resource(self: &Arc<Self>, resource: u32) -> Result<(), CallbackFailure> {
        if resource != 0 && resource == self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).background_resource {
            return Ok(());
        }
        let drawable = if resource == 0 { None } else { self.context_resource_drawable(resource)? };
        self.set_background_drawable(drawable)?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).background_resource = resource;
        Ok(())
    }
    /// Original lazy indicator Drawable, not the independent scrollbar cache.
    /// # Safety
    /// Same serialized View/Context owner; no storage guard crosses the getter.
    unsafe fn initialize_scroll_indicators(&self) -> Result<(), CallbackFailure> {
        let absent = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).scroll_indicator_drawable.is_none();
        if absent {
            let drawable = self.context_resource_drawable(native_system_resources_client::styleables::SCROLL_INDICATOR_MATERIAL)?;
            let retired = std::mem::replace(&mut self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .scroll_indicator_drawable, drawable);
            drop(retired);
        }
        Ok(())
    }
    /// Original setScrollIndicators: commit flags before lazy initialization,
    /// and invalidate only after normal initialization. A CF preserves the flags.
    /// # Safety
    /// Same actual View/Context/Drawable owner and source through RETURN.
    pub unsafe fn set_scroll_indicators(&self, indicators: i32, mask: i32) -> Result<(), CallbackFailure> {
        let mask = mask.wrapping_shl(8) & scrollbars::SCROLL_INDICATOR_MASK;
        let indicators = indicators.wrapping_shl(8) & mask;
        let changed = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let updated = indicators | (fields.private_flags3 & !mask);
            if fields.private_flags3 == updated { false } else { fields.private_flags3 = updated; true }
        };
        if changed {
            if indicators != 0 { self.initialize_scroll_indicators()?; }
            self.invalidate()?;
        }
        Ok(())
    }

    /// The original enabled scroll-indicator bits, including relative edges.
    pub fn scroll_indicators(&self) -> i32 {
        let flags = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags3;
        (flags & scrollbars::SCROLL_INDICATOR_MASK) >> 8
    }

    /// Original setId assignment on this same inherited View allocation.
    pub fn set_id(&self, id: i32) {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).id = id;
    }

    /// Original setVisibility overload. Visibility/parent/attached suffixes are
    /// performed by the real setFlags body, not by writing a second stub flag.
    /// # Safety
    /// Accessibility and View callbacks execute on the original calling owner.
    pub unsafe fn set_visibility(&self, visibility: i32) -> Result<(), CallbackFailure> {
        if let Some(result) = self.application_class().and_then(|class|
            class.set_visibility(&self.inherited_view(), visibility, None)) {
            return result;
        }
        let allocation = self.original_allocation_for_rtl()?;
        if let Some(stub) = allocation.view_stub() { return stub.set_visibility(visibility); }
        self.set_flags(visibility, 0x0c)?;
        allocation.on_visibility_set(visibility)
    }
    pub(in crate::native_view) unsafe fn set_visibility_in_read(&self, visibility: i32,
        read: &ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        if let Some(result) = self.application_class().and_then(|class|
            class.set_visibility(&self.inherited_view(), visibility, Some(read))) {
            return result;
        }
        self.set_visibility_super_in_read(visibility, read)
    }

    pub(in crate::native_view) unsafe fn set_visibility_super_in_read(&self, visibility: i32,
        read: &ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let allocation = read.receiver.allocation()?;
        if let Some(stub) = allocation.view_stub() { return stub.set_visibility(visibility); }
        self.set_flags_in_read(visibility, 0x0c, read)?;
        allocation.on_visibility_set(visibility)
    }
    /// Original FragmentManager XML View setting: this is the same View flag,
    /// not a Fragment-local saved-state mirror.
    /// # Safety
    /// Use this same complete View on its original constructor/hierarchy caller,
    /// retaining Context/component/code through the original setFlags callbacks and CF release.
    pub unsafe fn set_save_from_parent_enabled(&self,enabled:bool)->Result<(),CallbackFailure>{
        self.set_flags(if enabled{0}else{0x2000_0000},0x2000_0000)
    }

    /// Original current flags; no derived widget visibility mirror is kept.
    pub fn visibility(&self) -> i32 {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).view_flags & 0x0c
    }

    /// A genuinely detached View's window is GONE, not the View's own visibility.
    pub fn window_visibility(&self) -> Result<i32, CallbackFailure> {
        let attach = self.attach_info();
        Ok(attach.map_or(8, |attach| attach.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).window_visibility))
    }

    /// Original constructor flag consumed by ContentCapture's laid-out guard.
    pub fn is_laid_out(&self) -> bool {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).private_flags3 & 0x04 != 0
    }

    /// Original final isFocusable reads the resolved FOCUSABLE bit, including AUTO.
    pub fn is_focusable(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view_flags & 1 != 0
    }
    /// Original focus-reveal hint flag, used by the Watch widget constructors.
    pub(crate) fn set_reveal_on_focus_hint(&self, reveal: bool) {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if reveal {
            fields.private_flags3 &= !0x0400_0000;
        } else {
            fields.private_flags3 |= 0x0400_0000;
        }
    }
    /// Original final View.getRevealOnFocusHint, used by scrolling containers.
    pub(crate) fn reveal_on_focus_hint(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags3
            & 0x0400_0000 == 0
    }
    /// getFocusable keeps AUTO rather than reducing it to a bool.
    pub fn focusable(&self) -> i32 {
        let flags = self.fields.lock().unwrap_or_else(|error| error.into_inner()).view_flags;
        if flags & 0x10 != 0 { 0x10 } else { flags & 1 }
    }
    /// Original getOverScrollMode, independent of a renderer or active scroll.
    pub fn over_scroll_mode(&self)->i32{
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).over_scroll_mode
    }
    /// Original touch-focus flag is assigned BEFORE the focusable flag.
    /// # Safety
    /// Actual serialized View/Context owner through both setFlags callbacks.
    pub unsafe fn set_focusable_in_touch_mode(&self,enabled:bool)->Result<(),CallbackFailure>{
        self.set_flags(if enabled{0x40000}else{0},0x40000)?;
        if enabled{self.set_flags(1,0x11)?;}Ok(())
    }
    /// Current original clickable flag, independent of focusable AUTO.
    pub fn is_clickable(&self) -> bool {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).view_flags & 0x4000 != 0
    }
    /// Current original long-clickable flag.
    pub fn is_long_clickable(&self) -> bool {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).view_flags & 0x20_0000 != 0
    }
    /// Original isHandwritingDelegate field; no connected-view admission or
    /// handwriting readiness is inferred from this flag.
    pub fn is_handwriting_delegate(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_handwriting_delegate
    }
    /// # Safety
    /// Original owner for both setFlags calls, including their Manager prefix.
    pub unsafe fn set_focusable(&self, focusable: i32) -> Result<(), CallbackFailure> {
        if focusable & 0x11 == 0 { self.set_flags(0, 0x0004_0000)?; }
        self.set_flags(focusable, 0x11)
    }
    /// # Safety
    /// Same View/Context calling owner through setFlags.
    pub unsafe fn set_clickable(&self, value: bool) -> Result<(), CallbackFailure> {
        self.set_flags(if value { 0x4000 } else { 0 }, 0x4000)
    }
    /// # Safety
    /// Same View/Context calling owner through setFlags.
    pub unsafe fn set_long_clickable(&self, value: bool) -> Result<(), CallbackFailure> {
        self.set_flags(if value { 0x20_0000 } else { 0 }, 0x20_0000)
    }

    /// Original setWillNotDraw, including its unconditional setFlags query prefix.
    /// # Safety
    /// The same constructor/owner retains the real Context through callbacks.
    pub unsafe fn set_will_not_draw(&self, will_not_draw: bool) -> Result<(), CallbackFailure> {
        self.set_flags(if will_not_draw { 0x80 } else { 0 }, 0x80)
    }
    pub(in crate::native_view) unsafe fn set_will_not_draw_in_read(&self, will_not_draw: bool,
        read: &ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.set_flags_in_read(if will_not_draw { 0x80 } else { 0 }, 0x80, read)
    }

    /// Original View.findViewById over the actual complete hierarchy. NO_ID
    /// returns null before traversal; child root namespaces are not crossed.
    /// The returned local keeps that actual complete receiver/source alive
    /// after the captured traversal array or a reentrant hierarchy is retired.
    pub fn find_view_by_id(allocation: &Arc<dyn ViewObject>, id: i32)
        -> Result<Option<ViewReference>, CallbackFailure> {
        Self::find_view_by_id_in_read(allocation, id, None)
    }
    fn find_view_by_id_in_read(allocation: &Arc<dyn ViewObject>, id: i32,
        source: Option<&ViewReadSource>) -> Result<Option<ViewReference>, CallbackFailure> {
        if id == -1 { return Ok(None); }
        Self::find_matching_view_in_read(allocation, source, ViewSearch::Id(id))
    }

    fn find_matching_view_in_read(allocation: &Arc<dyn ViewObject>, source: Option<&ViewReadSource>,
        search: ViewSearch<'_>,
    ) -> Result<Option<ViewReference>, CallbackFailure> {
        let mut found = None;
        Self::consume_matching_view_in_read(allocation, source, search, &mut |allocation, source| {
            found = Some(match source {
                Some(source) => source.rooted()?,
                None => ViewBinding::from_allocation(allocation).rooted()?,
            });
            Ok(())
        })?;
        Ok(found)
    }
    // One original DFS for both the independent API return and synchronous
    // use. A successful match stops traversal even if its consumer fails;
    // consumers never act as predicates deciding whether to keep searching.
    fn consume_matching_view_in_read(allocation: &Arc<dyn ViewObject>,
        source: Option<&ViewReadSource>,
        search: ViewSearch<'_>,
        consume: &mut dyn FnMut(&Arc<dyn ViewObject>, Option<&ViewReadSource>) -> Result<(), CallbackFailure>)
        -> Result<bool, CallbackFailure> {
        if search.matches(&allocation.inherited_view())? {
            consume(allocation, source)?;
            return Ok(true);
        }
        if let Some(group) = allocation.inherited_group() {
            let (children, count) = group.rooted_child_array_in_read(source)?;
            for index in 0..count {
                let found = children.with_child_in_read(index, |child, source| {
                    if child.inherited_view().is_root_namespace() { return Ok(false); }
                    Self::consume_matching_view_in_read(child, source, search, consume)
                })?;
                if found { return Ok(true); }
            }
        }
        let Some(list) = allocation.list_view_superclass() else { return Ok(false); };
        let found = list.find_in_fixed_rows(None, |row| {
            row.with_read(|read| {
                let allocation = read.receiver.allocation()?;
                Self::consume_matching_view_in_read(&allocation, Some(read.receiver), search, consume)
                    .map(|found| found.then_some(()))
            })
        })?;
        Ok(found.is_some())
    }
    fn with_found_view_by_id_in_read<R>(allocation: &Arc<dyn ViewObject>, id: i32,
        source: &ViewReadSource, call: impl FnOnce(Option<&ViewReadSource>) -> Result<R, CallbackFailure>)
        -> Result<R, CallbackFailure> {
        if id == -1 { return call(None); }
        let mut call = Some(call); let mut output = None;
        let found = Self::consume_matching_view_in_read(allocation, Some(source), ViewSearch::Id(id), &mut |_allocation, source| {
            let source = source.ok_or_else(|| construction::unpaired("matched View has no actual hierarchy read"))?;
            output = Some(call.take().expect("first matched View is consumed once")(Some(source))?);
            Ok(())
        })?;
        if found { Ok(output.expect("matched View consumer returned a result")) }
        else { call.take().expect("missing View is consumed once")(None) }
    }
}

#[derive(Clone, Copy)]
enum ViewSearch<'a> {
    Id(i32),
    Tag(&'a ViewTag),
}

impl ViewSearch<'_> {
    fn matches(self, view: &View) -> Result<bool, CallbackFailure> {
        match self {
            Self::Id(id) => Ok(view.id() == id),
            Self::Tag(query) => query.equals(view.tag_object()?.as_ref()),
        }
    }
}

fn sanitize_elevation(value: f32) -> Result<f32, CallbackFailure> {
    sanitize_float_property(value, "elevation")
}

fn sanitize_float_property(value: f32, property: &str) -> Result<f32, CallbackFailure> {
    if (-f32::MAX..=f32::MAX).contains(&value) { return Ok(value); }
    let throwing = compatibility::throw_on_invalid_float_properties();
    let (result, suffix) = if value < -f32::MAX || value == f32::NEG_INFINITY {
        (-f32::MAX, Some(format!(" to {}, the value must be >= {}",
            native_float_sdk::to_string(value), native_float_sdk::to_string(-f32::MAX))))
    } else if value > f32::MAX || value == f32::INFINITY {
        (f32::MAX, Some(format!(" to {}, the value must be <= {}",
            native_float_sdk::to_string(value), native_float_sdk::to_string(f32::MAX))))
    } else if value.is_nan() {
        (0.0, Some(" to Float.NaN".to_owned()))
    } else {
        return Err(construction::unpaired("unreachable View float-property IllegalStateException"));
    };
    if throwing {
        let message = format!("Cannot set '{property}'{}", suffix.expect("original float categories"));
        Err(native_throwable_sdk::illegal_argument_message(Some(
            &message.to_utf16_vec())))
    } else { Ok(result) }
}

impl View {
    /// Original selected APP verifyDrawable virtual, before the unchanged
    /// inherited invalidateDrawable suffix. Explicit super calls bypass it.
    /// # Safety
    /// Same original complete View, live Drawable and main hierarchy owner.
    pub unsafe fn invalidate_drawable_class(&self,who:*const c_void)->Result<(),CallbackFailure>{
        if let Some(result)=self.application_class().and_then(|class|class.verify_drawable(&self.inherited_view(),who)){
            if result?{self.invalidate_verified_drawable(who)}else{Ok(())}
        }else{self.invalidate_drawable_super(who)}
    }
    /// Same invalidateDrawable suffix after the concrete class's verifyDrawable
    /// accepted who. ProgressBar's override has its own bounds/padding suffix;
    /// this inherited body creates no callback registry or drawable copy.
    /// # Safety
    /// who is the accepted original Drawable, rooted through this synchronous call;
    /// the actual View/Context/image and caller owner also remain live.
    pub unsafe fn invalidate_verified_drawable(&self, who: *const c_void)
        -> Result<(), CallbackFailure> {
        let dirty = crate::native_graphics_drawable::borrow_instance(who).dirty_bounds()?;
        let scroll = self.fields.lock().unwrap_or_else(|error| error.into_inner()).scroll;
        let bounds = [dirty.left.wrapping_add(scroll[0]), dirty.top.wrapping_add(scroll[1]),
            dirty.right.wrapping_add(scroll[0]), dirty.bottom.wrapping_add(scroll[1])];
        // Original invalidate reads the current scroll again before subtraction.
        let current_scroll = self.fields.lock().unwrap_or_else(|error| error.into_inner()).scroll;
        let bounds = [bounds[0].wrapping_sub(current_scroll[0]), bounds[1].wrapping_sub(current_scroll[1]),
            bounds[2].wrapping_sub(current_scroll[0]), bounds[3].wrapping_sub(current_scroll[1])];
        self.invalidate_detached_rect(bounds, true, false)?;
        // rebuildOutline alone; invalidateOutline would add a manager query.
        self.rebuild_outline()
    }

    /// Original View.verifyDrawable compares the three actual Drawable fields.
    /// Scrollbar drawables are deliberately excluded, as in the original body.
    /// # Safety
    /// who is a live original Drawable handle on this synchronous View owner.
    pub unsafe fn verify_drawable(&self, who: *const c_void) -> bool {
        let drawables = {
            let fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            [fields.background.clone(), fields.default_focus_highlight.clone(),
                fields.foreground_info.as_ref().and_then(|foreground| foreground.drawable.clone())]
        };
        drawables.iter().flatten().any(|drawable| construction::drawable_handle(drawable) == who)
    }

    /// Actual superclass body, separate from virtual dispatch so a subclass's
    /// explicit super.invalidateDrawable call cannot recursively call itself.
    /// # Safety
    /// Same live who/View/component and serialized synchronous callback owner.
    pub unsafe fn invalidate_drawable_super(&self, who: *const c_void)
        -> Result<(), CallbackFailure> {
        if self.verify_drawable(who) { self.invalidate_verified_drawable(who) }
        else { Ok(()) }
    }
}

impl View {
    /// Own only this synchronous callback's source. No borrowed source is
    /// exposed as a View result, installed in a field, or used for queued work.
    /// # Safety
    /// Same View/Drawable and original MAIN owner through callback/CF RETURN.
    /// Any real API/foreign parameter or queue inside action keeps its original
    /// independent source acquisition at that accepting boundary.
    pub unsafe fn with_drawable_invalidation_source(&self,
        action: impl FnOnce() -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
        object_owner::check_ui_owner(self)?;
        let _receiver = self.self_reference.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedViewCallback))?
            .reference()?;
        action()
    }
}

impl crate::native_graphics_drawable::BackgroundDrawableCallback for View {
    fn retain_view_root(&self) -> Result<Reference, CallbackFailure> {
        let view = self.self_reference.upgrade()
            .ok_or_else(|| CallbackFailure::new(ReleasedViewCallback))?;
        Ok(view.reference()?.as_reference())
    }

    unsafe fn schedule(&self,who:*const c_void,task:Arc<crate::native_graphics_drawable::ContainerAnimationRunnable>,when:i64,
        source:&Reference)->Result<(),CallbackFailure>{
        let receiver = ViewReference::from_borrowed_reference(source)
            .filter(|receiver| std::ptr::eq(receiver.view().as_ref(), self))
            .ok_or_else(|| construction::unpaired("Drawable callback source names another actual View"))?;
        receiver.with_read(|read| self.schedule_drawable(who,task,when,read))
    }
    unsafe fn unschedule(&self,who:*const c_void,task:Arc<crate::native_graphics_drawable::ContainerAnimationRunnable>,
        source:&Reference)->Result<(),CallbackFailure>{
        let receiver = ViewReference::from_borrowed_reference(source)
            .filter(|receiver| std::ptr::eq(receiver.view().as_ref(), self))
            .ok_or_else(|| construction::unpaired("Drawable callback source names another actual View"))?;
        receiver.with_read(|read| self.unschedule_drawable(who,task,read))
    }
    unsafe fn invalidate(&self, who: *const c_void) -> Result<(), CallbackFailure> {
        self.with_drawable_invalidation_source(|| {
            let allocation = self.allocation.lock().unwrap_or_else(|error| error.into_inner()).clone();
            match allocation {
                Some(allocation) => allocation.upgrade()
                    .ok_or_else(|| CallbackFailure::new(ReleasedViewAllocation))?
                    .invalidate_drawable(who),
                // No concrete allocation has escaped during superclass construction.
                // A dead installed Weak is never treated as permission to drop a callback.
                None => self.invalidate_drawable_super(who),
            }
        })
    }
}

#[derive(Debug)]
struct ReleasedViewCallback;
impl std::fmt::Display for ReleasedViewCallback {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("original Drawable callback lost its retained View allocation")
    }
}
impl std::error::Error for ReleasedViewCallback {}

/// Only the original TextView getTextLocale query used by text transformation.
/// It is not a new locale owner or an alternative Context/default source.
pub trait TextLocaleView: Send + Sync {
    /// Same actual TextPaint locale list and original nullable get(0) result.
    fn text_locale(&self) -> Result<Option<native_locale_client::LocaleValue>, CallbackFailure>;
}

#[derive(Debug)]
struct ReleasedViewAllocation;
impl std::fmt::Display for ReleasedViewAllocation {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("original complete View allocation lost its hierarchy/escaped lease")
    }
}
impl std::error::Error for ReleasedViewAllocation {}
/// The actual returned View with its independent Context/component/code lifetime.
#[derive(Clone)]
pub struct ViewReference(physical::PhysicalViewLease);

/// A finite synchronous receiver loan, never an independent API ViewReference.
/// Its private issuer retains the same actual allocation, old pair and outer
/// source. The zero-sized Rc marker keeps even a shared loan on its UI owner.
pub struct ViewReadLoan<'a> {
    receiver: &'a ViewReadSource,
    _owner: std::marker::PhantomData<std::rc::Rc<()>>,
}
impl<'a> ViewReadLoan<'a> {
    fn new(receiver: &'a ViewReadSource) -> Self { Self { receiver, _owner: std::marker::PhantomData } }
    /// Borrow the original superclass only within this synchronous owner loan.
    pub fn view(&self) -> &View { self.receiver.receiver.inherited_view().as_ref() }
    /// Acquire an independent carrier for a real outward acceptance.
    #[track_caller]
    pub fn rooted(&self) -> Result<ViewReference, CallbackFailure> { self.receiver.rooted() }
    /// Shallow callback input from this operation's already accepted Full.
    /// A relative loan returns None; it neither issues another receiver nor
    /// promotes its selected member or weak declaration to independent input.
    pub fn accepted_callback_source(&self) -> Option<native_application_abi::fields::CallbackSource> {
        self.receiver.full_receiver().map(ViewReference::callback_source)
    }
    /// Query this same receiver's baseline under its retained allocation support.
    pub fn get_baseline(&self) -> Result<i32, CallbackFailure> { self.receiver.allocation()?.get_baseline_in_read(self) }
    // Same-point strong mParent; the caller's receiver stays live through use,
    // and outward results take the parent's own independent source.
    fn parent_field_read(&self) -> Result<Option<ParentFieldRead>, CallbackFailure> {
        let parent = self.view().fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).parent.clone();
        let Some(parent) = parent else { return Ok(None); };
        let parent = parent.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedViewParent))?;
        Ok(Some(ParentFieldRead { parent }))
    }
    pub(in crate::native_view) fn attach_read(&self) -> Result<Option<AttachRead>, CallbackFailure> {
        let info = self.view().fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).attach_info.clone();
        let Some(info) = info else { return Ok(None); };
        let root = info.view_root.rooted();
        Ok(Some(AttachRead { info, _root: root,
            _receiver: native_application_abi::SourceLease::Rust(Arc::new(self.receiver.clone())) }))
    }
    /// The hold that keeps this receiver (and any borrowed old array) live for
    /// the synchronous read and its CF. It is an explicit lease, not a selection.
    pub fn current_guard(&self) -> native_application_abi::SourceLease { self.receiver.guard() }

}

// A same-point strong original mParent value. The successful API output then
// owns the independently completed Parent source.
#[derive(Clone)]
struct ParentFieldRead {
    parent: Arc<dyn ViewParent>,
}

/// Internal synchronous state: the accepted receiver and, for a child read,
/// the borrowed old array that holds it. No field body or selection exists.
#[derive(Clone)]
pub(in crate::native_view) struct ViewReadSource {
    receiver: ViewBinding,
    full: Option<ViewReference>,
    // A selected old array/member remains valid through this synchronous call
    // and CF even when no field graph is needed for the actual child operation.
    borrowed: Option<native_application_abi::SourceLease>,
}
impl ViewReadSource {
    fn physical(full: ViewReference, borrowed: Option<native_application_abi::SourceLease>) -> Self {
        Self { receiver: full.inward_binding(), full: Some(full), borrowed }
    }
    fn guard(&self) -> native_application_abi::SourceLease {
        native_application_abi::SourceLease::Rust(Arc::new((self.full.clone(), self.borrowed.clone())))
    }
    #[track_caller]
    fn rooted(&self) -> Result<ViewReference, CallbackFailure> {
        match &self.full { Some(full) => Ok(full.clone()), None => self.receiver.rooted() }
    }
    fn allocation(&self) -> Result<Arc<dyn ViewObject>, CallbackFailure> {
        if let Some(full) = &self.full { return full.allocation(); }
        let target = self.receiver.clone();
        Ok(target.allocation.unwrap_or_else(|| target.view.clone()))
    }
    fn full_receiver(&self) -> Option<&ViewReference> { self.full.as_ref() }
}
impl ViewReference {
    /// Invokes the actual concrete View's original input-connection closure callback.
    pub fn input_connection_closed(&self) -> Result<(), CallbackFailure> {
        self.allocation()?.on_input_connection_closed()
    }

    /// Original final View.dispatchPointerEvent keeps virtual touch dispatch
    /// on the actual concrete View/APP. Generic motion is a distinct consumer.
    /// # Safety
    /// The same live event and receiver remain on the original hierarchy owner.
    pub unsafe fn dispatch_pointer_event(&self, event: &crate::native_motion_event::MotionEvent)
        -> Result<bool, CallbackFailure> {
        let result = if event.is_touch_event() {
            self.allocation()?.dispatch_touch_event(event)
        } else if event.is_hover_event() {
            unsafe { self.dispatch_hover_event(event) }
        } else if matches!(event.action_masked(), generic_motion::ACTION_SCROLL
            | generic_motion::ACTION_BUTTON_PRESS | generic_motion::ACTION_BUTTON_RELEASE) {
            self.dispatch_generic_motion(event)
        } else {
            Err(construction::unpaired("View.dispatchGenericMotionEvent actual pointer consumer"))
        };
        result
    }
    pub(in crate::native_view) fn attach_read(&self) -> Result<Option<AttachRead>, CallbackFailure> {
        self.with_read(|read| read.attach_read())
    }
    /// Same five original resets on this already-complete MAIN receiver. Only
    /// synchronous descendant reads reuse it; no loan escapes into a member.
    pub(in crate::native_view) fn reset_rtl_properties(&self) -> Result<(), CallbackFailure> {
        self.view().reset_rtl_properties_in_source(Some(self))
    }
    #[track_caller]
    fn local_read_source(&self) -> Result<ViewReadSource, CallbackFailure> {
        Ok(ViewReadSource::physical(self.clone(), None))
    }
    /// Same lookup with this actual SDK/owner source retained throughout local
    /// array reads. A found result still acquires its own independent root.
    pub fn find_view_by_id(&self, id: i32) -> Result<Option<Self>, CallbackFailure> {
        self.with_read(|read| {
            let allocation = self.allocation()?;
            View::find_view_by_id_in_read(&allocation, id, Some(read.receiver))
        })
    }

    /// Original pre-order tag lookup with receiver-directed equality.
    pub fn find_view_with_tag(&self, tag: Option<&ViewTag>) -> Result<Option<Self>, CallbackFailure> {
        let Some(tag) = tag else { return Ok(None); };
        self.with_read(|read| {
            let allocation = read.receiver.allocation()?;
            View::find_matching_view_in_read(&allocation, Some(read.receiver), ViewSearch::Tag(tag))
        })
    }

    /// Same receiver optical Insets, retaining its complete callback source on error.
    pub fn get_optical_insets(&self) -> Result<crate::native_graphics_drawable::Insets, CallbackFailure> {
        let receiver = self.allocation()?;
        self.view().get_optical_insets_for(receiver.as_ref())
    }
    /// Calls getBaseline on this same complete View/component allocation.
    pub fn get_baseline(&self) -> Result<i32, CallbackFailure> {
        self.with_read(|read| read.get_baseline())
    }
    /// Original object identity, shared by all same complete-class references.
    pub fn object_token(&self) -> Result<native_handler_runtime::ObjectToken, CallbackFailure> {
        let allocation = self.allocation()?;
        Ok(allocation.inherited_view().object_token)
    }
    /// Clone this already-acquired same Context/component/image lease for the
    /// concrete Root constructor. This is an ownership operation, not another
    /// virtual Context getter before its original instance-field initialization.
    pub(crate) fn context_source(&self) -> Result<Option<native_application_abi::SharedReference>, CallbackFailure> {
        self.view().context.as_ref().map(|context| context.retained_context()).transpose()
    }
    /// # Safety
    /// The actual same View and its complete Context/component image stay on
    /// their main owner through the original virtual call and callback release.
    pub unsafe fn compute_system_window_insets(&self,
        insets: Option<Arc<crate::native_window_insets::WindowInsets>>,
        out_local_insets: Option<&Cell<crate::native_rect::Rect>>)
        -> Result<Option<Arc<crate::native_window_insets::WindowInsets>>, CallbackFailure> {
        self.allocation()?.compute_system_window_insets(insets, out_local_insets)
    }
    /// Borrows the original View; retaining the wrapper does not copy View state.
    pub fn view(&self) -> &Arc<View> { self.0.view() }
    /// The same complete class allocation retained by this resident SDK object.
    /// A base-only construction of a derived class is not a completed View return.
    pub fn allocation(&self) -> Result<Arc<dyn ViewObject>, CallbackFailure> {
        // bind_allocation updates every live body's pin before publishing the
        // facet/epoch under this lock. Do not dispatch a prepared future facet.
        let _publication = self.view().allocation.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let allocation = self.0.current_target().allocation;
        match allocation {
            Some(allocation) => Ok(allocation),
            None => Ok(self.view().clone()),
        }
    }
    /// Call this same physical allocation without preparing unrelated fields.
    /// Virtual implementations keep their own field/child read boundaries.
    pub(in crate::native_view) fn with_allocation<R>(&self,
        operation: impl FnOnce(&dyn ViewObject) -> Result<R, CallbackFailure>)
        -> Result<R, CallbackFailure> {
        let allocation = self.allocation()?;
        operation(allocation.as_ref())
    }
    /// Object identity is the original View allocation, not its lifetime envelope.
    pub fn same_instance(&self, other: &Self) -> bool { Arc::ptr_eq(self.view(), other.view()) }
    /// Original View.findFocus and the same inherited ViewGroup override. The
    /// latter follows its actual mFocused member, not a scan or cached focus copy.
    pub fn find_focus(&self) -> Result<Option<Self>, CallbackFailure> {
        if self.view().fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .private_flags & 0x02 != 0 { return Ok(Some(self.clone())); }
        match self.allocation()?.inherited_group() {
            Some(group) => group.find_focus(),
            None => Ok(None),
        }
    }
    /// The original inward member retains the complete View allocation but not
    /// an outward Context/component root. Active/escaped references re-root the
    /// same View through its actual Context at their original use point.
    pub fn inward_binding(&self) -> ViewBinding {
        let _publication = self.view().allocation.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        self.0.current_target()
    }
    /// Same-platform projection of a resident View SDK lease. Foreign references
    /// are not decoded, and operation addresses alone cannot validate raw data.
    /// # Safety
    /// reference is a live valid SDK object issued by this original View owner,
    /// or a foreign valid SDK object which will be rejected without touching data.
    pub unsafe fn from_borrowed_reference(reference: &Reference) -> Option<Self> {
        if !reference.has_class(native_application_abi::ReferenceClass::VIEW) { return None; }
        Some(Self(physical::PhysicalViewLease::clone_from_sdk(reference.as_ptr())))
    }
    /// Complete an existing Full or the original finite C read at a real API
    /// acceptance. A malformed issuer stays None; a source failure stays Err.
    /// # Safety
    /// The original Reference is borrowed live from this Framework issuer.
    /// Call and release it under its actual owner's thread and code contract.
    pub unsafe fn acquire_from_reference(reference: &Reference) -> Result<Option<Self>, CallbackFailure> {
        if let Some(full) = Self::from_borrowed_reference(reference) { return Ok(Some(full)); }
        crate::native_view::object_owner::complete_api_borrow(reference).transpose()
    }
    /// Transfers a retained SDK lease without exposing a Rust View or trait layout to APPs.
    pub fn as_reference(&self) -> Reference {
        unsafe { Reference::from_class_parts(self.0.sdk_pointer(), retain_view, release_view, native_application_abi::ReferenceClass::VIEW) }
    }
}

/// Original inward View member, with no permanent Activity -> View -> Activity
/// capability cycle. It strongly retains the same full View allocation.
#[derive(Clone)]
pub struct ViewBinding { view: Arc<View>, allocation: Option<Arc<dyn ViewObject>> }
/// Resident inward representation of an original Root/Ai-owned View field.
/// The actual Root's declaration and outward Owned support retain the strong
/// logical edge. A same-point read promotes before leaving its field lock.
#[derive(Clone)]
pub struct ViewWeakBinding { view: Weak<View>, allocation: Option<Weak<dyn ViewObject>> }
impl ViewWeakBinding {
    /// Promote the same physical target; this does not issue independent support.
    pub fn binding(&self) -> Option<ViewBinding> {
        let view = self.view.upgrade()?;
        let allocation = match &self.allocation { Some(allocation) => Some(allocation.upgrade()?), None => None };
        Some(ViewBinding { view, allocation })
    }
}

impl ViewBinding {
    /// Weak physical declaration of this same target and captured allocation.
    pub fn weak_binding(&self) -> ViewWeakBinding {
        ViewWeakBinding { view: Arc::downgrade(&self.view), allocation: self.allocation.as_ref().map(Arc::downgrade) }
    }
    /// Actual derived allocation identity, not just its inherited base View.
    /// Only compares already-held bindings; it does not supply functional
    /// support, acquire a source, promote a weak member or authorize access.
    pub fn same_allocation(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.view, &other.view) && match (&self.allocation, &other.allocation) {
            (None, None) => true,
            (Some(a), Some(b)) => std::ptr::eq(Arc::as_ptr(a) as *const (), Arc::as_ptr(b) as *const ()),
            _ => false,
        }
    }
    /// Same original hierarchy member, before taking an outward component/code
    /// source. The caller has the actual allocator-issued ViewObject, never an
    /// SDK payload cast or a base-only substitute for its complete class.
    pub fn from_allocation(allocation: &Arc<dyn ViewObject>) -> Self {
        Self { view: allocation.inherited_view(), allocation: Some(allocation.clone()) }
    }
    pub(in crate::native_view) fn from_view(view: Arc<View>) -> Result<Self, CallbackFailure> {
        let weak = view.allocation.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let allocation = weak.map(|weak| weak.upgrade().ok_or_else(||
            CallbackFailure::new(ReleasedViewAllocation))).transpose()?;
        Ok(Self { view, allocation })
    }
    /// The same resident superclass allocation for final field-only reads.
    /// This does not acquire an outward Context/component/image lease or
    /// authorize a derived APP callback; use rooted() for escaping operations.
    pub fn inherited_view(&self) -> &Arc<View> { &self.view }
    /// Active reference to that same View, independently retaining its actual
    /// Context/component/image. No new View or copied hierarchy is constructed.
    #[track_caller]
    pub fn rooted(&self) -> Result<ViewReference, CallbackFailure> {
        self.view.reference_with_allocation(self.allocation.clone())
    }
}
// API: C:android.view.View#<init>(android.content.Context)
unsafe extern "C" fn retain_view(data: *const c_void) {
    physical::PhysicalViewLease::retain_sdk(data);
}
// API: C:android.view.View#<init>(android.content.Context)
unsafe extern "C" fn release_view(data: *const c_void) {
    physical::PhysicalViewLease::release_sdk(data);
}

/// The original ViewAnimationHostBridge, allocated for this View exactly at RenderNode create.
pub struct ViewAnimationHostBridge { view: Weak<View> }
impl ViewAnimationHostBridge {
    fn view(&self) -> Result<Arc<View>, CallbackFailure> {
        self.view.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedViewAnimationHost))
    }
}
impl crate::native_render_node::AnimationHost for ViewAnimationHostBridge {
    fn retain_view_root(&self) -> Result<native_application_abi::SourceLease, CallbackFailure> {
        physical::PhysicalViewLease::new(ViewBinding::from_view(self.view()?)?).map(|lease| lease.as_source())
    }
    fn is_attached(&self) -> Result<bool, CallbackFailure> {
        let view = self.view()?;
        let attached = view.fields.lock().unwrap_or_else(|error| error.into_inner()).attach_info.is_some();
        Ok(attached)
    }
    unsafe fn register_vector_drawable_animator(&self, animator: *mut c_void)
        -> Result<(), CallbackFailure> {
        let view = self.view()?;
        // The paired RenderNode caller holds this bridge's physical View pin
        // through registration and any escaped failure; do not issue it again.
        let root = view.view_root()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        root.register_vector_drawable_animator(animator)
    }
}

fn resource_failure(mut error: ResourceReadError) -> CallbackFailure {
    match error.original.take() {
        Some(original) => native_binder_failure_sdk::status_to_callback_failure(
            binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original)),
        None => CallbackFailure::new(error),
    }
}

#[derive(Debug)]
struct ReleasedViewParent;
impl std::fmt::Display for ReleasedViewParent {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("View's original non-null parent lifetime is not rooted")
    }
}
impl std::error::Error for ReleasedViewParent {}
#[derive(Debug)]
struct ReleasedViewAnimationHost;
impl std::fmt::Display for ReleasedViewAnimationHost {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("ViewAnimationHostBridge lost its original rooted View")
    }
}
impl std::error::Error for ReleasedViewAnimationHost {}


/// Finite callback receiver storage. It retains this entry's selected old
/// block and captured receiver association, without pretending to be Full.
pub struct ViewCallbackRead<'a> {
    source: ViewReadSource,
    _callback: std::marker::PhantomData<&'a native_application_abi::fields::CallbackBorrow<'a>>,
}
impl ViewCallbackRead<'_> {
    /// Synchronous owner-bound loan of this actual captured receiver.
    pub fn loan(&self) -> ViewReadLoan<'_> { ViewReadLoan::new(&self.source) }
    /// Same View superclass under this callback's explicit capture proof.
    pub fn view(&self) -> &View { self.source.receiver.inherited_view().as_ref() }
    /// The explicit hold of this callback read, for a CF or nested borrow.
    pub fn current_guard(&self) -> native_application_abi::SourceLease { self.loan().current_guard() }
    /// Independently accept this same receiver at a real outward operation.
    #[track_caller]
    pub fn rooted(&self) -> Result<ViewReference, CallbackFailure> { self.source.rooted() }
}
impl View {
    /// Borrow only this actual callback's explicitly captured receiver.
    /// # Safety
    /// `target` is the exact callback object and access remains on the original
    /// View owner. The callback and its selected entry remain live to RETURN.
    pub unsafe fn read_in_callback<'a>(self: &Arc<Self>, target: usize,
        borrow: &'a native_application_abi::fields::CallbackBorrow<'a>)
        -> Result<ViewCallbackRead<'a>, CallbackFailure> {
        let captured = borrow.receiver(target, Arc::as_ptr(self) as usize)
            .ok_or_else(|| construction::unpaired("callback has no signed actual receiver receipt"))?;
        let full = ViewReference::captured_receiver(self, &captured.0)?;
        Ok(ViewCallbackRead { source: ViewReadSource::physical(full, Some(borrow.source())),
            _callback: std::marker::PhantomData })
    }
}
impl ViewReference {
    // A callback capture uses the same allocating Frame's ordinary Reference.
    // Validate its real receiver; neither metadata nor an opaque raw mirror
    // is decoded as an accepted View. Actual field/facet checks stay at reads.
    fn captured_receiver(view: &Arc<View>, object: &Reference) -> Result<Self, CallbackFailure> {
        let captured = unsafe { Self::from_borrowed_reference(object) }
            .ok_or_else(|| construction::unpaired("callback capture is not an accepted View Reference"))?;
        if !Arc::ptr_eq(captured.view(), view) {
            return Err(construction::unpaired("callback capture names another actual View"));
        }
        Ok(captured)
    }
    fn capture_receipt(&self) -> native_application_abi::fields::ReceiverReceipt {
        unsafe { native_application_abi::fields::ReceiverReceipt::captured(
            Arc::as_ptr(self.view()) as usize,
            native_application_abi::SharedReference::from_owned(self.as_reference()),
        ) }
    }
    /// Retains the same complete View allocation for an in-platform operation.
    pub fn source_lease(&self) -> native_application_abi::SourceLease {
        self.0.as_source()
    }

    /// Associate this accepted physical receiver with its callback source.
    /// The source and capture share the same owned value. Ordinary references
    /// have no support scope; finite reads keep their original field admission.
    pub fn callback_source(&self) -> native_application_abi::fields::CallbackSource {
        unsafe { native_application_abi::fields::CallbackSource::new(
            self.source_lease(), vec![self.capture_receipt()]) }
    }
}

impl ViewReference {
    /// Borrow the physical receiver for one operation. Real field readers
    /// explicitly prepare before locking; API/queue acceptance calls rooted.
    #[track_caller]
    pub fn with_read<R>(&self, read: impl FnOnce(&ViewReadLoan<'_>) -> Result<R, CallbackFailure>)
        -> Result<R, CallbackFailure> {
        let source = self.local_read_source()?;
        read(&ViewReadLoan::new(&source))
    }
}

impl ViewReadLoan<'_> {


}

impl ViewReadLoan<'_> {
    /// Original removeCallbacks using this same receiver and its queue field.
    pub fn remove_queued_action(&self, action: &dyn QueuedViewAction) -> Result<bool, CallbackFailure> {
        let view = self.view();
        if let Some(info) = view.attach_info() {
            info.handler.remove_callbacks(action.callback_token(), None);
            let root = info.view_root.rooted().ok_or_else(|| construction::unpaired("attached View lost original Root"))?.into_owned()?;
            if let Some(callback) = action.choreographer_callback() { root.choreographer().remove_callbacks(1, callback)?; }
        }
        let queue = unsafe { view.queue_in_read(self)? };
        queue.remove_callbacks(Some(action))?; Ok(true)
    }
    /// Original postDelayed on this actual receiver's Handler or detached queue.
    /// # Safety
    /// Same original hierarchy owner; the supplied Runnable/code remains valid
    /// through its original accepting handler/queue and callback RETURN.
    pub unsafe fn post_queued_action(&self, action: Arc<dyn QueuedViewAction>, delay: i64) -> Result<bool, CallbackFailure> {
        self.post_nullable_queued_action(Some(action), delay)
    }
    /// Original nullable post argument. A null remains the original null Runnable.
    /// # Safety
    /// Same receiver/owner and accepting Runnable/code contract as postDelayed.
    pub unsafe fn post_nullable_queued_action(&self, action: Option<Arc<dyn QueuedViewAction>>, delay: i64)
        -> Result<bool, CallbackFailure> {
        self.view().post_action(action, delay)
    }
}
impl ViewReference {
    /// Original removeCallbacks on this already accepted actual receiver.
    pub fn remove_queued_action(&self, action: &dyn QueuedViewAction) -> Result<bool, CallbackFailure> {
        self.with_read(|read| read.remove_queued_action(action))
    }
    /// Original postDelayed, preserving this same complete receiver at entry.
    /// # Safety
    /// Same original hierarchy and Runnable/handler callback owner.
    pub unsafe fn post_queued_action(&self, action: Arc<dyn QueuedViewAction>, delay: i64) -> Result<bool, CallbackFailure> {
        self.with_read(|read| read.post_queued_action(action, delay))
    }
    /// Original postOnAnimation for a native widget's own Runnable.
    ///
    /// # Safety
    /// The original hierarchy owner and the action's rooted frame callback
    /// remain valid through queue acceptance.
    pub(crate) unsafe fn post_queued_on_animation(&self, action: Arc<dyn QueuedViewAction>) -> Result<(), CallbackFailure> {
        unsafe { self.post_queued_on_animation_delayed(action, 0) }
    }
    /// # Safety
    /// The original hierarchy owner and Runnable remain live through queue admission.
    pub(crate) unsafe fn post_queued_on_animation_delayed(&self, action: Arc<dyn QueuedViewAction>, delay: i64)
        -> Result<(), CallbackFailure> {
        self.with_read(|read| unsafe {
            self.view().post_animation_action(action, delay, &self.as_reference(), read)
        })
    }
    /// Original nullable View.post argument on this accepted receiver.
    /// # Safety
    /// Same original receiver and Runnable/handler lifetime through RETURN.
    pub unsafe fn post_nullable_queued_action(&self, action: Option<Arc<dyn QueuedViewAction>>, delay: i64)
        -> Result<bool, CallbackFailure> {
        self.view().post_action(action, delay)
    }
}
