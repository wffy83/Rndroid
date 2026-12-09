// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ViewOnDrawExecutor: pending model binds wait for the real Workspace
//! onDraw AND load-animation completion, then run through original View.post.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::util::runnable_list::RunnableList;
use native_handler_runtime::{CallbackFailure,CallbackToken};
use native_view_client::{AttachAction, AttachListener, DrawAction, View, ViewResult, ViewWeak};
use std::{cell::{Cell,RefCell},rc::{Rc, Weak}};

type ClearCallback=Rc<dyn Fn(&Rc<ViewOnDrawExecutor>)->Result<(),CallbackFailure>>;
pub struct ViewOnDrawExecutor{
    same: Weak<Self>,
    tasks:Rc<RunnableList>,
    on_clear:RefCell<Option<ClearCallback>>,
    // Enclosing Workspace backedge only; Launcher's mWorkspace owns that View.
    // Observer/attach lists and posted Runnables own this executor.
    attached_view:RefCell<Option<ViewWeak>>,
    completed:Cell<bool>,
    load_animation_completed:Cell<bool>,
    first_draw_completed:Cell<bool>,
    cancelled:Cell<bool>,
    callback_token:CallbackToken,
}
impl ViewOnDrawExecutor{
    pub fn new(tasks:Rc<RunnableList>)->Result<Rc<Self>,CallbackFailure>{
        Ok(Rc::new_cyclic(|same| Self{same: same.clone(),tasks,on_clear:RefCell::new(None),attached_view:RefCell::new(None),
            completed:Cell::new(false),load_animation_completed:Cell::new(false),
            first_draw_completed:Cell::new(false),cancelled:Cell::new(false),
            callback_token:CallbackToken::new()}))
    }
    /// Same actual Launcher -> method-reference then Workspace evaluation.
    /// # Safety
    /// Original Launcher lifecycle/main owner and full Activity source are held.
    pub unsafe fn attach_to(self:&Rc<Self>,launcher:&Rc<crate::launcher::Launcher>)
        ->Result<(),CallbackFailure>{
        let owner=Rc::downgrade(launcher);
        let callback:ClearCallback=Rc::new(move|executor|{
            let owner=owner.upgrade().ok_or_else(||CallbackFailure::new(LostEnclosingLauncher))?;
            owner.clear_pending_executor(executor)
        });
        let old=self.on_clear.replace(Some(callback));drop(old);
        let workspace=launcher.workspace()?.rooted()?;
        let weak=workspace.weak_binding()?;
        let old=self.attached_view.replace(Some(weak));drop(old);
        let binding=self.attached()?;
        let listener = AttachListener::new(self.clone(), Some(&binding));
        workspace.view().add_attach_listener(Some(&listener))?;
        if workspace.view().is_attached_to_window()? { self.attach_observer()?; }
        Ok(())
    }
    fn attached(&self)->Result<ViewWeak,CallbackFailure>{
        self.attached_view.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn attached_root(&self)->Result<ViewResult,CallbackFailure>{self.attached()?.rooted()}
    fn attach_observer(self:&Rc<Self>)->Result<(),CallbackFailure>{
        if !self.completed.get(){
            let view=self.attached_root()?;
            let binding=self.attached()?;
            let name="com.android.launcher3.util.ViewOnDrawExecutor".to_utf16_vec();
            view.view().view_tree_observer()?.add_draw_action(self.clone(), Some(&binding), &name)?;
            view.view().root_view()?.view().invalidate()?;
        }
        Ok(())
    }
    fn post(self:&Rc<Self>)->Result<(),CallbackFailure>{
        let view=self.attached_root()?;
        let binding=self.attached()?;
        let name="com.android.launcher3.util.ViewOnDrawExecutor".to_utf16_vec();
        // Original ignores a false return from View.post.
        let _accepted = view.view().post_local_in_source(self.clone(), self.callback_token, &binding, &name)?;
        Ok(())
    }
    /// Original may run before attachTo: then only the original flag changes.
    pub fn on_load_animation_completed(self:&Rc<Self>)->Result<(),CallbackFailure>{
        self.load_animation_completed.set(true);
        if self.attached_view.borrow().is_some(){self.post()?;}
        Ok(())
    }
    unsafe fn run(self:&Rc<Self>)->Result<(),CallbackFailure>{
        if self.load_animation_completed.get()&&self.first_draw_completed.get()&&!self.completed.get(){
            unsafe { self.mark_completed() }?;
        }
        Ok(())
    }
    /// # Safety
    /// Actual main owner, same tasks and complete Launcher/View source.
    pub unsafe fn mark_completed(self:&Rc<Self>)->Result<(),CallbackFailure>{
        // Not finally: an original task failure leaves the original later
        // completed/listener-removal/clear-callback prefix unexecuted.
        if !self.cancelled.get(){self.tasks.execute_all_and_destroy()?;}
        self.completed.set(true);
        if self.attached_view.borrow().is_some(){
            let view = self.attached_root()?;
            view.view().view_tree_observer()?.remove_draw_action(self.clone())?;
            let listener = AttachListener::new(self.clone(), None);
            view.view().remove_attach_listener(Some(&listener))?;
        }
        let callback=self.on_clear.borrow().clone();
        if let Some(callback)=callback{callback(self)?;}
        Ok(())
    }
    /// Original cancellation does not execute or destroy pending tasks early.
    /// # Safety
    /// Same original Launcher/main owner with complete source through removal.
    pub unsafe fn cancel(self:&Rc<Self>)->Result<(),CallbackFailure>{
        self.cancelled.set(true);unsafe { self.mark_completed() }
    }
}
impl AttachAction for ViewOnDrawExecutor {
    fn attached(&self, _view: &View<'_>) -> Result<(), CallbackFailure> {
        let executor = self.same.upgrade().ok_or_else(|| CallbackFailure::new(LostEnclosingLauncher))?;
        executor.attach_observer()
    }

    fn detached(&self, _view: &View<'_>) -> Result<(), CallbackFailure> {
        Ok(())
    }
}

impl DrawAction for ViewOnDrawExecutor {
    fn draw(&self) -> Result<(), CallbackFailure> {
        self.first_draw_completed.set(true);
        let executor = self.same.upgrade().ok_or_else(|| CallbackFailure::new(LostEnclosingLauncher))?;
        executor.post()
    }
}
impl native_handler_runtime::RunnableAction for ViewOnDrawExecutor {
    fn run(&self) -> Result<(), CallbackFailure> {
        let executor = self.same.upgrade().ok_or_else(|| CallbackFailure::new(LostEnclosingLauncher))?;
        unsafe { ViewOnDrawExecutor::run(&executor) }
    }
}
#[derive(Debug)]
struct LostEnclosingLauncher;
impl std::fmt::Display for LostEnclosingLauncher{
    fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
        out.write_str("ViewOnDrawExecutor lost its same original Launcher field/source root")
    }
}
impl std::error::Error for LostEnclosingLauncher{}
