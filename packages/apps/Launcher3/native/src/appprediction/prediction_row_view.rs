// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original PredictionRowView, including icon construction for an EMPTY
//! prediction bind. No positive prediction is synthesized from missing data.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{launcher::Launcher,bubble_text_view::BubbleTextView,
    views::{declared_view::DeclaredClass,activity_context::DeviceProfileListener},
    all_apps::{floating_header_view::FloatingHeaderView,floating_header_row::Rows},
    keyboard::view_group_focus_helper::SimpleFocusIndicatorHelper,
    model::{bg_data_model::ItemInfoList,data::item_info_ref::ItemInfoRef}};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::XmlParserSdkView;
use native_view_client::{ConstructorContext,View,ViewCallback,ViewCallbacks,ViewClass,ViewOverrides,ViewResult,ViewMember,ViewWeak,
    FocusListener,LongClickListener};
use std::{cell::{Cell,RefCell},rc::{Rc,Weak}};

pub struct PredictionRowView{
    activity:Weak<Launcher>,view:RefCell<Option<ViewWeak<Self>>>,
    columns:Cell<i32>,focus:RefCell<Option<Rc<SimpleFocusIndicatorHelper>>>,predicted:RefCell<Option<Vec<ItemInfoRef>>>,
    parent:RefCell<Option<ViewWeak<FloatingHeaderView>>>,enabled:Cell<bool>,long_click:RefCell<Option<Rc<LongClickListener>>>,
}
pub(crate) static CLASS: ViewClass<PredictionRowView> = ViewClass::new();
impl DeclaredClass for PredictionRowView{const NAME:&'static str="com.android.launcher3.appprediction.PredictionRowView";
    const VIEW_CLASS: &'static ViewClass<Self> = &CLASS;
}
impl PredictionRowView{
    pub unsafe fn construct(context:&ConstructorContext,attrs:Option<&XmlParserSdkView>,activity:Weak<Launcher>)->Result<ViewResult,CallbackFailure>{
        let fields=Self{activity,view:RefCell::new(None),columns:Cell::new(0),
            focus:RefCell::new(None),predicted:RefCell::new(None),parent:RefCell::new(None),enabled:Cell::new(false),long_click:RefCell::new(None)};
        let declaration = CLASS.declare::<PredictionCallbacks>(fields, Self::NAME).with_overlapping_rendering(false);
        let original = native_linear_layout_client::LinearLayout::new_subclass(context, attrs, &Self::NAME.to_utf16_vec(), declaration)?;
        let original = CLASS.own(original)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let this = original.fields();
        *this.view.borrow_mut() = Some(original.downgrade()?);
        // Original instance field initializers run after LinearLayout super.
        *this.predicted.borrow_mut()=Some(Vec::new());this.enabled.set(false);
        let all_apps=crate::image::class_fields()?.item_long_click_all_apps();
        *this.long_click.borrow_mut() = Some(Rc::new(LongClickListener::from_arc(all_apps)));
        native_linear_layout_client::LinearLayout::set_orientation(original.view(),0)?;
        let launcher=crate::views::activity_context::lookup_launcher(Some(context),&this.activity)?;
        *this.focus.borrow_mut()=Some(SimpleFocusIndicatorHelper::new(original.result(), launcher.application_context())?);
        // mActivityContext is assigned by the original lookup, not an inward
        // Application substitution. The View's same Context source roots it.
        this.columns.set(launcher.device_profile()?.num_shown_all_apps_columns);this.update_visibility()?;Ok(original.into_result())
    }
    fn original_view_field(&self)->Result<ViewWeak<Self>,CallbackFailure>{self.view.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)}
    fn original(&self) -> Result<ViewResult, CallbackFailure> {
        self.original_view_field()?.rooted()
    }
    fn activity(&self)->Result<Rc<Launcher>,CallbackFailure>{self.activity.upgrade().ok_or_else(||crate::boundary("same rooted Prediction ActivityContext required"))}
    pub fn setup(&self,parent:&ViewMember<FloatingHeaderView>,_rows:&Rows,_tabs_hidden:bool)->Result<(),CallbackFailure>{
        let old=self.parent.replace(Some(parent.weak_binding()?));drop(old);Ok(())
    }
    fn update_visibility(&self)->Result<(),CallbackFailure>{let original=self.original()?;original.view().set_visibility(if self.enabled.get(){0}else{8})?;
        let launcher = self.activity()?;
        if let Some(apps) = launcher.apps_view_nullable() {
            let apps = apps.acquire(&original.view().owner())?;
            let store = apps.fields().apps_store()?;
            if self.enabled.get() {
                store.register_icon_container(Some(&original))?;
            } else {
                store.unregister_icon_container(Some(&original))?;
            }
        }
        if crate::config::feature_flags::FeatureFlags::enable_twoline_allapps(launcher.application_context())?
            ||crate::config::feature_flags::FeatureFlags::enable_twoline_devicesearch(launcher.application_context())?{
            let count=original.view().child_count()?;for index in 0..count{let child=original.view().child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                BubbleTextView::with_base(&child, |_, view|native_text_view_client::TextView::set_max_lines(view,1))?;}}
        Ok(())
    }
    fn with_original_view<R>(&self,source:Option<&View>,call:impl FnOnce(&View)->Result<R,CallbackFailure>)->Result<R,CallbackFailure>{
        if let Some(source)=source{call(source)}else{let original=self.original()?;call(original.view())}
    }
    pub fn expected_height(&self)->Result<i32,CallbackFailure>{self.expected_height_with_source(None)}
    pub(crate) fn expected_height_in_source(&self,source:&View)->Result<i32,CallbackFailure>{self.expected_height_with_source(Some(source))}
    fn expected_height_with_source(&self,source:Option<&View>)->Result<i32,CallbackFailure>{let profile=self.activity()?.device_profile()?;let layout=profile.layout();
        let icon=layout.all_apps_icon_size_px;let padding=layout.all_apps_icon_drawable_padding_px;let size=layout.all_apps_icon_text_size_px;drop(layout);
        let text=crate::utilities::Utilities::calculate_text_height(size)?;
        let vertical=self.with_original_view(source,|view|view.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.dimension(crate::r::DIMEN_ALL_APPS_PREDICTED_ICON_VERTICAL_PADDING).map_err(|e|e.into_callback_failure()))?;
        let total=icon.wrapping_add(padding).wrapping_add(text).wrapping_add(vertical.wrapping_mul(2));
        self.with_original_view(source,|view|if view.visibility()?==8{Ok(0)}else{let geometry=view.geometry()?;Ok(total.wrapping_add(geometry[3]).wrapping_add(geometry[5]))})
    }
    pub fn should_draw(&self)->Result<bool,CallbackFailure>{let original=self.original()?;self.should_draw_in_source(original.view())}
    pub(crate) fn should_draw_in_source(&self,source:&View)->Result<bool,CallbackFailure>{Ok(source.visibility()?!=8)}
    pub fn has_visible_content(&self)->bool{self.enabled.get()}
    pub fn set_vertical_scroll(&self,scroll:i32,out:bool)->Result<(),CallbackFailure>{let original=self.original()?;self.set_vertical_scroll_in_source(&original,scroll,out)}
    pub(crate) fn set_vertical_scroll_in_source(&self,original:&ViewResult,scroll:i32,out:bool)->Result<(),CallbackFailure>{
        if !out{original.view().set_translation_y(scroll as f32)?;}original.view().set_alpha(if out{0.0}else{1.0})?;
        if original.view().visibility()?!=8{crate::anim::alpha_update_listener::update_visibility(original)?;}Ok(())
    }
    pub unsafe fn set_predicted_apps(&self,items:&ItemInfoList)->Result<(),CallbackFailure>{
        self.predicted.borrow_mut().as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?.clear();
        for item in items.iter(){if matches!(item,ItemInfoRef::Workspace(_)){
            return Err(crate::boundary("positive restored/predicted WorkspaceItemInfo collection is outside the selected absent-input prediction branch"));}}
        unsafe { self.apply_prediction_apps() }
    }
    pub unsafe fn on_device_profile_changed(&self,profile:&std::sync::Arc<crate::device_profile::DeviceProfile>)->Result<(),CallbackFailure>{
        self.columns.set(profile.num_shown_all_apps_columns);self.original()?.view().remove_all_views()?;unsafe { self.apply_prediction_apps() }
    }
    unsafe fn apply_prediction_apps(&self)->Result<(),CallbackFailure>{let original=self.original()?;
        if original.view().child_count()?!=self.columns.get(){
            while original.view().child_count()?>self.columns.get(){original.view().remove_view_at(0)?;}
            let launcher = self.activity()?;
            let inflater = launcher.apps_view()?.acquire_on_owner()?.fields().layout_inflater()?;
            while original.view().child_count()?<self.columns.get(){let child=inflater.inflate_with_attach(crate::r::LAYOUT_ALL_APPS_ICON,Some(original.view()),false)?;
                BubbleTextView::with_base(&child, |icon, view| {
                    let click=launcher.item_on_click_listener()?;view.set_click_listener(Some(&click))?;
                    let long_click=self.long_click.borrow().clone();view.set_long_click_listener(long_click.as_deref())?;
                    icon.set_long_press_timeout_factor(1.0)?;let focus=self.focus.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let listener = FocusListener::new(focus.clone(), Some(focus.enclosing()));
                    view.set_focus_listener(Some(&listener))?;
                    let params=view.layout_params()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    // Original checkcast occurs before height, width and weight
                    // stores; the LP allocation and existing margins survive.
                    native_linear_layout_client::LinearLayout::check_layout_params(&params)?;
                    let size=params.size()?;params.set_size_fields(size[0],launcher.device_profile()?.layout().all_apps_cell_height_px)?;
                    let size=params.size()?;params.set_size_fields(0,size[1])?;native_linear_layout_client::LinearLayout::set_layout_weight(&params,1.0)?;
                    original.view().add_view_default(Some(view))})?;
            }
        }
        let prediction_count=self.predicted.borrow().as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.len() as i32;
        let count=original.view().child_count()?;for index in 0..count{
            let child=original.view().child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            BubbleTextView::with_base(&child, |icon, view|{icon.reset(view)?;if prediction_count>index{
                return Err(crate::boundary("positive prediction item bind has not been selected by this restored input"));}
                view.set_visibility(if prediction_count==0{8}else{4})})?;
        }
        let enabled=prediction_count>0;if enabled!=self.enabled.get(){self.enabled.set(enabled);self.update_visibility()?;}
        let parent = self.parent.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { parent.upgrade_on_owner()?.fields().on_height_updated() }
    }
    fn dp_listener(&self)->Result<DeviceProfileListener,CallbackFailure>{DeviceProfileListener::for_view(&self.original()?)}
}
struct PredictionCallbacks;

