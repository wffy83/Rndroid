// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The SAME Launcher's finite resident fields used by legal ViewPool workers.
//! Lifecycle/state/Views remain MAIN. No Rc<Launcher> or raw Launcher pointer is
//! captured here; each operation's actual Activity source roots the original graph.
use super::{BindingFields,Launcher};
use native_activity_client::{Activity,ActivitySource};
use native_application_abi::Reference;
use native_application_client::InwardApplicationContext;
use native_handler_runtime::CallbackFailure;
use native_view_client::{ConstructorContext,ViewResult};
use std::sync::Arc;
pub(crate) struct LauncherResident {
    // Recents/pooled Views own this inward facet. Retaining the constructor's
    // strong base here would close Base -> Window hierarchy -> this -> Base.
    // Their existing ActivityBackedge/constructor sources retain the original
    // complete Activity; active base calls below acquire that same capability.
    application:Arc<once_cell::sync::OnceCell<InwardApplicationContext>>,
    binding_fields:Arc<BindingFields>,
    source:ActivitySource,
}
impl LauncherResident {
    pub fn new(base:&Activity,application:Arc<once_cell::sync::OnceCell<InwardApplicationContext>>,
        binding_fields:Arc<BindingFields>)->Result<Self,CallbackFailure>{
        let source=base.inward_source().ok_or_else(||crate::boundary("Activity constructor lost its original source"))?;
        Ok(Self{application,binding_fields,source})
    }
    fn app(&self)->Result<&InwardApplicationContext,CallbackFailure>{
        self.application.get().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    /// The ONE original Launcher Factory2 body for MAIN and worker invocations.
    /// SHOW_DOT is re-evaluated first, even when the eventual class is not an indicator.
    pub unsafe fn on_create_view(&self,parent:Option<&native_view_client::View<'_>>,name:Option<&[u16]>,
        context:Option<&ConstructorContext>,attributes:Option<&native_system_resources_client::XmlParserSdkView>)
        ->Result<Option<Reference>,CallbackFailure>{
        if crate::config::feature_flags::FeatureFlags::show_dot_pagination(self.app()?)?
            &&name.map_or(false,|name|name.iter().copied().eq(
                "com.android.launcher3.pageindicators.WorkspacePageIndicator".encode_utf16())){
            let context=context.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let inflater=native_layout_inflater_client::LayoutInflater::from_context(context)?;
            let result=inflater.inflate_with_attach(crate::r::LAYOUT_PAGE_INDICATOR_DOTS,parent,false)?;
            return Ok(Some(result.view().as_reference().clone()));
        }
        // This API is the real Activity superclass: fragment names keep the
        // same FragmentManager; other names use its actual legacy virtual fact.
        unsafe { self.source.on_create_view(parent,name,context,attributes) }
    }
    pub fn create_declared_view(self:&Arc<Self>,name:&[u16],context:&ConstructorContext,
        attrs:&native_system_resources_client::XmlParserSdkView)
        ->Result<Option<Option<ViewResult>>,CallbackFailure>{
        use crate::quickstep::views::{task_view::TaskView,icon_view::IconView,
            task_thumbnail_view::TaskThumbnailView,clear_all_button::ClearAllButton};
        let same=|expected:&str|name.iter().copied().eq(expected.encode_utf16());
        let activity:Arc<dyn crate::quickstep::views::recents_activity::RecentsActivity>=self.clone();
        let value=if same("com.android.quickstep.views.TaskView"){
            TaskView::construct(context,Some(attrs),activity)?
        }else if same("com.android.quickstep.views.GroupedTaskView"){
            TaskView::construct_grouped(context,Some(attrs),activity)?
        }else if same("com.android.quickstep.views.DesktopTaskView"){
            TaskView::construct_desktop(context,Some(attrs),activity)?
        }else if same(IconView::NAME){
            IconView::construct(context,Some(attrs))?
        }else if same(TaskThumbnailView::NAME){
            TaskThumbnailView::construct(context,Some(attrs),activity)?
        }else if same(ClearAllButton::NAME){
            ClearAllButton::construct(context,Some(attrs),activity)?
        }else{return Ok(None)};
        Ok(Some(Some(value)))
    }
}
impl crate::quickstep::views::recents_activity::RecentsActivity for LauncherResident {
    fn allocation_identity(&self)->usize{self.source.allocation_identity()}
    fn activity_field_source(&self)->&Reference{self.source.field_source()}
    fn application_context(&self)->InwardApplicationContext{
        // Original onCreate publishes this SAME field before any ViewPool starts.
        self.application.get().expect("same initialized Launcher Application field").clone()
    }
    fn launcher_apps(&self)->Result<Option<native_context_sdk::LauncherApps>,CallbackFailure>{
        self.source.launcher_apps()
    }
    fn overview_task_thumbnail_top_margin_px(&self)->Result<i32,CallbackFailure>{
        let profile=self.binding_fields.device_profile.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let margin = profile.layout().overview_task_thumbnail_top_margin_px;
        Ok(margin)
    }
}
impl Launcher {
    pub(crate) fn recents_activity(&self)->Arc<dyn crate::quickstep::views::recents_activity::RecentsActivity>{
        self.resident.clone()
    }
    pub(crate) fn resident_inflation(&self)->Arc<LauncherResident>{self.resident.clone()}
}
