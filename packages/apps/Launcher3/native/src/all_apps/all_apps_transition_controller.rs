// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AllAppsTransitionController allocation, cold initialization and
//! direct NORMAL StateHandler path. The same object is its DP listener, even
//! when the final VibratorWrapper initialization fails after registration.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{anim::animated_float::AnimatedFloat,device_profile::DeviceProfile,
    launcher::Launcher,launcher_state::LauncherState,
    util::{multi_value_alpha::MultiValueAlpha,multi_property_factory::{MultiPropertyFactory,Property,Aggregator},
        system_ui_controller::{SystemUiControllerOwner,UI_STATE_ALL_APPS,FLAG_DARK_NAV,FLAG_LIGHT_NAV},
        vibrator_wrapper::VibratorWrapper},
    views::scrim_view::{ScrimDrawingController, ScrimView}};
use super::launcher_all_apps_container_view::LauncherAllAppsContainerView;
use native_activity_client::ActivitySource;
use native_handler_runtime::CallbackFailure;
use native_view_client::{ViewMember, ViewWeak};
use std::{cell::{Cell,RefCell},rc::{Rc,Weak},sync::Arc};

#[derive(Clone,Default)]
struct Views {
    scrim: Option<ViewMember<ScrimView>>,
    apps: Option<ViewMember<LauncherAllAppsContainerView>>,
    header: Option<Rc<AppsHeader>>,
}

struct AppsHeader(ViewWeak<LauncherAllAppsContainerView>);

