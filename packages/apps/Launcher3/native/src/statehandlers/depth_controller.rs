// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DepthController's same state property and three callback objects.
//! Synchronous callbacks accept the same Activity at use; blur registrations
//! explicitly own their controller and Activity through queued calls and errors.
use crate::{launcher::Launcher,launcher_state::LauncherState,
    quickstep::util::base_depth_controller::BaseDepthController,
    util::multi_property_factory::OriginalFloatPropertyTarget};
use native_activity_client::ActivitySource;
use native_application_abi::Reference;
use native_handler_runtime::{CallbackFailure,CallbackToken};
use native_view_client::{AttachAction, AttachListener, DrawAction, MainValueFactory, View};
use std::{cell::{Cell,RefCell},rc::{Rc,Weak}};
type Result<T>=std::result::Result<T,CallbackFailure>;
pub struct DepthController{
    base:BaseDepthController,same:Weak<Self>,source:ActivitySource,factory:MainValueFactory,
    ignore_multi_window:Cell<bool>,
    draw:once_cell::unsync::OnceCell<Rc<MethodCallback>>,
    blur:once_cell::unsync::OnceCell<Rc<MethodCallback>>,
    opaque_callback:crate::views::scrim_view::OpaquenessCallback,
    attach:RefCell<Option<Rc<MethodCallback>>>,
}
impl DepthController{
    pub fn new(launcher:&Rc<Launcher>)->Result<Rc<Self>>{
        let base=BaseDepthController::new(launcher)?;
        let source=launcher.activity_source()?;
        let factory=crate::image::class_fields()?.main_value_factory();
        let this=Rc::new_cyclic(|same| {
            let opaque = MethodCallback { target: same.clone() };
            Self { base,same:same.clone(),source,factory,
                ignore_multi_window:Cell::new(false),draw:once_cell::unsync::OnceCell::new(),
                blur:once_cell::unsync::OnceCell::new(),
                opaque_callback: Rc::new(move || opaque.call(DepthController::apply_depth_and_blur)),
                attach:RefCell::new(None) }
        });
        let target:Rc<dyn OriginalFloatPropertyTarget>=this.clone();
        this.base.initialize_properties(Rc::downgrade(&target))?;
        for slot in [&this.draw,&this.blur]{
            slot.set(Rc::new(MethodCallback{target:Rc::downgrade(&this)}))
                .unwrap_or_else(|_|unreachable!("same original final method-reference field"));
        }
        Ok(this)
    }
    fn same(&self)->Result<Rc<Self>>{self.same.upgrade().ok_or_else(||crate::boundary("same DepthController retired"))}
    pub fn source(&self)->&ActivitySource{&self.source}
    pub fn on_multi_window_mode_changed(&self,_enabled:bool)->Result<()>{
        self.ignore_multi_window.set(true);
        Err(crate::boundary("Depth active multiwindow property animation is outside initial cold Home"))
    }
    fn draw_listener(&self) -> Result<Rc<MethodCallback>> {
        self.draw.get().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn attach_listener(&self) -> Result<AttachListener> {
        let callback = self.attach.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(AttachListener::new(callback, None))
    }
    pub fn set_activity_started(&self,started:bool)->Result<()>{
        let launcher=self.base.launcher()?;let drag=launcher.drag_layer()?.rooted()?;
        let observer=drag.view().view_tree_observer()?;
        if started{observer.add_draw_action(self.draw_listener()?, None, &[])?;}
        else{observer.remove_draw_action(self.draw_listener()?)?;self.set_surface(None)?;}
        Ok(())
    }
    fn launcher_draw(&self)->Result<()>{
        let launcher=self.base.launcher()?;let drag=launcher.drag_layer()?.rooted()?;
        let surface=drag.view().view_root_impl()?.map(|root|root.surface_control()).transpose()?;
        self.set_surface(surface)?;
        let task=Rc::new(RemoveDraw{controller:self.same()?,drag:drag.weak_binding()?,token:CallbackToken::new()});
        let _ = drag.view().post_local_in_source(task.clone(), task.token, &task.drag, &[])?;
        Ok(())
    }
    pub fn set_surface(&self,surface:Option<native_surface_control_sdk::SurfaceControl>)->Result<()>{
        if self.base.assign_surface(surface){self.apply_depth_and_blur()?;}Ok(())
    }
    /// Original BaseDepthController109: unconditional field assignment only.
    /// pauseBlurs/crossWindow/setDepth own their separate apply decisions.
    pub fn set_has_content_behind_launcher(&self,value:bool){
        self.base.assign_has_content_behind(value);
    }
    pub fn set_cross_window_blurs_enabled(&self,enabled:bool)->Result<()>{
        self.base.set_cross_window_blurs_enabled(enabled);self.apply_depth_and_blur()
    }
    pub fn apply_depth_and_blur(&self)->Result<()>{
        self.ensure_dependencies()?;
        if !self.base.apply()?{self.base.launcher()?.drag_layer()?.rooted()?.view()
            .view_tree_observer()?.add_draw_action(self.draw_listener()?, None, &[])?;}Ok(())
    }
    fn ensure_dependencies(&self)->Result<()>{
        let launcher=self.base.launcher()?;
        if let Some(root)=launcher.root_view_nullable(){
            if self.attach.borrow().is_none(){
                // The original field assignment precedes add; a registration
                // failure leaves that prefix, never rolls it back for retry.
                let old=self.attach.replace(Some(Rc::new(MethodCallback{target:self.same.clone()})));drop(old);
                let root=root.rooted()?;
                root.view().add_attach_listener(Some(&self.attach_listener()?))?;
                if root.view().is_attached_to_window()?{self.attached()?;}
            }
        }Ok(())
    }
    fn attached(&self)->Result<()>{
        let launcher=self.base.launcher()?;
        let listeners=native_cross_window_blur_listeners_client::CrossWindowBlurListeners::get_instance()?;
        let executor=launcher.base.main_executor()?;
        let registration = self.blur_listener()?;
        listeners.add_listener(Some(&executor),Some(&registration))?;
        launcher.scrim_view()?.acquire_on_owner()?.fields().add_opaqueness_listener(&self.opaque_callback)?;
        self.apply_depth_and_blur()
    }
    fn remove_secondary_listeners(&self)->Result<()>{
        native_cross_window_blur_listeners_client::CrossWindowBlurListeners::get_instance()?.remove_listener(Some(&self.blur_identity()?))?;
        self.base.launcher()?.scrim_view()?.acquire_on_owner()?.fields().remove_opaqueness_listener(&self.opaque_callback)
    }
    pub fn dispose(&self)->Result<()>{
        self.remove_secondary_listeners()?;
        if let Some(root)=self.base.launcher()?.root_view_nullable(){if self.attach.borrow().is_some(){
            root.rooted()?.view().remove_attach_listener(Some(&self.attach_listener()?))?;
            let old=self.attach.take();drop(old);
        }}Ok(())
    }
    fn blur_listener(&self) -> Result<native_cross_window_blur_listeners_client::Listener> {
        let callback = self.blur.get().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // Only the external registration owns this full capture. Keeping it in
        // Depth itself would form Activity -> Depth -> captured Activity.
        let capture = BlurRegistration { controller: self.same()?, _source: self.source.rooted()? };
        native_cross_window_blur_listeners_client::Listener::local(self.factory, callback, move |_, enabled| {
            capture.changed(enabled)
        })
    }
    fn blur_identity(&self)->Result<native_cross_window_blur_listeners_client::ListenerIdentity>{
        let callback=self.blur.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(native_cross_window_blur_listeners_client::ListenerIdentity::of_local(callback))
    }
}
impl OriginalFloatPropertyTarget for DepthController{
    unsafe fn set_original_property(&self,value:f32)->Result<()>{if self.base.assign_depth(value){self.apply_depth_and_blur()?;}Ok(())}
}
impl crate::statemanager::state_manager::StateHandler for DepthController{
    unsafe fn set_state(&self,state:LauncherState)->Result<()>{
        if self.ignore_multi_window.get(){return Ok(());}
        let launcher=self.base.launcher()?;
        let depth=state.depth(&launcher)?;
        unsafe { self.base.properties()?.set_value(0,depth) }?;
        if state==LauncherState::BackgroundApp{launcher.drag_layer()?.rooted()?.view().view_tree_observer()?.add_draw_action(self.draw_listener()?, None, &[])?;}
        Ok(())
    }
}

impl DepthController {
    pub(crate) unsafe fn animate_state(self: &Rc<Self>, state: LauncherState,
        config: &crate::states::state_animation_config::StateAnimationConfig,
        pending: &mut crate::anim::pending_animation::PendingAnimation) -> Result<()> {
        use crate::{anim::pending_animation::FloatTarget, states::state_animation_config::ANIM_DEPTH};
        if self.ignore_multi_window.get() {
            return Ok(());
        }
        let launcher = self.base.launcher()?;
        let target = state.depth(&launcher)?;
        let source = launcher.activity_source()?;
        let property = self.base.properties()?;
        let get = Rc::downgrade(self);
        let set = get.clone();
        let curve = config.interpolator(ANIM_DEPTH, &launcher.class_statics().interpolator_fields.linear());
        pending.set_float(FloatTarget::new(property as *const _ as usize,
            move || source.try_rooted().map(|root| root.is_some()),
            move || get.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.base.properties()?.value(0),
            move |value| unsafe { set.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.base.properties()?.set_value(0, value) }),
            "stateDepth", target, &curve)
    }
}
struct RemoveDraw{controller:Rc<DepthController>,drag:native_view_client::ViewWeak,token:CallbackToken}
// The same Activity source outlives release of the actual controller data.
struct BlurRegistration{controller:Rc<DepthController>,_source:Reference}
impl BlurRegistration {
    fn changed(&self, enabled: bool) -> Result<()> {
        self.controller.set_cross_window_blurs_enabled(enabled)
    }
}
struct MethodCallback{target:Weak<DepthController>}
impl MethodCallback{
    fn call(&self,call:impl FnOnce(&DepthController)->Result<()>)->Result<()>{
        let target=self.target.upgrade().ok_or_else(||crate::boundary("same Depth callback Activity source retired"))?;
        let _source=target.source.rooted()?;
        call(&target)
    }
}
impl DrawAction for MethodCallback {
    fn draw(&self) -> Result<()> {
        self.call(DepthController::launcher_draw)
    }
}
impl AttachAction for MethodCallback {
    fn attached(&self, _view: &View<'_>) -> Result<()> {
        self.call(DepthController::attached)
    }

    fn detached(&self, _view: &View<'_>) -> Result<()> {
        self.call(DepthController::remove_secondary_listeners)
    }
}
impl native_handler_runtime::RunnableAction for RemoveDraw {
    fn run(&self) -> Result<()> {
        self.drag.rooted()?.view().view_tree_observer()?.remove_draw_action(self.controller.draw_listener()?)
    }
}
