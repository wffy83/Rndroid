// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ActivityContext.hideKeyboard. The fallback crosses UI_HELPER only
//! after both actual nullable getters; a successful result posts the original
//! MAIN log lambda. Its complete Activity/source is independently retained.
use crate::{launcher::Launcher,util::looper_executor::Runnable};
use native_handler_runtime::CallbackFailure;

pub fn hide_keyboard(activity:&Launcher)->Result<(),CallbackFailure>{
    let Some(root)=activity.drag_layer_nullable() else{return Ok(());};
    let original=root.rooted()?;
    if crate::utilities::Utilities::get()?.atleast_r{
        // Preconditions.assertUIThread is disabled in this release build; the
        // original hierarchy caller is nevertheless actually on MAIN.
        let controller=original.view().window_insets_controller()?;
        let insets=native_context_sdk::WindowInsets::from_root_view(original.view())?;
        let shown=match insets{
            None=>false,Some(insets)=>insets.is_visible(8).map_err(native_context_sdk::Error::into_callback_failure)?,
        };
        if let (Some(controller),true)=(controller,shown){
            // Original order: state-manager HIDE, controller.hide(ime()), then the log.
            let manager=activity.stats_log_manager()?;
            manager.set_keyboard_state(crate::logging::stats_log_manager::KEYBOARD_STATE_HIDE);
            unsafe { controller.hide(8) }?;
            return manager.log_keyboard_closed();
        }
    }
    let context=original.view().context()?;
    let manager=context.input_method_manager()?;
    let token=original.view().window_token()?;
    let (Some(manager),Some(token))=(manager,token) else{return Ok(());};
    let original_activity = activity.same_instance()?;
    // The queued task retains this same Launcher until its MAIN log returns.
    let capture = crate::image::class_fields()?.main_value_factory().create_typed(original_activity)?;
    let source = activity.activity_source()?.rooted_shared()?;
    let main_source=source.clone();
    let executors=crate::image::class_fields()?.executors(activity.application_context())?;
    let main=executors.main.clone();
    let action=Runnable::new(move||{
        if manager.hide_soft_input_from_window(Some(&token),0)?{
            let capture=capture.clone();
            let log = Runnable::new(move || capture.with(|activity| {
                activity.stats_log_manager()?.log_keyboard_closed()
            }));
            main.execute(log, &main_source)?;
        }
        Ok(())
    });
    executors.ui_helper.execute(action, &source)
}
