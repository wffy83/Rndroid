// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/app/FragmentManager.java
//   Copyright (C) 2010 The Android Open Source Project

//! Original Activity.HostCallbacks virtuals for its SAME FragmentController.
use crate::native_activity::{ActivityBaseReference,ActivityHostCallbacks};
use native_handler_runtime::CallbackFailure;
use crate::native_view::object_abi::ConstructorContext;
use std::sync::Arc;
type Result<T>=std::result::Result<T,CallbackFailure>;
impl ActivityHostCallbacks{
    fn activity(&self)->Result<ActivityBaseReference>{
        self.activity.upgrade().map(ActivityBaseReference)
            .ok_or_else(||crate::native_activity::finish_unpaired("expired actual FragmentHostCallbacks Activity"))
    }
}
impl crate::native_fragment::ActivityHost for ActivityHostCallbacks{
    fn invalidate_options_menu(&self) -> Result<()> {
        unsafe { self.activity()?.options_menu(crate::native_activity_client::image_abi::OptionsMenuOperation::Invalidate) }
    }
    fn view_state_creator(&self) -> Option<&'static dyn crate::native_abs_saved_state::SavedStateCreator> {
        Some(crate::native_phone_window::PhoneWindow::saved_state_creator())
    }
    fn context(&self)->Result<ConstructorContext>{
        let activity=self.activity()?;
        let callback=activity.paired_callback()?;
        let context=activity.0.window_context.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(crate::native_view::constructor_context::for_inflation(context, callback.shared_reference()))
    }
    fn target_sdk(&self)->Result<i32>{self.activity()?.0.context.application_target_sdk()}
    unsafe fn layout_inflater(&self)->Result<Arc<crate::native_layout_inflater::LayoutInflater>>{
        let activity=self.activity()?;
        let window=activity.paired_callback()?.get_window()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let binding=crate::native_phone_window::PhoneWindow::binding_from_sdk_reference(window.as_reference())?;
        let reference=binding.borrow_on_owner().layout_inflater_reference()?;
        // Original onGetLayoutInflater calls onUseFragmentManagerInflaterFactory
        // separately from Fragment.onGetLayoutInflater's later second check.
        if self.target_sdk()?>=21{
            let context=self.context()?;
            let argument=crate::native_view::constructor_context::arguments(&context)?;
            reference.inflater().clone_in_context(&argument.context)
        }else{Ok(reference.inflater().clone())}
    }
    unsafe fn instantiate_fragment(&self,name:&[u16],context:&ConstructorContext)
        ->Result<Arc<crate::native_fragment::object::Fragment>>{
        self.activity()?.paired_callback()?.instantiate_fragment(name,context)
    }
    fn attach_fragment(&self,_fragment:&Arc<crate::native_fragment::object::Fragment>)->Result<()>{
        // Actual Launcher/QuickstepLauncher inherit Activity's empty callback.
        Ok(())
    }
    fn find_container(&self, id: i32) -> Result<Option<crate::native_view::ViewReference>> {
        let activity = self.activity()?;
        let callback = activity.paired_callback()?;
        // The original FragmentManager invokes its Activity host on the UI Looper.
        unsafe {
            let window = callback.get_window()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let binding = crate::native_phone_window::PhoneWindow::binding_from_sdk_reference(window.as_reference())?;
            let Some(decor) = binding.borrow_on_owner().window().get_decor_view()? else {
                return Ok(None);
            };
            decor.find_view_by_id(id)
        }
    }
}
