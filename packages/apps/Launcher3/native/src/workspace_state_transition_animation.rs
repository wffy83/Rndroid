// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! WorkspaceStateTransitionAnimation's original constructor and initial
//! NO_ANIM_PROPERTY_SETTER child-state application, on the SAME hierarchy.
use crate::{cell_layout::CellLayout,launcher::Launcher,launcher_state::LauncherState,
    views::declared_view::cast_declared_view};
use native_handler_runtime::CallbackFailure;
use native_view_client::{View, ViewWeak};
use std::{cell::Cell,rc::{Rc,Weak},sync::Arc};
pub struct WorkspaceStateTransitionAnimation{
    launcher:Weak<Launcher>,_workspace:ViewWeak<crate::workspace::Workspace>,new_scale:Cell<f32>,
    scale_properties:[Arc<crate::util::multi_scale_property_factory::MultiScaleProperty>;2],
}
impl WorkspaceStateTransitionAnimation{
    pub fn new(launcher:&Rc<Launcher>,workspace:ViewWeak<crate::workspace::Workspace>)->Result<Rc<Self>,CallbackFailure>{
        let scale_properties=crate::image::class_fields()?.workspace_state_scale_properties()?;
        Ok(Rc::new(Self{
        launcher:Rc::downgrade(launcher),_workspace:workspace,new_scale:Cell::new(0.0),
        scale_properties,
    }))}
    pub fn final_scale(&self)->f32{self.new_scale.get()}
    /// Original setState -> NO_ANIM_PROPERTY_SETTER with a fresh default
    /// StateAnimationConfig. Default interpolators are not evaluated and no
    /// Animator is started. All actual property setters/callbacks still run.
    /// # Safety
    /// Same complete Workspace/Launcher source on its original hierarchy owner.
    pub unsafe fn set_state(&self,state:LauncherState)->Result<(),CallbackFailure>{
        let launcher=self.launcher.upgrade().ok_or_else(||crate::boundary(
            "WorkspaceStateTransitionAnimation lost its complete original Activity origin"))?;
        let workspace=self._workspace.rooted()?;
        let scale=state.workspace_scale_and_translation(&launcher)?;
        let hotseat_scale=state.hotseat_scale_and_translation(&launcher)?;
        self.new_scale.set(scale[0]);
        let count=workspace.view().child_count()?;
        // Original childCount is captured once; getChildAt remains live on
        // each iteration, including reentry through a child property setter.
        for index in 0..count{
            let child=workspace.view().child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let child = cast_declared_view::<CellLayout>(&child)?;
            unsafe { self.apply_child_state(state, child.fields(), child.view(), index) }?;
        }
        let elements=state.visible_elements(&launcher)?;
        let hotseat=launcher.hotseat();
        let _from_state=launcher.state_manager()?.state();
        self.scale_properties[0].set_value(workspace.view(),scale[0])?;
        let hotseat=hotseat.ok_or_else(native_throwable_sdk::null_pointer_failure)?.rooted()?;
        crate::workspace::Workspace::set_pivot_to_scale_with_self(workspace.view(),hotseat.view())?;
        self.scale_properties[1].set_value(hotseat.view(),hotseat_scale[0])?;
        let indicator=launcher.workspace()?.acquire_on_owner()?.fields().paged.page_indicator();
        if let Some(indicator)=indicator{
            set_view_alpha(&indicator.rooted()?,if elements&(1<<5)!=0{1.0}else{0.0})?;
        }
        set_view_alpha(&hotseat,if elements&1!=0{1.0}else{0.0})?;
        hotseat.view().set_important_for_accessibility(if state.hotseat_inaccessible()?{4}else{0})?;
        workspace.view().set_translation_x(scale[1])?;
        workspace.view().set_translation_y(scale[2])?;
        for index in 0..count{
            let child=workspace.view().child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            // Preserve the original checkcast before this page's property.
            cast_declared_view::<CellLayout>(&child)?;
            let translation=state.workspace_page_translation(index)?;
            child.view().set_translation_x(translation)?;
        }
        hotseat.view().set_translation_y(hotseat_scale[2])?;
        let indicator=self._workspace.upgrade_on_owner()?.fields().paged.page_indicator()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        indicator.rooted()?.view().set_translation_y(hotseat_scale[2])?;
        unsafe { self.set_scrim(state) }
    }
    /// Same default config: SKIP_SCRIM is absent. The two different Scrim
    /// objects and the actual ScrimView keep their original separate fields.
    pub unsafe fn set_scrim(&self,state:LauncherState)->Result<(),CallbackFailure>{
        let launcher=self.launcher.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let scrim=launcher.drag_layer()?.acquire_on_owner()?.fields().workspace_drag_scrim()?;
        scrim.set_progress(state.workspace_background_alpha()?)?;
        let sysui=launcher.root_view()?.acquire_on_owner()?.fields().scrim()?;
        unsafe { sysui.set_progress(if state.has_sysui_scrim()?{1.0}else{0.0}) }?;
        let view=launcher.scrim_view_nullable();
        let color=state.workspace_scrim_color(&launcher)?;
        if let Some(view)=view{view.rooted()?.view().set_background_color(color)?;}
        Ok(())
    }
    pub unsafe fn apply_child_state(&self, state: LauncherState, cell: &CellLayout, view: &View, index: i32)
        ->Result<(),CallbackFailure>{
        let launcher=self.launcher.upgrade().ok_or_else(||crate::boundary(
            "WorkspaceStateTransitionAnimation lost its complete original Activity origin"))?;
        let alpha=state.workspace_page_alpha(&launcher, index)?;
        let spring=if state.is_spring_or_edit(){1.0}else{0.0};
        // NO_ANIM_PROPERTY_SETTER invokes the original FloatProperty setters
        // directly; it does not evaluate/interpolate or start any Animator.
        unsafe { cell.set_spring_loaded_progress(view, spring) }?;
        cell.shortcuts_read(view).with_result_fields(|_, children| children.view().set_alpha(alpha))
    }
}
fn set_view_alpha(view:&native_view_client::ViewResult,value:f32)->Result<(),CallbackFailure>{
    view.view().set_alpha(value)?;
    crate::anim::alpha_update_listener::update_visibility(view)
}

