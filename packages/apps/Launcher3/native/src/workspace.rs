// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Workspace's SAME PagedView/ViewGroup and actual screen fields.
//! Constructor/setup/wallpaper companions are completed in this component
//! group before its finite XML constructor is made available to the image.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
pub mod pages;
mod screens;
mod binding;
mod items;
mod wallpaper;
mod constructor;
mod overlay;
mod touch;
use crate::{cell_layout::CellLayout,launcher::Launcher,paged_view::{PagedView,PagedViewHost},
    util::int_sparse_array_map::IntSparseArrayMap,
    views::declared_view::{DeclaredClass,cast_declared_view}};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_view_client::{OwnedView,View,ViewMember,ViewResult,ViewWeak};
use std::{cell::{Cell,RefCell},rc::{Rc,Weak},sync::Arc};
use once_cell::sync::OnceCell;

struct DefaultPageAction { workspace: ViewWeak<Workspace> }

impl native_handler_runtime::RunnableAction for DefaultPageAction {
    fn run(&self) -> Result<(), CallbackFailure> {
        const DEFAULT_PAGE: i32 = 0;
        let workspace = self.workspace.upgrade_on_owner()?;
        let view = workspace.view();
        let fields = workspace.fields();
        if !fields.workspace_in_modal_state()? && fields.paged.next_page() != DEFAULT_PAGE {
            fields.paged.snap_to_page_with_default_duration(view, fields, DEFAULT_PAGE)?;
        }
        // The child stays within this synchronous focus request.
        view.with_child_at(DEFAULT_PAGE, |child| {
            if let Some(child) = child { child.view().request_focus()?; }
            Ok(())
        })
    }
}

impl Workspace {
    pub(crate) fn post_default_page(&self, view: &View) -> Result<(), CallbackFailure> {
        if self.paged.is_handling_touch() { return Ok(()); }
        let workspace = self.original_view_binding()?;
        let action = Rc::new(DefaultPageAction { workspace: workspace.clone() });
        view.post_local_in_source(action, native_handler_runtime::CallbackToken::new(), &workspace, &[])?;
        Ok(())
    }
}

/// Identity of the original DeferredWidgetRefresh.class VM metadata object.
/// Only that language-class identity is selected by removeCallbacksAndMessages;
/// it is not an application token-only substitute for a posted Android Object.
pub struct WorkspaceClassFields{deferred_widget_refresh_class:OnceCell<native_handler_runtime::ObjectToken>}
impl WorkspaceClassFields{
    pub fn new()->Self{Self{deferred_widget_refresh_class:OnceCell::new()}}
    fn deferred_widget_refresh_class(&self)->native_handler_runtime::ObjectToken{
        *self.deferred_widget_refresh_class.get_or_init(native_handler_runtime::ObjectToken::new)
    }
}

