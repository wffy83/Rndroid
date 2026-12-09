// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original HotseatPredictionController's cold registration, same-item bind
//! and queued hierarchy refill. Prediction/drag interaction is not fabricated.
use crate::{launcher::Launcher,hotseat::Hotseat,device_profile::DeviceProfile,
    cell_layout::DelegatedCellDrawing,
    model::{bg_data_model::FixedContainerItems, data::{item_info_ref::ItemInfoRef,
        workspace_item_info::WorkspaceItemInfo}}};
use native_activity_client::ActivitySource;
use native_value_animator_client::{AnimationListener, AnimatorSet, AnimatorSetListener};
use native_handler_runtime::RunnableAction;
use native_handler_runtime::{CallbackFailure,CallbackToken};
use native_view_client::{HierarchyAction, View, ViewMember, ViewResult};
use std::{cell::{Cell,RefCell},rc::{Rc,Weak},sync::{Arc,Mutex}};
type Result<T>=std::result::Result<T,CallbackFailure>;
const NAME:&str="com.android.launcher3.hybridhotseat.HotseatPredictionController";
const UPDATE_PAUSED:i32=1;const FILL_IN_PROGRESS:i32=4;
#[repr(C)]
pub struct HotseatPredictionController{
    declaring_name:&'static str,launcher:Weak<Launcher>,same:Weak<Self>,
    source:ActivitySource,
    hotseat:RefCell<Option<ViewMember<Hotseat>>>,count:Cell<i32>,
    update:once_cell::unsync::OnceCell<Rc<UpdateFill>>,
    predicted:RefCell<Vec<ItemInfoRef>>,
    icon_remove_animators:RefCell<Option<native_value_animator_client::AnimatorSet>>,
    pause_flags:Cell<i32>,outlines:RefCell<Vec<Rc<dyn DelegatedCellDrawing>>>,
    enable_long_press_tip:Cell<bool>,long_click:once_cell::unsync::OnceCell<Rc<PredictionLongClick>>,
}
impl HotseatPredictionController{
    pub unsafe fn new(launcher:&Rc<Launcher>)->Result<Rc<Self>>{
        let source=launcher.activity_source()?;
        let this=Rc::new_cyclic(|same|Self{declaring_name:NAME,launcher:Rc::downgrade(launcher),same:same.clone(),source,
            hotseat:RefCell::new(None),count:Cell::new(0),update:once_cell::unsync::OnceCell::new(),predicted:RefCell::new(Vec::new()),
            icon_remove_animators:RefCell::new(None),pause_flags:Cell::new(0),outlines:RefCell::new(Vec::new()),
            enable_long_press_tip:Cell::new(true),long_click:once_cell::unsync::OnceCell::new()});
        this.update.set(Rc::new(UpdateFill{controller:Rc::downgrade(&this),token:CallbackToken::new()}))
            .unwrap_or_else(|_|unreachable!("original final update runnable"));
        this.long_click.set(Rc::new(PredictionLongClick{controller:Rc::downgrade(&this)}))
            .unwrap_or_else(|_|unreachable!("original final long-click listener"));
        // Original constructor stores getHotseat before reading the live DP.
        let hotseat=launcher.hotseat().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let old=this.hotseat.replace(Some(hotseat.clone()));drop(old);
        this.count.set(launcher.device_profile()?.num_shown_hotseat_icons());
        // These stores are the actual original this allocation in the two
        // lists, not an anonymous callback or a same-Activity View substitute.
        launcher.drag_controller()?.add_hotseat_prediction_listener(&this)?;
        launcher.add_on_device_profile_change_listener(&crate::views::activity_context::DeviceProfileListener::for_hotseat(&this))?;
        let shortcuts = hotseat.acquire_on_owner()?.fields().cell.shortcuts()?;
        // Launcher owns the controller and the Hotseat owns its listener.
        let listener = Rc::new(HierarchyListener { controller: this.same.clone() });
        shortcuts.rooted()?.view().set_hierarchy_action(Some(listener))?;
        Ok(this)
    }
    fn activity(&self)->Result<Rc<Launcher>>{self.launcher.upgrade().ok_or_else(||crate::boundary("same rooted Hotseat controller Activity required"))}
    fn same(&self)->Result<Rc<Self>>{self.same.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)}
    pub fn original_activity_source(&self)->&ActivitySource{&self.source}
    pub fn source(&self)->&ActivitySource{&self.source}
    fn hotseat(&self)->Result<ViewMember<Hotseat>>{self.hotseat.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)}
    pub fn has_predictions(&self)->bool{!self.predicted.borrow().is_empty()}
    pub fn enable_hotseat_edu(&self,enabled:bool){self.enable_long_press_tip.set(enabled);}
    pub fn on_device_profile_changed(&self,profile:&Arc<DeviceProfile>)->Result<()>{self.count.set(profile.num_shown_hotseat_icons());Ok(())}
    pub fn destroy(&self)->Result<()>{
        self.activity()?.remove_on_device_profile_change_listener(
            &crate::views::activity_context::DeviceProfileListener::for_hotseat(&self.same()?))
    }
    pub fn prediction_long_click_listener(&self) -> Result<native_view_client::LongClickListener> {
        let value = self.long_click.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(native_view_client::LongClickListener::new(value.clone(), None).with_activity(self.source.field_source()))
    }
    pub fn on_hotseat_hierarchy_changed(&self)->Result<()>{
        let launcher=self.activity()?;
        if self.pause_flags.get()==0&&!launcher.is_workspace_loading(){
            let executors=crate::image::class_fields()?.executors(launcher.application_context())?;
            let runnable = self.update.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let handler = executors.main.handler();
            handler.remove_callbacks(runnable.token, None);
            let source = self.source.rooted_shared()?;
            let _accepted = handler.post_delayed_local(runnable.clone(), runnable.token, 0, &source)?;
        }Ok(())
    }
    fn update_fill_if_not_loading(&self)->Result<()>{
        if self.pause_flags.get()==0&&!self.activity()?.is_workspace_loading(){self.fill_gaps(true)?;}Ok(())
    }
    pub fn set_pause_ui_update(&self,paused:bool)->Result<()>{
        self.pause_flags.set(if paused{self.pause_flags.get()|UPDATE_PAUSED}else{self.pause_flags.get()&!UPDATE_PAUSED});
        if !paused{self.fill_gaps(false)?;}Ok(())
    }
    pub fn set_predicted_items(&self,items:&FixedContainerItems)->Result<()>{
        if !items.items.is_empty(){return Err(crate::boundary("nonempty restored/positive hotseat predictions are outside current selected input"));}
        let retired = self.predicted.replace(items.items.to_vec());
        drop(retired);
        if !self.has_predictions() { super::hotseat_restore_helper::restore_backup(&self.activity()?)?; }
        self.fill_gaps(false)
    }
    fn fill_gaps(&self,animate:bool)->Result<()>{
        if self.pause_flags.get()!=0{return Ok(());}
        let new_items = Vec::new();
        if self.icon_remove_animators.borrow().as_ref().map(|same|same.is_running()).transpose()?.unwrap_or(false){
            return Err(crate::boundary("selected active predicted-icon removal success callback is unpaired"));
        }
        self.pause_flags.set(self.pause_flags.get()|FILL_IN_PROGRESS);
        let hotseat=self.hotseat()?;
        for rank in 0..self.count.get(){
            let child = {
                let hotseat = hotseat.acquire_on_owner()?;
                let fields = hotseat.fields();
                fields.cell.child_at_cell(fields.cell_x_from_order(rank), fields.cell_y_from_order(rank))?
            };
            if child.is_some()&&!unsafe { is_predicted_icon(child.as_ref()) }?{continue;}
            if !self.has_predictions(){
                if unsafe { is_predicted_icon(child.as_ref()) }?{return Err(crate::boundary("selected retired PredictedAppIcon removal is unpaired"));}
                continue;
            }
            return Err(crate::boundary("positive hotseat prediction icon update/bind is unpaired"));
        }
        self.bind_items(&new_items,animate)?;
        // Original code has no finally: failure leaves FILL_IN_PROGRESS set.
        self.pause_flags.set(self.pause_flags.get()&!FILL_IN_PROGRESS);Ok(())
    }
    fn bind_items(&self,items:&[Arc<Mutex<WorkspaceItemInfo>>],animate:bool)->Result<()>{
        let animation = AnimatorSet::new()?;
        if !items.is_empty(){return Err(crate::boundary("positive PredictedAppIcon createIcon branch is unpaired"));}
        if animate{
            // This is the original new RunnableSuccessListener, with its real
            // strong this::removeOutlineDrawings target, not another owner.
            let success=Rc::new(Success{controller:self.same()?,cancelled:Cell::new(false)});
            let listener = AnimatorSetListener::local(success);
            animation.add_listener(&listener)?;animation.start()?;
        }else{self.remove_outline_drawings()?;}Ok(())
    }
    fn remove_outline_drawings(&self)->Result<()>{
        if self.outlines.borrow().is_empty(){return Ok(());}
        Err(crate::boundary("nonempty predicted outline drawings are outside cold bind"))
    }
    pub fn on_model_items_removed(&self,_matcher:&crate::util::item_info_matcher::ItemInfoMatcher)->Result<()>{
        if self.has_predictions(){return Err(crate::boundary("nonempty hotseat prediction removeIf is unpaired"));}Ok(())
    }
}
// This is only the original instanceof declaration proof. It is never
// constructed, reinterpreted as fields or substituted for PredictedAppIcon.
struct PredictedIconDeclaration;
static PREDICTED_ICON_CLASS: native_view_client::ViewClass<PredictedIconDeclaration> =
    native_view_client::ViewClass::new();
