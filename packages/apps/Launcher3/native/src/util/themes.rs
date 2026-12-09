// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Themes selected themed attribute reads, on the same Context.
use native_application_client::InwardApplicationContext;
use native_handler_runtime::CallbackFailure;
#[path="themes/recents_text.rs"] mod recents_text;
pub(crate) use recents_text::default_body_font;
pub fn attr_color(context:&native_view_client::ConstructorContext,attribute:u32)->Result<u32,CallbackFailure>{
    let theme=context.theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    Ok(crate::graphics::graphics_utils::attr_color(&theme,attribute)? as u32)
}
pub fn dialog_corner_radius(context:&native_view_client::ConstructorContext)->Result<f32,CallbackFailure>{
    let resources=context.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let default=resources.dimension_float(crate::r::DIMEN_DEFAULT_DIALOG_CORNER_RADIUS).map_err(|error|error.into_callback_failure())?;
    let theme=context.theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let mut array=theme.obtain_styled_attributes_null_classified(&[crate::r::framework::DIALOGCORNERRADIUS],0,0)?;
    let value=array.get_dimension_classified(0,default)?;array.recycle_classified()?;Ok(value)
}
pub fn nav_bar_scrim_color(activity:&crate::launcher::Launcher)->Result<u32,CallbackFailure>{
    if activity.device_profile()?.is_taskbar_present{return Err(crate::boundary("taskbar-present Themes.getNavBarScrimColor resource selection is outside current phone profile"));}
    attr_color(&activity.base.constructor_context()?,crate::r::ATTR_ALLAPPSNAVBARSCRIMCOLOR)
}
/// Original Themes.getAttrBoolean on the incoming actual themed Context.
pub fn attr_boolean(context:&native_view_client::ConstructorContext,attribute:u32)->Result<bool,CallbackFailure>{
    let theme=context.theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let mut array=theme.obtain_styled_attributes_null_classified(&[attribute],0,0)?;
    let result=array.get_boolean_classified(0,false)?;array.recycle_classified()?;Ok(result)
}
pub fn color_accent(context:&InwardApplicationContext)->Result<i32,CallbackFailure>{
    let application=context.rooted()?;
    let theme=native_context_sdk::Context::from(&application).theme()?;
    crate::graphics::graphics_utils::attr_color(&theme,crate::r::framework::COLORACCENT)
}

/// Original getActivityThemeRes(Context), on the incoming actual Context.
pub fn activity_theme_res(context:&native_view_client::ConstructorContext)
    ->Result<u32,CallbackFailure>{
    let color_hints=if crate::utilities::Utilities::get()?.atleast_p{
        context.wallpaper_manager()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .color_hints(1)?.unwrap_or(0)
    }else{0};
    activity_theme_res_with_hints(context,color_hints)
}

/// Original overload: the two Utilities field reads precede isDarkTheme.
pub fn activity_theme_res_with_hints(context:&native_view_client::ConstructorContext,hints:i32)
    ->Result<u32,CallbackFailure>{
    let supports_dark_text=crate::utilities::Utilities::get()?.atleast_s&&hints&1!=0;
    let main_color_dark=crate::utilities::Utilities::get()?.atleast_s&&hints&2!=0;
    crate::utilities::Utilities::get()?;
    let resources=context.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let dark=resources.configuration()?.ui_mode()&0x30==0x20;
    Ok(if dark{
        if supports_dark_text{crate::r::STYLE_APPTHEME_DARK_DARKTEXT}
        else if main_color_dark{crate::r::STYLE_APPTHEME_DARK_DARKMAINCOLOR}
        else{crate::r::STYLE_APPTHEME_DARK}
    }else if supports_dark_text{crate::r::STYLE_APPTHEME_DARKTEXT}
    else if main_color_dark{crate::r::STYLE_APPTHEME_DARKMAINCOLOR}
    else{crate::r::STYLE_APPTHEME})
}
