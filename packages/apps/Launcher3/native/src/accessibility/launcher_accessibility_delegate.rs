// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Actual QuickstepAccessibilityDelegate/LauncherAccessibilityDelegate constructor.
//! Its custom actions are Framework AccessibilityAction API objects. This
//! first-layout group does not pretend keyboard drag/resize/action dispatch ran.
use crate::launcher::Launcher;
use native_handler_runtime::CallbackFailure;
use native_view_client::{AccessibilityDelegate, AccessibilityDelegateClass, AccessibilityDelegateMember, View};
use std::{cell::RefCell,rc::{Rc,Weak}};

pub const CLASS:&str="com.android.launcher3.QuickstepAccessibilityDelegate";
static DELEGATE: AccessibilityDelegateClass<Rc<Fields>> = AccessibilityDelegateClass::new(CLASS);
struct LauncherAction {
    _key_code:i32,
    _action:native_accessibility_node_info_client::AccessibilityAction,
    // Original implicit outer. Real public action escape must keep its owning
    // delegate API root, not expose this bare main-local constructor field.
    _delegate:Weak<Fields>,
}
struct Fields {
    context:RefCell<Option<Weak<Launcher>>>,
    actions:RefCell<Vec<(i32,LauncherAction)>>,
    // mDragInfo remains its original null until an actual accessible drag.
    _drag_info:RefCell<Option<DragInfo>>,
}
enum DragInfo {}
pub struct LauncherAccessibilityDelegate { member:AccessibilityDelegateMember }
impl LauncherAccessibilityDelegate{
    /// Constructs the delegate with the original Launcher Activity source.
    pub fn new(launcher:&Rc<Launcher>)->Result<Rc<Self>,CallbackFailure>{
        let fields=Rc::new(Fields{context:RefCell::new(None),actions:RefCell::new(Vec::new()),
            _drag_info:RefCell::new(None)});
        let source=launcher.activity_source()?;
        let base = source.new_accessibility_delegate(&DELEGATE, fields.clone())?;
        // BaseAccessibilityDelegate's field initializer follows the real
        // AccessibilityDelegate super constructor, before assigning mContext.
        crate::image::class_fields()?;
        fields.actions.borrow_mut().try_reserve_exact(11)
            .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        *fields.context.borrow_mut()=Some(Rc::downgrade(launcher));
        // Preserve the actual source's call/Resource failure and insertion order.
        // The last map key intentionally differs from its action's DEEP id.
        for (key,id,label,key_code) in [
            (crate::r::ACTION_REMOVE_ID,crate::r::ACTION_REMOVE_ID,crate::r::REMOVE_DROP_TARGET_LABEL,52),
            (crate::r::ACTION_UNINSTALL_ID,crate::r::ACTION_UNINSTALL_ID,crate::r::UNINSTALL_DROP_TARGET_LABEL,49),
            (crate::r::ACTION_DISMISS_PREDICTION_ID,crate::r::ACTION_DISMISS_PREDICTION_ID,crate::r::DISMISS_PREDICTION_LABEL,52),
            (crate::r::ACTION_RECONFIGURE_ID,crate::r::ACTION_RECONFIGURE_ID,crate::r::GADGET_SETUP_TEXT,33),
            (crate::r::ACTION_ADD_TO_WORKSPACE_ID,crate::r::ACTION_ADD_TO_WORKSPACE_ID,crate::r::ACTION_ADD_TO_WORKSPACE,44),
            (crate::r::ACTION_MOVE_ID,crate::r::ACTION_MOVE_ID,crate::r::ACTION_MOVE,41),
            (crate::r::ACTION_MOVE_TO_WORKSPACE_ID,crate::r::ACTION_MOVE_TO_WORKSPACE_ID,crate::r::ACTION_MOVE_TO_WORKSPACE,44),
            (crate::r::ACTION_RESIZE_ID,crate::r::ACTION_RESIZE_ID,crate::r::ACTION_RESIZE,46),
            (crate::r::ACTION_DEEP_SHORTCUTS_ID,crate::r::ACTION_DEEP_SHORTCUTS_ID,crate::r::ACTION_DEEP_SHORTCUT,47),
            (crate::r::ACTION_SHORTCUTS_AND_NOTIFICATIONS_ID,crate::r::ACTION_DEEP_SHORTCUTS_ID,
                crate::r::SHORTCUTS_MENU_WITH_NOTIFICATIONS_DESCRIPTION,47),
            // QuickstepAccessibilityDelegate's constructor runs only AFTER
            // all ten LauncherAccessibilityDelegate insertions have returned.
            (crate::r::ACTION_PIN_PREDICTION_ID,crate::r::ACTION_PIN_PREDICTION_ID,
                crate::r::PIN_PREDICTION,44),
        ]{
            // Context.getString re-enters the same Activity.getResources on each
            // action, not one prefetched Application Resources snapshot.
            let label=launcher.resources()?.text(label).map_err(|cause|cause.into_callback_failure())?;
            let action=native_accessibility_node_info_client::AccessibilityAction::new(id as i32,Some(&label))?;
            let action=LauncherAction{_key_code:key_code,_action:action,
                _delegate:Rc::downgrade(&fields)};
            let mut actions=fields.actions.borrow_mut();
            let key=key as i32;
            match actions.binary_search_by_key(&key,|(id,_)|*id){
                Ok(index)=>actions[index].1=action,
                Err(index)=>actions.insert(index,(key,action)),
            }
        }
        Ok(Rc::new(Self{member:base.into_member()}))
    }
    /// Install the original delegate with its Activity retained through the setter.
    pub fn install_on(&self, view: &View) -> Result<(), CallbackFailure> {
        let delegate = self.member.rooted()?;
        view.set_accessibility_delegate(Some(&delegate))
    }

    /// Same declaring instance check for the original BaseAccessibilityDelegate.
    pub fn is_base(delegate: &AccessibilityDelegate) -> Result<bool, CallbackFailure> {
        DELEGATE.is_instance(delegate)
    }
}
