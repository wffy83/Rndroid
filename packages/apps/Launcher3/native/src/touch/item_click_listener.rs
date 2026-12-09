// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original noncapturing ItemClickListener.INSTANCE, shared by this Application.
use crate::{launcher::Launcher, launcher_settings::ITEM_TYPE_APPLICATION,
    model::data::{item_info_ref::ItemInfoRef, item_info_with_icon::{FLAG_DISABLED_MASK,
        FLAG_INSTALL_SESSION_ACTIVE}, workspace_item_info::{FLAG_AUTOINSTALL_ICON,
        FLAG_RESTORED_ICON, FLAG_START_FOR_RESULT}}};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, rc::Rc, sync::{Arc, PoisonError}};

pub struct ItemClickListener;
impl ItemClickListener{
    pub fn new()->Arc<Self>{Arc::new(Self)}
    pub fn reference(this:&Arc<Self>)->Reference{
        unsafe { Reference::from_raw_parts(Arc::into_raw(this.clone()).cast(),retain,release) }
    }
    pub unsafe fn on_click(&self, view: &native_view_client::View) -> Result<(), CallbackFailure> {
        if view.window_token()?.is_none() { return Ok(()); }
        let Some(activity) = Launcher::created_activity()? else { return Ok(()); };
        unsafe { activity.with_activity(|launcher| {
            let owner = launcher.same_instance()?;
            let context = view.context()?;
            let launcher = crate::views::activity_context::lookup_launcher(Some(&context), &Rc::downgrade(&owner))?;
            if !launcher.workspace()?.acquire(&view.owner())?.fields().is_finished_switching_state() {
                return Ok(());
            }
            let Some(tag) = view.tag()? else { return Ok(()); };
            let Some(item) = crate::model_item_tag::read(&tag) else { return Ok(()); };
            launch_application(view, &launcher, &item)
        }) }
    }
}

unsafe fn launch_application(view: &native_view_client::View, launcher: &Launcher,
    item: &ItemInfoRef) -> Result<(), CallbackFailure> {
    let (intent, runtime_flags) = match item {
        ItemInfoRef::App(app) => {
            let app = app.lock().unwrap_or_else(PoisonError::into_inner);
            (app.intent.clone(), app.icon_info.runtime_status_flags)
        }
        ItemInfoRef::Workspace(shortcut) => {
            let shortcut = shortcut.lock().unwrap_or_else(PoisonError::into_inner);
            if shortcut.icon_info.info.item_type != ITEM_TYPE_APPLICATION
                || shortcut.options & FLAG_START_FOR_RESULT != 0
                || shortcut.has_status_flag(FLAG_AUTOINSTALL_ICON | FLAG_RESTORED_ICON)
            {
                return Err(crate::boundary("Launcher shortcut requires its original result, restore, or shortcut owner"));
            }
            (shortcut.intent.clone(), shortcut.icon_info.runtime_status_flags)
        }
        _ => return Err(crate::boundary("Launcher widget or folder click requires its original owner")),
    };
    if runtime_flags & (FLAG_DISABLED_MASK | FLAG_INSTALL_SESSION_ACTIVE) != 0 {
        native_log_output::warning(native_log_output::MAIN, "ItemClickHandler", "Application icon is disabled or installing");
        return Ok(());
    }
    if item.read(|info| info.user) != native_process_priority_client::my_user_handle() {
        return Err(crate::boundary("Launcher cross-profile startMainActivity owner is not paired"));
    }
    let intent = intent.ok_or_else(|| {
        let text: Vec<_> = "Input must have a valid intent".encode_utf16().collect();
        native_throwable_sdk::illegal_argument_message(Some(&text))
    })?;
    if launcher.is_safe_mode_enabled() && !crate::util::package_manager_helper::is_system_app(
        launcher.application_context(), &intent)? {
        native_log_output::warning(native_log_output::MAIN, "ActivityContext", "Safe mode blocked application launch");
        return Ok(());
    }
    intent.add_flags(0x1000_0000)?;
    intent.set_source_bounds(Some(view.bounds_on_screen()?))?;
    let mut options = native_activity_options_client::ActivityOptions::make_basic();
    const DEFAULT_NO_ICON: i32 = 2;
    const SPLASH_SCREEN_STYLE_SOLID_COLOR: i32 = 0;
    if item.read(|info| info.animation_type) == DEFAULT_NO_ICON {
        options.set_splash_screen_style(SPLASH_SCREEN_STYLE_SOLID_COLOR);
    }
    let options = options.to_bundle()?;
    let result = launcher.base.start_activity(&intent, Some(&options));
    if let Err(failure) = result {
        let readout = native_throwable_sdk::borrowed_readout(&failure);
        let root = readout.as_ref().and_then(|readout| unsafe { readout.root() });
        let class = root.as_ref().and_then(|row| unsafe { row.description.as_ref() })
            .and_then(|description| description.resolved_class_name());
        if matches!(class, Some("android.content.ActivityNotFoundException" |
            "java.lang.SecurityException" | "java.lang.NullPointerException")) {
            native_log_output::error_record(native_log_output::MAIN, "ActivityContext",
                &format!("Unable to launch application: {failure}"));
            return Ok(());
        }
        return Err(failure);
    }
    launcher.stats_log_manager()?.log_app_launch(item)
}
// API: M:android.view.View#setOnClickListener(android.view.View.OnClickListener)
unsafe extern "C" fn retain(data:*const c_void){unsafe { Arc::increment_strong_count(data.cast::<ItemClickListener>()) };}
// API: M:android.view.View#setOnClickListener(android.view.View.OnClickListener)
unsafe extern "C" fn release(data:*const c_void){drop(unsafe { Arc::from_raw(data.cast::<ItemClickListener>()) });}
// API: M:android.view.View.OnClickListener#onClick(android.view.View)
pub unsafe extern "C" fn on_click(data:*const c_void,view:&native_view_client::ViewObjectResult,_unused:bool)->*mut c_void{
    crate::ffi::invoke(||{
        let view=native_view_client::ScopedViewResult::borrowed(view);
        unsafe { (*data.cast::<ItemClickListener>()).on_click(view.view()) }
    })
}