impl ViewOverrides<PredictionRowView> for PredictionCallbacks {
    const CALLBACKS: ViewCallbacks<PredictionRowView> = ViewCallbacks {
        on_measure: Some(measure),
        dispatch_draw: Some(draw),
        on_attached_to_window: Some(attach),
        on_detached_from_window: Some(detach),
        ..ViewCallbacks::INHERITED
    };
}

fn measure(entry: ViewCallback<'_, PredictionRowView>, width: i32, _height: i32) -> Result<(), CallbackFailure> {
    let fields = entry.fields();
    let height = fields.expected_height()? & 0x3fff_ffff | 0x4000_0000;
    native_linear_layout_client::LinearLayout::on_measure_super(entry.view(), width, height)?;
    fields.update_visibility()
}

fn draw(entry: ViewCallback<'_, PredictionRowView>, canvas: &native_canvas_sdk::Canvas) -> Result<(), CallbackFailure> {
    entry.fields().focus.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?.draw(canvas)?;
    entry.view().super_dispatch_draw(canvas)
}

fn attach(entry: ViewCallback<'_, PredictionRowView>) -> Result<(), CallbackFailure> {
    entry.view().on_attached_to_window_super()?;
    entry.fields().activity()?.add_on_device_profile_change_listener(&entry.fields().dp_listener()?)
}

fn detach(entry: ViewCallback<'_, PredictionRowView>) -> Result<(), CallbackFailure> {
    entry.view().on_detached_from_window_super()?;
    entry.fields().activity()?.remove_on_device_profile_change_listener(&entry.fields().dp_listener()?)
}