pub struct Workspace{
    pub(crate) paged:PagedView,
    activity:RefCell<Option<Weak<Launcher>>>,
    original_view: RefCell<Option<ViewWeak<Workspace>>>,
    screens:RefCell<Option<Rc<IntSparseArrayMap<CellLayout>>>>,
    screen_order:RefCell<Option<Arc<pages::ScreenOrder>>>,
    restored_pages:RefCell<Option<crate::util::int_array::IntArray>>,
    saved_states:RefCell<Option<Reference>>,
    overlay_callbacks:RefCell<Option<Rc<overlay::OverlayCallbacks>>>,overlay_progress:Cell<f32>,overlay_shown:Cell<bool>,
    all_apps_icon_size:Cell<i32>,
    layout_transition:RefCell<Option<native_layout_transition_client::LayoutTransitionMember>>,
    first_page_pinned_item:RefCell<Option<ViewMember>>,
    workspace_fade_adjacent:Cell<bool>,unlock_wallpaper_on_layout:Cell<bool>,
    wallpaper_manager:RefCell<Option<native_wallpaper_manager_client::WallpaperManagerBinding>>,
    wallpaper_offset:RefCell<Option<Arc<crate::util::wallpaper_offset_interpolator::WallpaperOffsetInterpolator>>>,
    state_animation:RefCell<Option<Rc<crate::workspace_state_transition_animation::WorkspaceStateTransitionAnimation>>>,
    // Launcher owns its DragController, whose drop-target list holds this Workspace;
    // the Workspace edge back to it is weak (Java mDragController under GC).
    drag_controller:RefCell<Option<std::rc::Weak<crate::dragndrop::launcher_drag_controller::LauncherDragController>>>,
    spring_loaded_drag_controller:RefCell<Option<Rc<crate::dragndrop::spring_loaded_drag_controller::SpringLoadedDragController>>>,
    reorder_alarm:RefCell<Option<crate::alarm::Alarm>>,
    stats_log_manager:RefCell<Option<Arc<crate::logging::stats_log_manager::StatsLogManager>>>,
    strip_screens_on_page_stop_moving:Cell<bool>,
    is_switching_state:Cell<bool>,children_layers_enabled:Cell<bool>,force_draw_adjacent_pages:Cell<bool>,
    transition_progress:Cell<f32>,touch_down:Cell<[f32;2]>,event_over_pinned:Cell<bool>,temp_xy:Cell<[i32;2]>,
}
pub(crate) static CLASS: native_view_client::ViewClass<Workspace> = native_view_client::ViewClass::new();

impl DeclaredClass for Workspace {
    const NAME: &'static str = "com.android.launcher3.Workspace";
    const VIEW_CLASS: &'static native_view_client::ViewClass<Self> = &CLASS;
}

impl Workspace{
    pub(crate) fn is_on_default_page(&self) -> bool {
        self.paged.next_page() == 0
    }

    pub(crate) fn is_finished_switching_state(&self) -> bool {
        !self.is_switching_state.get() || self.transition_progress.get() > 0.5
    }

    pub(crate) fn is_switching_state(&self) -> bool { self.is_switching_state.get() }