unsafe fn is_predicted_icon(view:Option<&ViewResult>)->Result<bool>{
    let Some(view)=view else{return Ok(false);};
    if PREDICTED_ICON_CLASS.borrow(view)?.is_none() { return Ok(false); }
    let tag=view.view().tag()?;let item=tag.as_ref().and_then(crate::model_item_tag::read);
    Ok(match item{Some(crate::model::data::item_info_ref::ItemInfoRef::Workspace(item))=>
        item.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon_info.info.container== -103,_=>false})
}
struct UpdateFill{controller:Weak<HotseatPredictionController>,token:CallbackToken}
struct HierarchyListener{controller:Weak<HotseatPredictionController>}
struct PredictionLongClick{controller:Weak<HotseatPredictionController>}
struct Success{controller:Rc<HotseatPredictionController>,cancelled:Cell<bool>}
impl HierarchyAction for HierarchyListener {
    fn child_changed(&self, _parent: &View<'_>, _child: &View<'_>, _added: bool) -> Result<()> {
        if let Some(controller) = self.controller.upgrade() {
            controller.on_hotseat_hierarchy_changed()?;
        }
        Ok(())
    }
}
impl RunnableAction for UpdateFill {
    fn run(&self) -> Result<()> {
        self.controller.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.update_fill_if_not_loading()
    }
}
impl native_view_client::LongClickAction for PredictionLongClick {
    fn long_click(&self, _view: &native_view_client::ScopedViewResult<'_>) -> Result<bool> {
        let controller = self.controller.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let _original_tip_enabled = controller.enable_long_press_tip.get();
        Err(crate::boundary("selected prediction long-click interaction is outside cold Hotseat binding"))
    }
}
impl AnimationListener<AnimatorSet> for Success {
    fn cancel(&self, _: &AnimatorSet) -> Result<()> {
        self.cancelled.set(true);
        Ok(())
    }

    fn end(&self, _: &AnimatorSet) -> Result<()> {
        if !self.cancelled.get() {
            self.controller.remove_outline_drawings()?;
        }
        Ok(())
    }
}