impl ScrimDrawingController for AppsHeader {
    unsafe fn draw_on_scrim_with_scale(&self, canvas: &native_canvas_sdk::Canvas, scale: f32)
        -> Result<(), CallbackFailure> {
        let apps = self.0.upgrade_on_owner()?;
        unsafe { apps.fields().draw_on_scrim_with_scale(apps.view(), canvas, scale) }
    }
}
pub struct AllAppsTransitionController{
    launcher:Weak<Launcher>,activity_source:ActivitySource,
    all_app_scale:AnimatedFloat,
    nav_scrim_flag:Cell<i32>,is_vertical_layout:Cell<bool>,should_control_keyboard:Cell<bool>,
    shift_range:Cell<f32>,progress:Cell<f32>,is_tablet:Cell<bool>,has_scale_effect:Cell<bool>,
    views:RefCell<Rc<Views>>,
    alpha:RefCell<Option<Rc<MultiValueAlpha>>>,translation_y:RefCell<Option<Rc<MultiPropertyFactory>>>,
    vibrator:RefCell<Option<Arc<VibratorWrapper>>>,
}
impl AllAppsTransitionController{
    pub fn new(launcher:&Rc<Launcher>)->Result<Rc<Self>,CallbackFailure>{
        let source=launcher.activity_source()?;
        let value=Rc::new_cyclic(|same:&Weak<Self>|{
            let callback=same.clone();Self{launcher:Rc::downgrade(launcher),
                activity_source:source,
                all_app_scale:AnimatedFloat::new(Rc::new(move||callback.upgrade()
                    .ok_or_else(||crate::boundary("same AllApps controller callback source retired"))?.on_scale_progress_changed())),
                nav_scrim_flag:Cell::new(0),is_vertical_layout:Cell::new(false),should_control_keyboard:Cell::new(false),
                shift_range:Cell::new(0.0),progress:Cell::new(0.0),is_tablet:Cell::new(false),has_scale_effect:Cell::new(false),
                views:RefCell::new(Rc::new(Views::default())),
                alpha:RefCell::new(None),translation_y:RefCell::new(None),vibrator:RefCell::new(None)}
        });
        let profile=launcher.device_profile()?;
        value.progress.set(1.0);value.is_vertical_layout.set(profile.is_vertical_bar_layout());value.is_tablet.set(profile.is_tablet);
        let dark=crate::util::themes::attr_boolean(&launcher.base.constructor_context()?,crate::r::ISMAINCOLORDARK)?;
        value.nav_scrim_flag.set(if dark{FLAG_DARK_NAV}else{FLAG_LIGHT_NAV});
        value.shift_range.set(profile.layout().all_apps_shift_range as f32);
        value.all_app_scale.set_value_direct(1.0);
        let listener=crate::views::activity_context::DeviceProfileListener::for_transition(&value);
        launcher.add_on_device_profile_change_listener(&listener)?;
        // The expression evaluates getApplicationContext BEFORE INSTANCE.get,
        // including a cached MTI hit. The issuer argument is only Native metadata.
        let application=launcher.base.application_context()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let application=application.into_inward(&crate::image::class_fields()?.application_source_binding()?)?;
        let vibrator=VibratorWrapper::get(&application)?;
        let old=value.vibrator.replace(Some(vibrator));drop(old);Ok(value)
    }
    fn launcher(&self)->Result<Rc<Launcher>,CallbackFailure>{self.launcher.upgrade()
        .ok_or_else(||crate::boundary("AllApps controller lost its actual Activity source"))}
    pub fn original_activity_source(&self)->&ActivitySource{&self.activity_source}
    pub fn shift_range(&self)->f32{self.shift_range.get()}
    pub fn progress(&self)->f32{self.progress.get()}
    pub fn is_vertical_layout(&self)->bool{self.is_vertical_layout.get()}
    pub fn on_device_profile_changed(&self,profile:&Arc<DeviceProfile>)->Result<(),CallbackFailure>{
        self.is_vertical_layout.set(profile.is_vertical_bar_layout());
        self.shift_range.set(profile.layout().all_apps_shift_range as f32);
        if self.is_vertical_layout.get(){let launcher=self.launcher()?;
            launcher.hotseat().ok_or_else(native_throwable_sdk::null_pointer_failure)?.rooted()?.view().set_translation_y(0.0)?;
            launcher.workspace()?.acquire_on_owner()?.fields().paged.page_indicator()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.rooted()?.view().set_translation_y(0.0)?;
        }
        self.is_tablet.set(profile.is_tablet);Ok(())
    }
    pub fn setup_views(&self,scrim:Option<&ViewMember<ScrimView>>,apps:&ViewMember<LauncherAllAppsContainerView>)
        ->Result<(),CallbackFailure>{
        self.assign_views(Some(scrim.cloned()),None)?;
        self.assign_views(None,Some(Some(apps.clone())))?;
        apps.acquire_on_owner()?.fields().set_scrim_view(scrim)?;
        let alpha=Rc::new(MultiValueAlpha::new(apps.weak_binding()?.into_erased(), 2)?);
        let old=self.alpha.replace(Some(alpha.clone()));drop(old);alpha.set_update_visibility(true);
        let translation=Rc::new(MultiPropertyFactory::new(apps.weak_binding()?.into_erased(), Property::TranslationY, 2, Aggregator::Sum, 0.0)?);
        let old=self.translation_y.replace(Some(translation));drop(old);
        self.should_control_keyboard.set(!self.launcher()?.search_config()?.is_keyboard_sync_enabled());Ok(())
    }
    fn assign_views(&self,scrim:Option<Option<ViewMember<ScrimView>>>,
        apps:Option<Option<ViewMember<LauncherAllAppsContainerView>>>)->Result<(),CallbackFailure>{
        let old={let mut current=self.views.borrow_mut();
            let mut next=(**current).clone();if let Some(value)=scrim{next.scrim=value;}
            if let Some(value)=apps{
                next.header = value.as_ref().map(|view| view.weak_binding().map(|weak| Rc::new(AppsHeader(weak))))
                    .transpose()?;
                next.apps=value;
            }
            std::mem::replace(&mut *current,Rc::new(next))};
        drop(old);Ok(())
    }
    pub unsafe fn set_progress(&self,progress:f32)->Result<(),CallbackFailure>{
        self.progress.set(progress);
        let translation=self.translation_y.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { translation.set_value(0,self.progress.get()*self.shift_range.get()) }?;
        let launcher=self.launcher()?;launcher.on_all_apps_transition(1.0-progress)?;
        let has_scrim = progress < 0.1 && launcher.apps_view()?.acquire_on_owner()?.fields().nav_bar_scrim_height() > 0;
        launcher.system_ui_controller()?.update(UI_STATE_ALL_APPS,if has_scrim{self.nav_scrim_flag.get()}else{0})
    }
    unsafe fn apply_apps_state(&self, state: LauncherState)->Result<(),CallbackFailure>{
        unsafe { self.set_progress(state.vertical_progress()?) }?;
        let launcher = self.launcher()?;
        let visible=state.visible_elements(&launcher)?;
        let alpha=if visible&(1<<1)!=0{1.0}else{0.0};
        let values=self.alpha.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        values.set_value(0,alpha)?;
        values.set_value(1,alpha)?;
        launcher.apps_view()?.acquire_on_owner()?.fields().set_bottom_sheet_alpha(alpha)?;
        self.set_header_protection(state, launcher.state_manager()?.state())?;
        if self.progress.get() == 1.0 && self.should_control_keyboard.get() {
            let apps = launcher.apps_view()?.acquire_on_owner()?;
            apps.fields().hide_search_keyboard(apps.view())?;
        }
        Ok(())
    }