    /// Original Workspace.onTouch listener on its actual CellLayout child.
    pub(crate) fn should_consume_child_touch(&self,view:&View,child:&View)->Result<bool,CallbackFailure>{
        if !self.activity()?.state_manager()?.state().workspace_icons_can_be_dragged()?{return Ok(true);}
        Ok(!self.workspace_in_modal_state()?&&!self.paged.is_visible(view, self, child)?)
    }
    pub(crate) fn set_pivot_to_scale_with_self(view:&View,sibling:&View)->Result<(),CallbackFailure>{
        // Original Y setter precedes every X getter/setter. The source is
        // the same actual View transforms/bounds, not DeviceProfile geometry.
        let pivot=view.pivot_y()?+view.bounds()?[1] as f32
            -sibling.bounds()?[1] as f32-sibling.translation_y()?;
        sibling.set_pivot_y(pivot)?;
        let pivot=view.pivot_x()?+view.bounds()?[0] as f32
            -sibling.bounds()?[0] as f32-sibling.translation_x()?;
        sibling.set_pivot_x(pivot)
    }
    pub(crate) unsafe fn set_state(&self,state:crate::launcher_state::LauncherState)->Result<(),CallbackFailure>{
        let animation=self.state_animation.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { animation.set_state(state) }
    }
    pub(crate) unsafe fn animate_state(&self, state: crate::launcher_state::LauncherState,
        config: &crate::states::state_animation_config::StateAnimationConfig,
        pending: &mut crate::anim::pending_animation::PendingAnimation) -> Result<(), CallbackFailure> {
        let animation = self.state_animation.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { animation.animate_state(state, config, pending) }
    }
    /// Original setup occurs after XML inflation and before first screen
    /// insertion. It constructs the real private Alarm before assigning drag.
    pub fn setup(&self,view:&View,drag:&Rc<crate::dragndrop::launcher_drag_controller::LauncherDragController>)
        ->Result<(),CallbackFailure>{
        let spring=crate::dragndrop::spring_loaded_drag_controller::SpringLoadedDragController::new(&self.activity()?)?;
        let old=self.spring_loaded_drag_controller.replace(Some(spring));drop(old);
        let old=self.drag_controller.replace(Some(Rc::downgrade(drag)));drop(old);
        self.update_children_layers_enabled(view)
    }
    fn workspace_in_modal_state(&self)->Result<bool,CallbackFailure>{
        Ok(!self.activity()?.is_in_state(crate::launcher_state::LauncherState::Normal)?)
    }
    fn update_children_layers_enabled(&self,view:&View)->Result<(),CallbackFailure>{
        let enabled=self.is_switching_state.get()||self.paged.is_page_in_transition();
        if enabled!=self.children_layers_enabled.get(){
            self.children_layers_enabled.set(enabled);
            if enabled{self.enable_hw_layers_on_visible_pages(view)?;}
            else{let mut index=0;while index<view.child_count()?{
                let child=view.child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let child = cast_declared_view::<CellLayout>(&child)?;
                child.fields().enable_hardware_layer(child.view(), false)?;
                index+=1;
            }}
        }Ok(())
    }
    fn enable_hw_layers_on_visible_pages(&self,view:&View)->Result<(),CallbackFailure>{
        if !self.children_layers_enabled.get(){return Ok(());}
        let count=view.child_count()?;let [mut left,mut right]=self.paged.visible_children_range(view)?;
        if self.force_draw_adjacent_pages.get(){
            left=self.paged.current_page().wrapping_sub(1).min(right).max(0);
            right=self.paged.current_page().wrapping_add(1).min(view.child_count()?.wrapping_sub(1)).max(left);
        }
        if left==right{if right<count.wrapping_sub(1){right=right.wrapping_add(1);}else if left>0{left=left.wrapping_sub(1);}}
        for index in 0..count{
            let child=view.child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let child = cast_declared_view::<CellLayout>(&child)?;
            child.fields().enable_hardware_layer(child.view(), left <= index && index <= right)?;
        }Ok(())
    }
    fn notify_page_switch(&self, _view: &View, previous: i32) -> Result<(), CallbackFailure> {
        self.paged.notify_page_switch_listener()?;
        let current = self.paged.current_page();
        if previous != current {
            self.activity()?.stats_log_manager()?.log_workspace_page_swipe(previous, current)?;
        }
        Ok(())
    }
    pub(crate) unsafe fn on_scroll_changed(&self,view:&View)->Result<(),CallbackFailure>{
        self.paged.on_scroll_changed(view,self)?;
        let switching=self.is_switching_state.get()
            &&self.activity()?.state_manager()?.current_stable_state()!=crate::launcher_state::LauncherState::Hint;
        let transitioning=if switching{true}else{
            match native_layout_transition_client::LayoutTransition::for_view(view)?{
                Some(transition)=>transition.is_running()?,None=>false,
            }
        };
        if !transitioning{unsafe { self.show_page_indicator_at_current_scroll(view) }?;}
        self.update_page_alpha_values(view)?;unsafe { self.update_page_scroll_values(view) }?;
        self.enable_hw_layers_on_visible_pages(view)?;
        Ok(())
    }
    fn page_end_transition(&self,view:&View)->Result<(),CallbackFailure>{
        // PagedView's superclass accessibility/callback path precedes these
        // Workspace operations. It must not be replaced by its current field.
        self.paged.on_page_end_transition(view)?;
        self.update_children_layers_enabled(view)?;
        let drag=self.drag_controller.borrow().as_ref().and_then(std::rc::Weak::upgrade).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if drag.is_dragging()&&self.workspace_in_modal_state()?{drag.force_touch_move()?;}
        if self.strip_screens_on_page_stop_moving.get(){
            return Err(crate::boundary("Workspace selected stripEmptyScreens on page stop is not paired"));
        }
        self.activity()?.on_page_end_transition();Ok(())
    }
    /// Original final StatsLogManager assignment on the XML incoming Context.
    fn initialize_stats_log_manager(&self,context:&native_view_client::ConstructorContext)
        ->Result<(),CallbackFailure>{
        let activity=self.activity()?;
        let manager=crate::logging::stats_log_manager::StatsLogManager::new_instance(context,activity.application_context())?;
        let old=self.stats_log_manager.replace(Some(manager));drop(old);Ok(())
    }
    /// Same constructor-issued inward backedge for a real APP listener field;
    /// not a public escaping WeakReference substitute.
    pub(crate) fn original_view_binding(&self) -> Result<ViewWeak<Workspace>, CallbackFailure>{
        self.original_view.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(crate) fn on_view_added(&self,view:&View,child:&native_view_client::ScopedViewResult<'_>)->Result<(),CallbackFailure>{
        // Hotseat has the original embedded CellLayout state on its own declaration.
        if let Some(cell) = crate::cell_layout::CLASS.borrow(child)? {
            cell.fields().set_on_intercept_touch_listener(self.original_view_binding()?);
        } else if let Some(hotseat) = crate::hotseat::CLASS.borrow(child)? {
            hotseat.fields().cell.set_on_intercept_touch_listener(self.original_view_binding()?);
        } else {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"A Workspace can only have CellLayout children.".to_utf16_vec())));
        }
        child.view().set_important_for_accessibility(2)?;
        self.paged.on_view_added(view,self)
    }
    pub(crate) fn on_view_removed(&self,view:&View)->Result<(),CallbackFailure>{
        let same=self.original_view.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // The original lambda captures `this` only in this same PagedView field.
        // It never escapes that object; invocation has the actual outer View
        // root from onLayout/onViewRemoved, not a weak public replacement.
        self.paged.on_view_removed(view,self,Rc::new(move||{
            let workspace = same.upgrade_on_owner()?;
            workspace.fields().paged.validate_current_page_after_remove(workspace.view(), workspace.fields())
        }))
    }
    pub(crate) fn activity(&self)->Result<Rc<Launcher>,CallbackFailure>{
        self.activity.borrow().as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .upgrade().ok_or_else(||crate::boundary("Workspace escaped its complete original Activity source"))
    }
    
    pub fn screen_order(&self)->Result<Arc<pages::ScreenOrder>,CallbackFailure>{
        self.screen_order.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn screens(&self)->Result<Rc<IntSparseArrayMap<CellLayout>>,CallbackFailure>{
        self.screens.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub fn screen_with_id(&self,id:i32)->Result<Option<OwnedView<CellLayout>>,CallbackFailure>{self.screens()?.get(id)}
    pub fn page_index_for_screen_id(&self,id:i32)->Result<i32,CallbackFailure>{self.screen_order()?.index_of(id)}
    pub fn init_parent_views(&self, view: &View, parent: &native_view_client::ViewMember<crate::dragndrop::drag_layer::DragLayer>,
        parent_source: Option<&ViewResult>) -> Result<(), CallbackFailure> {
        if let Some(source) = parent_source {
            if let Some(parent) = parent.borrow_in_source(source)? {
                return self.paged.init_parent_views(view, parent.view(), self);
            }
        }
        let parent = parent.acquire(&view.owner())?;
        self.paged.init_parent_views(view, parent.view(), self)
    }
    pub unsafe fn show_page_indicator_at_current_scroll(&self,view:&View)->Result<(),CallbackFailure>{
        if let Some(indicator)=self.paged.page_indicator(){
            let current=view.scroll()?[0];let total=self.paged.compute_max_scroll(view)?;
            unsafe { indicator.set_scroll(current,total) }?;
        }Ok(())
    }
    fn enable_layout_transitions(&self,view:&View)->Result<(),CallbackFailure>{
        let transition=self.layout_transition.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        transition.set_on(view)
    }
    fn disable_layout_transitions(&self,view:&View)->Result<(),CallbackFailure>{
        native_layout_transition_client::LayoutTransition::set_on(view,None)
    }
    pub unsafe fn remove_all_workspace_screens(&self,view:&View)->Result<(),CallbackFailure>{
        self.disable_layout_transitions(view)?;
        if let Some(pinned)=self.first_page_pinned_item.borrow().clone(){
            let pinned=pinned.rooted()?;
            pinned.view().parent()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.remove_view(Some(pinned.view()))?;
        }
        unsafe { self.remove_folder_listeners(view) }?;
        view.remove_all_views()?;
        self.screen_order()?.clear();
        self.screens()?.clear();
        let token=crate::image::class_fields()?.workspace_fields.deferred_widget_refresh_class();
        self.activity()?.handler.remove_callbacks_and_messages(Some(token)).map_err(CallbackFailure::new)?;
        unsafe { self.bind_and_init_first_workspace_screen(view) }?;
        self.enable_layout_transitions(view)
    }
    /// Original setInsets edits this same View, its inherited Rect and the
    /// real indicator LayoutParams in order. Storage loans end before UI calls.
    unsafe fn apply_insets(&self,view:&View,insets:[i32;4])->Result<(),CallbackFailure>{
        let profile=self.activity()?.device_profile()?;
        self.workspace_fade_adjacent.set(profile.should_fade_adjacent_workspace_screens());
        let padding=profile.layout().workspace_padding;
        view.set_padding(padding)?;self.paged.insets.set(insets);
        if self.workspace_fade_adjacent.get(){self.paged.set_page_spacing(view,profile.edge_margin_px)?;}
        else{
            let max_insets=insets[0].max(insets[2]);
            let max_padding=profile.edge_margin_px.max(padding[0].wrapping_add(1));
            self.paged.set_page_spacing(view,max_insets.max(max_padding))?;
        }
        self.update_cell_layout_padding(None)?;
        unsafe { self.update_workspace_widget_sizes() }?;
        self.set_page_indicator_inset()
    }
    fn set_page_indicator_inset(&self)->Result<(),CallbackFailure>{
        let profile=self.activity()?.device_profile()?;
        let indicator=self.paged.page_indicator().ok_or_else(native_throwable_sdk::null_pointer_failure)?.rooted()?;
        let params=indicator.view().layout_params()?;
        // Check the actual FrameLayout.LayoutParams before the following
        // grid-field reads, preserving the original cast/null dereference.
        if let Some(params)=&params{native_frame_layout_client::FrameLayout::layout_params_gravity(params)?;}
        let padding=profile.layout().workspace_padding;
        let params=params.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut margins=params.margins()?;
        if profile.is_vertical_bar_layout(){
            margins[0]=padding[0].wrapping_add(profile.layout().workspace_cell_padding_x_px);
            margins[2]=padding[2].wrapping_add(profile.layout().workspace_cell_padding_x_px);
            margins[3]=padding[3];params.set_margin_fields(margins)?;
        }else{
            // Preserve the chained rightMargin then leftMargin assignment.
            margins[2]=0;margins[0]=0;params.set_margin_fields(margins)?;
            native_frame_layout_client::FrameLayout::set_layout_params_gravity(&params,1|80)?;
            margins[3]=profile.layout().hotseat_bar_size_px;params.set_margin_fields(margins)?;
        }
        indicator.view().set_layout_params(Some(&params))
    }
    unsafe fn update_workspace_widget_sizes(&self)->Result<(),CallbackFailure>{
        let count=self.screen_order()?.size();let mut index=0;
        while index<count{
            let id=self.screen_order()?.get(index)?;
            let screen=self.screens()?.get(id)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            screen.fields().shortcuts_read(screen.view()).with_result_fields(|_,children|{
                let child_count=children.view().child_count()?;let mut child_index=0;
                while child_index<child_count{
                    if let Some(child)=children.view().child_at(child_index)?{
                        if crate::views::declared_view::is_launcher_app_widget_host(&child)?{
                            if let Some(tag)=child.view().tag()?{
                                if matches!(crate::model_item_tag::read(&tag),Some(crate::model::data::item_info_ref::ItemInfoRef::Widget(_))){
                                    return Err(crate::boundary("Workspace selected HostView WidgetSizes.updateWidgetSizeRanges is unpaired"));
                                }
                            }
                        }
                    }
                    child_index=child_index.wrapping_add(1);
                }Ok(())
            })?;
            index=index.wrapping_add(1);
        }Ok(())
    }
    pub fn panel_count(&self)->Result<i32,CallbackFailure>{
        let activity=self.activity()?;
        // Original FOLDABLE_SINGLE_PAGE is evaluated before the real profile.
        if !crate::config::feature_flags::FeatureFlags::foldable_single_page(activity.application_context())?
            &&activity.device_profile()?.is_two_panels{Ok(2)}else{Ok(1)}
    }
    pub fn set_current_page(&self,view:&View,page:i32,previous:i32)->Result<(),CallbackFailure>{
        self.paged.set_current_page(view,self,page,previous)
    }
    pub(crate) fn measure(&self,view:&View,width:i32,height:i32)->Result<(),CallbackFailure>{
        self.paged.measure(view,width,height,self.panel_count()?)
    }
    pub(crate) fn compute_scroll(&self,view:&View)->Result<(),CallbackFailure>{
        self.paged.compute_scroll(view,self)?;self.wallpaper()?.sync_with_scroll()
    }
    pub(crate) unsafe fn layout(&self,view:&View)->Result<(),CallbackFailure>{
        if self.unlock_wallpaper_on_layout.get(){
            self.wallpaper()?.set_lock_to_default_page(false);self.unlock_wallpaper_on_layout.set(false);
        }
        if self.paged.is_first_layout()&&self.paged.current_page()>=0&&self.paged.current_page()<view.child_count()?{
            self.wallpaper()?.sync_with_scroll()?;self.wallpaper()?.jump_to_final()?;
        }
        unsafe { self.paged.layout(view,self,&|_,_|0) }?;
        self.update_page_alpha_values(view)
    }
    fn wallpaper(&self)->Result<Arc<crate::util::wallpaper_offset_interpolator::WallpaperOffsetInterpolator>,CallbackFailure>{
        self.wallpaper_offset.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(crate) fn has_extra_empty_screens(&self,view:&View)->Result<bool,CallbackFailure>{
        Ok(self.screens()?.contains_key(pages::EXTRA_EMPTY_SCREEN_ID)
            &&view.child_count()?>self.panel_count()?
            &&(self.panel_count()?==1||self.screens()?.contains_key(pages::EXTRA_EMPTY_SCREEN_SECOND_ID)))
    }
    pub fn lock_wallpaper_to_default_page(&self)->Result<(),CallbackFailure>{
        self.wallpaper()?.set_lock_to_default_page(true);Ok(())
    }
    pub fn unlock_wallpaper_from_default_page_on_next_layout(&self,view:&View)->Result<(),CallbackFailure>{
        let locked=self.wallpaper()?.is_locked_to_default_page();
        if locked{self.unlock_wallpaper_on_layout.set(true);view.request_layout()?;}Ok(())
    }
    fn update_page_alpha_values(&self,view:&View)->Result<(),CallbackFailure>{
        if !self.workspace_in_modal_state()?&&!self.is_switching_state.get()
            &&!self.drag_controller.borrow().as_ref().and_then(std::rc::Weak::upgrade).ok_or_else(native_throwable_sdk::null_pointer_failure)?.is_dragging(){
            let center=view.scroll()?[0].wrapping_add(view.measured_size()?[0]/2);
            let mut index=0;
            while index<view.child_count()?{
                if let Some(child)=view.child_at(index)?{
                    let child = cast_declared_view::<CellLayout>(&child)?;
                    let progress = self.paged.scroll_progress(view, self, center, child.view(), index)?;
                    let alpha = 1.0 - native_java_math_sdk::abs_float(progress);
                    child.fields().shortcuts_read(child.view()).with_result_fields(|_, items| {
                        if self.workspace_fade_adjacent.get() { items.view().set_alpha(alpha) }
                        else { items.view().set_important_for_accessibility(if alpha > 0.0 { 0 } else { 4 }) }
                    })?;
                }
                index=index.wrapping_add(1);
            }
        }Ok(())
    }
    pub(crate) unsafe fn update_page_scroll_values(&self,view:&View)->Result<(),CallbackFailure>{
        let center=view.scroll()?[0].wrapping_add(view.measured_size()?[0]/2);
        let mut index=0;
        while index<view.child_count()?{
            if let Some(child)=view.child_at(index)?{
                let child = cast_declared_view::<CellLayout>(&child)?;
                let progress = self.paged.scroll_progress(view, self, center, child.view(), index)?;
                unsafe { child.fields().set_scroll_progress(child.view(), progress, self) }?;
            }
            index=index.wrapping_add(1);
        }Ok(())
    }
    /// Match the live Launcher field against this already borrowed Workspace.
    pub(crate) fn is_current_member(&self, member: &ViewMember<Self>) -> bool {
        self.original_view.borrow().as_ref().is_some_and(|current|
            current.identity() == member.identity())
    }

    pub(crate) fn update_cell_layout_padding(&self,source:Option<&ViewResult>)->Result<(),CallbackFailure>{
        let padding=self.activity()?.device_profile()?.layout().cell_layout_padding_px;
        self.screens()?.for_each(source, |value| value.view().set_padding(padding))
    }
}
impl PagedViewHost for Workspace{
    fn panel_count(&self)->Result<i32,CallbackFailure>{self.panel_count()}
    fn is_workspace(&self)->bool{true}
    fn original_simple_class_name(&self)->&str{"Workspace"}
    fn notify_page_switch_listener(&self,view:&View,previous:i32)->Result<(),CallbackFailure>{
        self.notify_page_switch(view,previous)
    }
    fn on_page_end_transition(&self,view:&View)->Result<(),CallbackFailure>{self.page_end_transition(view)}
    fn on_page_begin_transition(&self,view:&View)->Result<(),CallbackFailure>{self.update_children_layers_enabled(view)}
    fn can_announce_page(&self,_view:&View)->Result<bool,CallbackFailure>{Ok(self.overlay_progress.get().to_bits()==0)}
    fn update_dragged_on_down(&self,view:&View,event:native_motion_event_client::BorrowedMotionEvent<'_>)
        ->Result<(),CallbackFailure>{self.update_touch_down(view,event)}
    fn determine_scrolling_start(&self,view:&View,event:native_motion_event_client::BorrowedMotionEvent<'_>)
        ->Result<(),CallbackFailure>{self.determine_touch_scroll(view,event)}
    fn defer_scroll_action(&self,view:&View,action:crate::paged_view::ScrollAction)->Result<(),CallbackFailure>{
        let same=self.original_view.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // Private same-owner Runnable: the executing onLayout/onTouch receiver
        // supplies its lifetime. Do not close a strong self->callback->self cycle.
        self.paged.run_on_page_scrolls_initialized(view,Rc::new(move||{
            let workspace = same.upgrade_on_owner()?;
            workspace.fields().paged.run_scroll_action(workspace.view(), workspace.fields(), action)
        }))
    }
}