impl WorkspaceStateTransitionAnimation {
    pub(crate) unsafe fn animate_state(&self, state: LauncherState,
        config: &crate::states::state_animation_config::StateAnimationConfig,
        pending: &mut crate::anim::pending_animation::PendingAnimation,
    ) -> Result<(), CallbackFailure> {
        use crate::{anim::pending_animation::FloatTarget, states::state_animation_config::*};
        let launcher = self.launcher.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let source = launcher.activity_source()?;
        let workspace = self._workspace.rooted()?;
        let scale = state.workspace_scale_and_translation(&launcher)?;
        let hotseat_scale = state.hotseat_scale_and_translation(&launcher)?;
        let curves = &launcher.class_statics().interpolator_fields;
        let zoom_out = curves.deaccel_2_5();
        let page_default = if state == LauncherState::Overview {
            native_interpolator_client::Interpolator::decelerate(2.0)
        } else {
            native_interpolator_client::Interpolator::accelerate(2.0)
        };
        let fade = config.interpolator(ANIM_WORKSPACE_FADE, &page_default);
        self.new_scale.set(scale[0]);
        let count = workspace.view().child_count()?;
        for index in 0..count {
            let cell = workspace.view().child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let cell = cast_declared_view::<CellLayout>(&cell)?;
            // NORMAL and OVERVIEW both have zero spring-loaded progress.
            unsafe { cell.fields().set_spring_loaded_progress(cell.view(), 0.0) }?;
            cell.fields().shortcuts_read(cell.view()).with_result_fields(|_, children| {
                pending.set_float(FloatTarget::of_view(children, source.clone(), |view| view.alpha(),
                    |view, alpha| view.set_alpha(alpha))?, "alpha", state.workspace_page_alpha(&launcher, index)?, &fade)
            })?;
        }

        let visible = state.visible_elements(&launcher)?;
        let hotseat = launcher.hotseat().ok_or_else(native_throwable_sdk::null_pointer_failure)?.rooted()?;
        let workspace_curve = config.interpolator(ANIM_WORKSPACE_SCALE, &zoom_out);
        let hotseat_curve = config.interpolator(ANIM_HOTSEAT_SCALE, &workspace_curve);
        for (view, target, property, curve) in [
            (&workspace, scale[0], &self.scale_properties[0], &workspace_curve),
            (&hotseat, hotseat_scale[0], &self.scale_properties[1], &hotseat_curve),
        ] {
            if view.member().identity() == hotseat.member().identity() {
                crate::workspace::Workspace::set_pivot_to_scale_with_self(workspace.view(), hotseat.view())?;
            }
            let get = property.clone();
            let set = property.clone();
            pending.set_float(FloatTarget::of_view(view, source.clone(), move |view| get.get(view),
                move |view, value| set.set_value(view, value))?, "multiScale", target, curve)?;
        }

        let indicator = launcher.workspace()?.acquire_on_owner()?.fields().paged.page_indicator();
        let indicator = indicator.as_ref().map(|value| value.rooted()).transpose()?;
        if let Some(indicator) = &indicator {
            unsafe { pending.set_view_alpha(indicator, source.clone(), if visible & (1 << 5) != 0 { 1.0 } else { 0.0 }, &fade) }?;
        }
        unsafe { pending.set_view_alpha(&hotseat, source.clone(), if visible & 1 != 0 { 1.0 } else { 0.0 },
            &config.interpolator(ANIM_HOTSEAT_FADE, &fade)) }?;
        hotseat.view().set_important_for_accessibility(if state.hotseat_inaccessible()? { 4 } else { 0 })?;

        let translation = config.interpolator(ANIM_WORKSPACE_TRANSLATE, &zoom_out);
        pending.set_float(FloatTarget::of_view(&workspace, source.clone(),
            |view| view.translation_x(), |view, value| view.set_translation_x(value))?,
            "translationX", scale[1], &translation)?;
        pending.set_float(FloatTarget::of_view(&workspace, source.clone(),
            |view| view.translation_y(), |view, value| view.set_translation_y(value))?,
            "translationY", scale[2], &translation)?;
        let page_curve = config.interpolator(ANIM_WORKSPACE_PAGE_TRANSLATE_X,
            &native_interpolator_client::Interpolator::decelerate(2.0));
        for index in 0..count {
            let cell = workspace.view().child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            cast_declared_view::<CellLayout>(&cell)?;
            pending.set_float(FloatTarget::of_view(&cell, source.clone(),
                |view| view.translation_x(), |view, value| view.set_translation_x(value))?,
                "translationX", state.workspace_page_translation(index)?, &page_curve)?;
        }
        let hotseat_translation = config.interpolator(ANIM_HOTSEAT_TRANSLATE, &translation);
        for view in std::iter::once(&hotseat).chain(indicator.as_ref()) {
            pending.set_float(FloatTarget::of_view(view, source.clone(),
                |view| view.translation_y(), |view, value| view.set_translation_y(value))?,
                "translationY", hotseat_scale[2], &hotseat_translation)?;
        }
        unsafe { self.animate_scrim(&launcher, state, config, pending) }
    }