    fn set_header_protection(&self, target: LauncherState, current: LauncherState)
        -> Result<(), CallbackFailure> {
        let views = self.views.borrow().clone();
        let scrim = views.scrim.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let header = if target == LauncherState::AllApps || current == LauncherState::AllApps {
            Some(views.header.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                as Rc<dyn ScrimDrawingController>)
        } else {
            None
        };
        let scrim = scrim.acquire_on_owner()?;
        scrim.fields().set_drawing_controller(scrim.view(), header)
    }
    fn on_scale_progress_changed(&self)->Result<(),CallbackFailure>{
        Err(crate::boundary("AllApps active scale progress is not paired"))
    }
}
impl crate::statemanager::state_manager::StateHandler for AllAppsTransitionController{
    unsafe fn set_state(&self,state:LauncherState)->Result<(),CallbackFailure>{
        match state{
            LauncherState::Normal | LauncherState::Overview | LauncherState::AllApps =>
                unsafe { self.apply_apps_state(state) },
            _=>Err(crate::boundary("selected AllApps StateHandler is not paired"))
        }
    }
}

impl AllAppsTransitionController {
    pub(crate) unsafe fn animate_state(self: &Rc<Self>, state: LauncherState,
        configuration: &crate::states::state_animation_config::StateAnimationConfig,
        pending: &mut crate::anim::pending_animation::PendingAnimation) -> Result<(), CallbackFailure> {
        use crate::{anim::pending_animation::{AnimationEvents, FloatTarget}, states::state_animation_config::*};
        use native_interpolator_client::Interpolator;
        let launcher = self.launcher()?;
        let source = launcher.activity_source()?;
        let target_progress = state.vertical_progress()?;
        let linear = launcher.class_statics().interpolator_fields.linear();
        if self.progress.get() != target_progress {
            let get = Rc::downgrade(self);
            let set = get.clone();
            let live = source.clone();
            let curve = configuration.interpolator(ANIM_VERTICAL_PROGRESS, &Interpolator::decelerate(1.7));
            pending.set_float(FloatTarget::new(Rc::as_ptr(self) as usize,
                move || live.try_rooted().map(|root| root.is_some()),
                move || get.upgrade().map(|owner| owner.progress.get()).ok_or_else(native_throwable_sdk::null_pointer_failure),
                move |value| unsafe { set.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.set_progress(value) }),
                "allAppsProgress", target_progress, &curve)?;
            let owner = Rc::downgrade(self);
            pending.add_listener(&AnimationEvents::new(|| Ok(()), move |success| {
                let Some(owner) = owner.upgrade() else { return Ok(()); };
                if success && owner.progress.get() == 1.0 && owner.should_control_keyboard.get() {
                    let apps = owner.launcher()?.apps_view()?.acquire_on_owner()?;
                    apps.fields().hide_search_keyboard(apps.view())?;
                }
                Ok(())
            }))?;
        }
        let value = if state.visible_elements(&launcher)? & (1 << 1) != 0 { 1.0 } else { 0.0 };
        let alpha = self.alpha.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let fade = configuration.interpolator(ANIM_ALL_APPS_FADE, &linear);
        for (index, name) in [(0, "allAppsProgressAlpha"), (1, "allAppsPullbackAlpha")] {
            let get = Rc::downgrade(&alpha);
            let set = get.clone();
            let live = source.clone();
            pending.set_float(FloatTarget::new(Rc::as_ptr(&alpha) as usize,
                move || live.try_rooted().map(|root| root.is_some()),
                move || get.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.value(index),
                move |value| set.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.set_value(index, value)),
                name, value, &fade)?;
        }
        let apps = launcher.apps_view()?.weak_binding()?;
        let setter = apps.clone();
        let instant = Interpolator::functional(|_| 1.0);
        pending.set_float(FloatTarget::new(apps.identity(),
            move || source.try_rooted().map(|root| root.is_some()),
            move || Ok(apps.upgrade_on_owner()?.fields().bottom_sheet_alpha()),
            move |value| setter.upgrade_on_owner()?.fields().set_bottom_sheet_alpha(value)),
            "bottomSheetAlpha", value, &configuration.interpolator(ANIM_ALL_APPS_BOTTOM_SHEET_FADE, &instant))?;
        self.set_header_protection(state, launcher.state_manager()?.state())
    }
}
