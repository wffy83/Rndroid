// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original QsbContainerView and its same-Context provider discovery.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use native_view_client::{ConstructorContext, ViewCallbacks, ViewClass, ViewOverrides};
use native_context_sdk::AppWidgetProviderInfo;
use native_component_name_sdk::ComponentName;

/// Same class's static provider-discovery methods; no query cache is added.
pub struct QsbContainerView;
impl QsbContainerView{
    pub(crate) const NAME: &'static str = "com.android.launcher3.qsb.QsbContainerView";
    /// Original XML constructor on its one real FrameLayout superclass.
    pub fn construct(context:&ConstructorContext,attributes:Option<&native_system_resources_client::XmlParserSdkView>)->Result<native_view_client::ViewResult,CallbackFailure>{
        static CLASS: ViewClass<QsbContainerView> = ViewClass::new();
        let declaration = CLASS.declare::<Self>(Self, Self::NAME);
        native_frame_layout_client::FrameLayout::new_subclass(context, attributes,
            &Self::NAME.to_utf16_vec(), declaration)
    }
    /// Original protected unchecked setter bypasses only this override.
    pub fn set_padding_unchecked(view:&native_view_client::View,padding:[i32;4])->Result<(),CallbackFailure>{
        view.set_padding_super(padding)
    }
    /// Original @WorkerThread is not a dispatcher. Keep both real synchronous
    /// SearchManager calls and the second call's distinct nullable dereference.
    pub fn search_widget_package_name(context:&ConstructorContext)->Result<Option<Vec<u16>>,CallbackFailure>{
        let resolver=context.content_resolver()?;
        let mut package=native_settings_app_sdk::global_string(&resolver,"SEARCH_PROVIDER_PACKAGE_NAME")?;
        if package.is_none(){
            let manager=context.search_manager()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let component=manager.global_search_activity()?;
            if component.is_some(){
                package=Some(manager.global_search_activity()?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?.package_name()?);
            }
        }
        Ok(package)
    }
    /// Same AppWidgetManager returned by the incoming Context, with its original
    /// provider order, configuration requirement and category preference.
    pub fn search_widget_provider_info(context:&ConstructorContext)->Result<Option<AppWidgetProviderInfo>,CallbackFailure>{
        let Some(package)=Self::search_widget_package_name(context)? else{return Ok(None)};
        let mut fallback=None;
        let handle = context.app_widget_manager_handle()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let manager = native_context_sdk::AppWidgetManager::from_sdk_handle(handle);
        for info in manager.installed_providers_for_package(Some(&package),None)?{
            let component=info.provider()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if component.package_name()?==package&&info.configure()?.is_none(){
                if info.widget_category()?&4!=0{return Ok(Some(info));}
                else if fallback.is_none(){fallback=Some(info);}
            }
        }
        Ok(fallback)
    }
    /// Original repeated discovery when no widget provider exists.
    pub fn search_component_name(context:&ConstructorContext)->Result<Option<ComponentName>,CallbackFailure>{
        if let Some(info)=Self::search_widget_provider_info(context)?{return info.provider();}
        let Some(package)=Self::search_widget_package_name(context)? else{return Ok(None)};
        ComponentName::new(Some(&package),Some(&package)).map(Some)
    }
}
impl ViewOverrides<QsbContainerView> for QsbContainerView {
    const CALLBACKS: ViewCallbacks<Self> = ViewCallbacks {
        set_padding: Some(|entry, _, _, _, _| entry.view().set_padding_super([0;4])),
        ..ViewCallbacks::INHERITED
    };
}
