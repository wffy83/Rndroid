// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Launcher's actual strong View field assignments. Each field owns its View
//! member directly; MODEL reads the same mWorkspace field, never a UI cache.
use super::{Launcher,ViewFields,WorkspaceField};
use crate::{launcher_root_view::LauncherRootView,dragndrop::drag_layer::DragLayer,
    all_apps::launcher_all_apps_container_view::LauncherAllAppsContainerView,
    views::declared_view::cast_declared_view,workspace::Workspace};
use native_handler_runtime::CallbackFailure;
use native_view_client::{ViewMember, ViewResult};
use std::rc::Rc;
use super::lifecycle::setup_diagnostic_marker;

enum Assignment {
    Root(ViewMember<LauncherRootView>),
    DragLayer(Option<ViewMember<DragLayer>>),
    Workspace(Option<WorkspaceField>),
    Apps(Option<ViewMember<LauncherAllAppsContainerView>>),
    Overview(Option<native_view_client::ViewMember>),
    Hotseat(Option<ViewMember<crate::hotseat::Hotseat>>),
    DropTargetBar(Option<ViewMember<crate::drop_target_bar::DropTargetBar>>),
    Scrim(Option<ViewMember<crate::views::scrim_view::ScrimView>>),
    Actions(Option<ViewMember<crate::quickstep::views::overview_actions_view::OverviewActionsView>>),
}
impl Assignment {
    fn apply(&self,views:&mut ViewFields,workspace:&mut Option<WorkspaceField>){
        match self {
            Self::Root(value)=>views.root=Some(value.clone()),
            Self::DragLayer(value)=>views.drag_layer=value.clone(),
            Self::Workspace(value)=>*workspace=value.clone(),
            Self::Apps(value)=>views.apps=value.clone(),
            Self::Overview(value)=>views.overview=value.clone(),
            Self::Hotseat(value)=>views.hotseat=value.clone(),
            Self::DropTargetBar(value)=>views.drop_target_bar=value.clone(),
            Self::Scrim(value)=>views.scrim=value.clone(),
            Self::Actions(value)=>views.actions=value.clone(),
        }
    }
}
impl Launcher {
    /// The original Factory2 override only substitutes WorkspacePageIndicator.
    /// Every other class still reaches Activity's real superclass/legacy path;
    /// finite declared constructors run later only when that result is null.
    pub(crate) unsafe fn on_create_view(&self,parent:Option<&native_view_client::View<'_>>,
        name:Option<&[u16]>,context:Option<&native_view_client::ConstructorContext>,
        attributes:Option<&native_system_resources_client::XmlParserSdkView>)
        ->Result<Option<native_application_abi::Reference>,CallbackFailure>{
        unsafe { self.resident.on_create_view(parent,name,context,attributes) }
    }
    /// StatefulActivity.inflateRootView: Window's inflater is the same original
    /// LayoutInflater.from(this) cached at PhoneWindow construction. Launcher
    /// overrides neither API. Constructors still receive the real Activity /
    /// themed XML context and the existing Factory2-null declared-class path.
    pub(crate) fn inflate_root_view(&self,layout:u32)->Result<ViewResult,CallbackFailure>{
        setup_diagnostic_marker("setup_views.root_api.enter");
        let root=self.base.layout_inflater()?.inflate(layout,None)?;
        setup_diagnostic_marker("setup_views.root_api.return");
        setup_diagnostic_marker("setup_views.root_publish_and_ui.enter");
        self.assign_root_view(&root)?;
        let current=self.root_view()?;
        if current.is_same_object(root.member()){
            root.view().set_system_ui_visibility(0x400|0x200|0x100)?;
        }else{
            current.rooted()?.view().set_system_ui_visibility(0x400|0x200|0x100)?;
        }
        Ok(root)
    }
    /// The actual checkcast/assignment at inflateRootView, BEFORE later
    /// setupViews lookups. No Window decor/content installation is done here.
    pub(crate) fn assign_root_view(&self,value:&ViewResult)->Result<(),CallbackFailure>{
        let view = cast_declared_view::<LauncherRootView>(value)?.member();
        self.assign_view_field_from_result(Assignment::Root(view))
    }
    pub(crate) fn assign_drag_layer(&self,value:Option<&ViewResult>)->Result<(),CallbackFailure>{
        let view = value.map(|result| cast_declared_view::<DragLayer>(result).map(|view| view.member()))
            .transpose()?;
        self.assign_view_field_from_result(Assignment::DragLayer(view))
    }
    pub(crate) fn assign_workspace(&self,value:Option<&ViewResult>)->Result<(),CallbackFailure>{
        let workspace=value.map(|result|{
        let declared = cast_declared_view::<Workspace>(result)?;
        let view = declared.member();
        let screen_order = declared.fields().screen_order()?;
        Ok::<_,CallbackFailure>(WorkspaceField{view,screen_order})}).transpose()?;
        self.assign_view_field_from_result(Assignment::Workspace(workspace))
    }
    pub(crate) fn assign_apps_view(&self,value:Option<&ViewResult>)->Result<(),CallbackFailure>{
        let view = value.map(|result| {
            cast_declared_view::<LauncherAllAppsContainerView>(result).map(|view| view.member())
        }).transpose()?;
        self.assign_view_field_from_result(Assignment::Apps(view))
    }
    pub(crate) fn assign_overview(&self,value:Option<&ViewResult>)->Result<(),CallbackFailure>{
        // The original field is ViewGroup. It does not manufacture a Recents
        // instance or turn an invisible panel into a successful empty View.
        let view=value.map(|result|result.member().clone());
        self.assign_view_field_from_result(Assignment::Overview(view))
    }
    pub(crate) fn assign_hotseat(&self,value:Option<&ViewResult>)->Result<(),CallbackFailure>{
        let view = value.map(|result| cast_declared_view::<crate::hotseat::Hotseat>(result).map(|view| view.member()))
            .transpose()?;
        self.assign_view_field_from_result(Assignment::Hotseat(view))
    }
    pub(crate) fn assign_drop_target_bar(&self,value:Option<&ViewResult>)->Result<(),CallbackFailure>{
        let view = value.map(|result| cast_declared_view::<crate::drop_target_bar::DropTargetBar>(result).map(|view| view.member()))
            .transpose()?;
        self.assign_view_field_from_result(Assignment::DropTargetBar(view))
    }
    pub(crate) fn assign_scrim_view(&self,value:Option<&ViewResult>)->Result<(),CallbackFailure>{
        let view = value.map(|result| cast_declared_view::<crate::views::scrim_view::ScrimView>(result).map(|view| view.member()))
            .transpose()?;
        self.assign_view_field_from_result(Assignment::Scrim(view))
    }
    pub(crate) fn assign_actions_view(&self,value:Option<&ViewResult>)->Result<(),CallbackFailure>{
        let view = value.map(|result| cast_declared_view::<crate::quickstep::views::overview_actions_view::OverviewActionsView>(result).map(|view| view.member()))
            .transpose()?;
        self.assign_view_field_from_result(Assignment::Actions(view))
    }
    /// StatefulActivity.findViewById reads this original root even before
    /// Activity.setContentView, not a Window/content or Application substitute.
    pub(crate) fn find_view_by_id(&self,id:i32)->Result<Option<ViewResult>,CallbackFailure>{
        self.root_view()?.rooted()?.view().find_view_by_id(id)
    }
    /// Same original root-field read, reusing only this exact completed root
    /// from the current synchronous setup. A replacement retains its original
    /// independent admission; found API results remain independent in both cases.
    pub(super) fn find_view_by_id_in_root_result(&self,id:i32,root:&ViewResult)
        ->Result<Option<ViewResult>,CallbackFailure>{
        let current=self.root_view()?;
        if current.is_same_object(root.member()){
            root.view().find_view_by_id(id)
        }else{
            current.rooted()?.view().find_view_by_id(id)
        }
    }
    // The constructor/find result stays the error source through the store.
    fn assign_view_field_from_result(&self,assignment:Assignment)
        ->Result<(),CallbackFailure>{
        self.assign_view_field(assignment)
    }
    fn assign_view_field(&self,assignment:Assignment)->Result<(),CallbackFailure>{
        // Only the exact field stores run under these loans; the old values
        // release after both loans end.
        let retired={
            let mut views=self.views.borrow_mut();
            let mut workspace=self.binding_fields.workspace.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut next_views=(**views).clone();
            let mut next_workspace=workspace.clone();
            assignment.apply(&mut next_views,&mut next_workspace);
            (std::mem::replace(&mut *views,Rc::new(next_views)),std::mem::replace(&mut *workspace,next_workspace))
        };
        drop(retired);Ok(())
    }
}