    unsafe fn animate_scrim(&self, launcher: &Launcher, state: LauncherState,
        config: &crate::states::state_animation_config::StateAnimationConfig,
        pending: &mut crate::anim::pending_animation::PendingAnimation)
        -> Result<(), CallbackFailure> {
        use crate::{anim::pending_animation::{ColorTarget, FloatTarget}, states::state_animation_config::ANIM_SCRIM_FADE};
        let linear = launcher.class_statics().interpolator_fields.linear();
        let curve = config.interpolator(ANIM_SCRIM_FADE, &linear);
        let scrim = launcher.drag_layer()?.acquire_on_owner()?.fields().workspace_drag_scrim()?;
        let source = launcher.activity_source()?;
        let lifetime = source.clone();
        let get = Rc::downgrade(&scrim);
        let set = get.clone();
        pending.set_float(FloatTarget::new(Rc::as_ptr(&scrim) as usize,
            move || lifetime.try_rooted().map(|source| source.is_some()),
            move || get.upgrade().map(|scrim| scrim.progress()).ok_or_else(native_throwable_sdk::null_pointer_failure),
            move |value| set.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.set_progress(value)),
            "scrimProgress", state.workspace_background_alpha()?, &curve)?;

        let sysui = launcher.root_view()?.acquire_on_owner()?.fields().scrim()?;
        let lifetime = source.clone();
        let get = Rc::downgrade(&sysui);
        let set = get.clone();
        pending.set_float(FloatTarget::new(Rc::as_ptr(&sysui) as usize,
            move || lifetime.try_rooted().map(|source| source.is_some()),
            move || get.upgrade().map(|scrim| scrim.progress()).ok_or_else(native_throwable_sdk::null_pointer_failure),
            move |value| unsafe { set.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.set_progress(value) }),
            "sysuiProgress", if state.has_sysui_scrim()? { 1.0 } else { 0.0 }, &curve)?;

        if let Some(scrim) = launcher.scrim_view_nullable() {
            let end = state.workspace_scrim_color(launcher)? as i32;
            let view = scrim.acquire_on_owner()?;
            let get = view.downgrade()?;
            let set = get.clone();
            pending.set_color(ColorTarget::new(get.identity(),
                move || source.try_rooted().map(|source| source.is_some()),
                move || Ok(get.upgrade_on_owner()?.fields().background_color() as i32),
                move |color| set.rooted()?.view().set_background_color(color as u32)),
                "backgroundColor", end, &curve)?;
        }
        Ok(())
    }
}
