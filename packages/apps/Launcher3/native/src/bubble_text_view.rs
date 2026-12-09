// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original BubbleTextView on the SAME Framework TextView allocation. APP
//! fields contain no second text engine, Resources, Context cache or View.
use crate::{check_long_press_helper::CheckLongPressHelper,launcher::Launcher,
    icons::{fast_bitmap_drawable::FastBitmapDrawable,icon_cache::{IconLoadRequest,ItemInfoUpdateReceiver}},
    model::data::{item_info_with_icon::ItemInfoWithIcon,item_info_ref::ItemInfoRef,
        app_info::AppInfo,workspace_item_info::WorkspaceItemInfo},
    notification_dot::dot_renderer::{DotRenderer,DrawParams},
    util::multi_translate_delegate::MultiTranslateDelegate};
use native_color_state_list_client::ColorStateList;
use native_handler_runtime::CallbackFailure;
use native_text_view_client::{TextView,Ellipsize};
use native_view_client::{AccessibilityDelegate, ConstructorContext, DrawableState, ScopedViewResult,
    View, ViewCallback, ViewCallbacks, ViewClass, ViewInterfaces, ViewOverrides, ViewResult};
use std::{cell::{Cell,RefCell},marker::PhantomData,rc::{Rc,Weak},sync::{Arc,Mutex}};

pub const DISPLAY_WORKSPACE:i32=0;
pub const DISPLAY_ALL_APPS:i32=1;
pub const DISPLAY_FOLDER:i32=2;
pub const DISPLAY_TASKBAR:i32=5;
pub const DISPLAY_SEARCH_RESULT:i32=6;
pub const DISPLAY_SEARCH_RESULT_SMALL:i32=7;

/// Original class-static MATCHER, under this same Application/image's static
/// root. A constructor failure is retained, not retried as a second successful
/// matcher or replaced by a no-state comparison object.
pub struct BubbleTextViewClassFields{
    monitor:native_monitor_client::Monitor,
    matcher:Mutex<MatcherInitialization>,
}
enum MatcherInitialization{
    Empty,Constructing,
    Complete(Result<Arc<crate::search::string_matcher_utility::StringMatcher>,CallbackFailure>),
}
impl BubbleTextViewClassFields{
    pub fn new()->Self{Self{monitor:native_monitor_client::Monitor::new(),
        matcher:Mutex::new(MatcherInitialization::Empty)}}
    fn matcher(&self)->Result<Arc<crate::search::string_matcher_utility::StringMatcher>,CallbackFailure>{
        let _initialization=self.monitor.enter();
        {
            let mut slot=self.matcher.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match &*slot{
                MatcherInitialization::Complete(result)=>return result.clone(),
                MatcherInitialization::Constructing=>return Err(missing("BubbleTextView MATCHER read before original initialization assignment")),
                MatcherInitialization::Empty=>*slot=MatcherInitialization::Constructing,
            }
        }
        // No storage loan spans Locale/ICU/Throwable calls, but the original
        // same class-root initialization monitor remains held through commit.
        let result=crate::search::string_matcher_utility::StringMatcher::get_instance().map(Arc::new);
        let mut slot=self.matcher.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        *slot=MatcherInitialization::Complete(result.clone());drop(slot);result
    }
}

pub struct BubbleTextView{
    // Constructor source metadata only, available during super's virtual
    // callbacks. This does not assign Android mActivity before its real site.
    application:native_application_client::InwardApplicationContext,
    activity:RefCell<Option<Weak<Launcher>>>,
    
    scale_for_reorder_bounce:Cell<f32>,
    translate_delegate:RefCell<Option<MultiTranslateDelegate>>,
    break_points:RefCell<Option<Vec<i32>>>,
    last_original_text:RefCell<Option<Vec<u16>>>,
    last_modified_text:RefCell<Option<Vec<u16>>>,
    icon:RefCell<Option<Arc<FastBitmapDrawable>>>,
    icon_load_request:RefCell<Option<Arc<IconLoadRequest>>>,
    original_view:RefCell<Option<native_view_client::ViewWeak>>,
    center_vertically:Cell<bool>,
    display:Cell<i32>,
    long_press_helper:RefCell<Option<Rc<CheckLongPressHelper>>>,
    layout_horizontal:Cell<bool>,
    is_rtl:Cell<bool>,
    icon_size:Cell<i32>,
    hide_badge:Cell<bool>,
    is_icon_visible:Cell<bool>,
    text_color:Cell<u32>,
    text_color_state_list:RefCell<Option<ColorStateList>>,
    text_alpha:Cell<f32>,
    dot_info:RefCell<Option<Arc<crate::dot::dot_info::DotInfo>>>,
    dot_renderer:RefCell<Option<Arc<DotRenderer>>>,
    dot_params:RefCell<Option<DrawParams>>,
    force_hide_dot:Cell<bool>,
    dot_scale_anim:RefCell<Option<native_value_animator_client::ObjectAnimator>>,
    stay_pressed:Cell<bool>,
    ignore_pressed_state_change:Cell<bool>,
    disable_relayout:Cell<bool>,
    enable_icon_update_animation:Cell<bool>,
}
static CLASS: ViewClass<BubbleTextView> = ViewClass::new();
type BubbleProjection = fn(&ScopedViewResult<'_>, &mut dyn FnMut(&BubbleTextView))
    -> Result<(), CallbackFailure>;
pub(crate) static BUBBLE_BASE: ViewInterfaces<BubbleProjection> = ViewInterfaces::new();

pub(crate) trait BubbleFields: Sized + 'static {
    fn class() -> &'static ViewClass<Self>;
    fn bubble(&self) -> &BubbleTextView;
}

impl BubbleFields for BubbleTextView {
    fn class() -> &'static ViewClass<Self> { &CLASS }
    fn bubble(&self) -> &BubbleTextView { self }
}

pub(crate) struct BubbleCallbacks<T>(PhantomData<fn(T)>);

impl<T: BubbleFields> BubbleCallbacks<T> {
    pub(crate) const PROJECTION: BubbleProjection = |result, read| {
        let view = T::class().borrow(result)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        read(view.fields().bubble());
        Ok(())
    };
}

impl<T: BubbleFields> ViewOverrides<T> for BubbleCallbacks<T> {
    const CALLBACKS: ViewCallbacks<T> = ViewCallbacks {
        on_measure: Some(|receiver, width, height| {
            receiver.fields().bubble().measure(receiver.view(), width, height)
        }),
        on_draw: Some(|receiver, canvas| unsafe {
            receiver.fields().bubble().draw(receiver.view(), canvas)
        }),
        on_size_changed: Some(|receiver, _, _, _, _| {
            receiver.fields().bubble().check_for_ellipsis(receiver.view())
        }),
        // TextView's original protected template body is empty. The subclass
        // reads its current text on both the size and text callbacks.
        on_text_changed: Some(|receiver, _, _, _, _| {
            receiver.fields().bubble().check_for_ellipsis(receiver.view())
        }),
        on_visibility_aggregated: Some(|receiver, visible| {
            TextView::on_visibility_aggregated(receiver.view(), visible)?;
            let icon = receiver.fields().bubble().icon.borrow().clone();
            if let Some(icon) = icon {
                icon.drawable().set_visible(visible, false)?;
            }
            Ok(())
        }),
        on_create_drawable_state: Some(drawable_state::<T>),
        set_text_color: Some(|receiver, color| {
            receiver.fields().bubble().set_text_color(receiver.view(), color)
        }),
        set_text_color_list: Some(|receiver, colors| {
            receiver.fields().bubble().set_text_colors(receiver.view(), colors)
        }),
        request_layout: Some(|receiver| {
            if !receiver.fields().bubble().disable_relayout.get() {
                receiver.view().request_layout_super()?;
            }
            Ok(())
        }),
        set_accessibility_delegate: Some(accessibility_delegate::<T>),
        on_touch_event: Some(|receiver, event| unsafe {
            receiver.fields().bubble().on_touch(receiver.view(), event)
        }),
        cancel_long_press: Some(|receiver| unsafe {
            receiver.fields().bubble().cancel_long_press(receiver.view())
        }),
        ..ViewCallbacks::INHERITED
    };
}
impl BubbleTextView{
    const NAME_UTF16: [u16; Self::NAME.len()] =
        native_activity_client::image::ascii_class(Self::NAME);

    pub(crate) const NAME: &'static str = "com.android.launcher3.BubbleTextView";

    pub(crate) fn is_instance(result: &ScopedViewResult<'_>) -> bool {
        BUBBLE_BASE.get(result).is_some()
    }

    pub(crate) fn with_base<R>(
        result: &ScopedViewResult<'_>,
        read: impl FnOnce(&Self, &View) -> Result<R, CallbackFailure>,
    ) -> Result<R, CallbackFailure> {
        let project = BUBBLE_BASE.get(result)
            .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let mut read = Some(read);
        let mut output = None;
        project(result, &mut |base| {
            if let Some(read) = read.take() {
                output = Some(read(base, result.view()));
            }
        })?;
        output.ok_or_else(|| missing("BubbleTextView declaration did not project its original base"))?
    }

    unsafe fn on_touch(&self,view:&View,event:native_motion_event_client::BorrowedMotionEvent<'_>)->Result<bool,CallbackFailure>{
        if event.action()?==0&&self.should_ignore_touch_down(view,event.x(0)?,event.y(0)?)?{return Ok(false);}
        if view.is_long_clickable()?{
            let _handled=view.super_on_touch_event(event)?;
            let helper=self.long_press_helper.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            
            unsafe { helper.on_touch(view,event) }?;Ok(true)
        }else{view.super_on_touch_event(event)}
    }
    fn should_ignore_touch_down(&self,view:&View,x:f32,y:f32)->Result<bool,CallbackFailure>{
        if self.display.get()==DISPLAY_TASKBAR{return Ok(false);}
        let p=view.padding()?;if y<p[1]as f32||x<p[0]as f32{return Ok(true);}
        let b=view.bounds()?;
        Ok(y>b[3].wrapping_sub(b[1]).wrapping_sub(p[3])as f32||x>b[2].wrapping_sub(b[0]).wrapping_sub(p[2])as f32)
    }
    unsafe fn cancel_long_press(&self,view:&View)->Result<(),CallbackFailure>{
        view.super_cancel_long_press()?;
        let helper=self.long_press_helper.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { helper.cancel_long_press(view) }
    }
    fn zeroed(application:native_application_client::InwardApplicationContext)->Self{Self{application,
        activity:RefCell::new(None),scale_for_reorder_bounce:Cell::new(0.0),
        translate_delegate:RefCell::new(None),break_points:RefCell::new(None),
        last_original_text:RefCell::new(None),last_modified_text:RefCell::new(None),icon:RefCell::new(None),
        icon_load_request:RefCell::new(None),original_view:RefCell::new(None),
        center_vertically:Cell::new(false),display:Cell::new(0),long_press_helper:RefCell::new(None),
        layout_horizontal:Cell::new(false),is_rtl:Cell::new(false),icon_size:Cell::new(0),
        hide_badge:Cell::new(false),is_icon_visible:Cell::new(false),text_color:Cell::new(0),
        text_color_state_list:RefCell::new(None),text_alpha:Cell::new(0.0),dot_info:RefCell::new(None),
        dot_renderer:RefCell::new(None),dot_params:RefCell::new(None),force_hide_dot:Cell::new(false),
        dot_scale_anim:RefCell::new(None),
        stay_pressed:Cell::new(false),ignore_pressed_state_change:Cell::new(false),
        disable_relayout:Cell::new(false),enable_icon_update_animation:Cell::new(false)}}

    /// Actual two/three-argument XML constructor. The finite LoadedApk caller
    /// supplies the same lookupContext relation; themed Context is still the
    /// original super argument for all Resources/Theme/TextView operations.
    pub fn construct(
        context: &ConstructorContext,
        attrs: Option<&native_system_resources_client::XmlParserSdkView>,
        style: i32,
        activity: Weak<Launcher>,
    ) -> Result<ViewResult, CallbackFailure> {
        let declaration = CLASS.declare::<BubbleCallbacks<Self>>(Self::new_base(&activity)?, Self::NAME)
            .with_interfaces(&BUBBLE_BASE, &BubbleCallbacks::<Self>::PROJECTION);
        let result = TextView::new_styled_subclass(context, attrs, style, &Self::NAME_UTF16, declaration)?;
        {
            let view = CLASS.borrow(&result)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
            view.fields().finish_construction(&result, context, attrs, style, activity)?;
        }
        Ok(result)
    }
    pub(crate) fn new_base(activity:&Weak<Launcher>)->Result<Self,CallbackFailure>{
        crate::image::class_fields()?.bubble_text_view_fields.matcher()?;
        let application=activity.upgrade().ok_or_else(||missing("same constructor Activity source retired"))?
            .application_context().clone();
        Ok(Self::zeroed(application))
    }
    /// Original BubbleTextView super body on the SAME most-derived object.
    pub(crate) fn finish_construction(&self,result:&ViewResult,context:&ConstructorContext,
        attrs:Option<&native_system_resources_client::XmlParserSdkView>,style:i32,
        activity:Weak<Launcher>)->Result<(),CallbackFailure>{
        *self.original_view.borrow_mut()=Some(result.weak_binding()?);
        // Original instance field initializers follow super, including the
        // zero text-alpha observed by super's virtual setTextColor earlier.
        self.scale_for_reorder_bounce.set(1.0);
        *self.translate_delegate.borrow_mut()=Some(MultiTranslateDelegate::new(result.weak_binding()?)?);
        self.is_icon_visible.set(true);self.text_alpha.set(1.0);
        *self.activity.borrow_mut()=Some(activity);
        
        let theme=context.theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut parser=attrs.map(|attrs|native_system_resources_client::XmlResourceParser::from_sdk_view(attrs.clone())
            .map_err(|_|missing("BubbleTextView received an invalid original AttributeSet"))).transpose()?;
        let mut array=match parser.as_mut(){
            Some(parser)=>theme.obtain_styled_attributes_xml_classified(parser,&crate::r::BUBBLETEXTVIEW,style as u32,0)?,
            None=>theme.obtain_styled_attributes_null_classified(&crate::r::BUBBLETEXTVIEW,style as u32,0)?,
        };
        self.layout_horizontal.set(array.get_boolean_classified(crate::r::BUBBLETEXTVIEW_LAYOUTHORIZONTAL,false)?);
        let resources=result.view().resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.is_rtl.set(resources.configuration()?.layout_direction()?==1);
        let grid=self.activity()?.device_profile()?;
        self.display.set(array.get_integer(crate::r::BUBBLETEXTVIEW_ICONDISPLAY,DISPLAY_WORKSPACE)?);
        let default_icon_size=match self.display.get(){
            DISPLAY_WORKSPACE=>{
                let text_size=grid.layout().icon_text_size_px as f32;
                TextView::set_text_size(result.view(),0,text_size)?;
                let padding=grid.layout().icon_drawable_padding_px;
                TextView::set_compound_drawable_padding(result.view(),padding)?;
                let size=grid.layout().icon_size_px;self.center_vertically.set(grid.is_scalable_grid);size
            },
            DISPLAY_ALL_APPS=>{
                let text_size=grid.layout().all_apps_icon_text_size_px;
                TextView::set_text_size(result.view(),0,text_size)?;
                let padding=grid.layout().all_apps_icon_drawable_padding_px;
                TextView::set_compound_drawable_padding(result.view(),padding)?;
                let size=grid.layout().all_apps_icon_size_px;size
            },
            DISPLAY_FOLDER=>{
                let text_size=grid.layout().folder_child_text_size_px as f32;
                TextView::set_text_size(result.view(),0,text_size)?;
                let padding=grid.layout().folder_child_drawable_padding_px;
                TextView::set_compound_drawable_padding(result.view(),padding)?;
                let size=grid.layout().folder_child_icon_size_px;size
            },
            DISPLAY_SEARCH_RESULT=>{
                let text_size=grid.layout().all_apps_icon_text_size_px;
                TextView::set_text_size(result.view(),0,text_size)?;
                result.view().resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .dimension(crate::r::SEARCH_ROW_ICON_SIZE).map_err(|error|error.into_callback_failure())?
            },
            DISPLAY_SEARCH_RESULT_SMALL=>result.view().resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .dimension(crate::r::SEARCH_ROW_SMALL_ICON_SIZE).map_err(|error|error.into_callback_failure())?,
            _=>{let size=grid.layout().icon_size_px;size},
        };
        // This original assignment overrides the workspace scalable value.
        self.center_vertically.set(array.get_boolean_classified(crate::r::BUBBLETEXTVIEW_CENTERVERTICALLY,false)?);
        self.icon_size.set(array.get_dimension_pixel_size(crate::r::BUBBLETEXTVIEW_ICONSIZEOVERRIDE,default_icon_size)?);
        array.recycle_classified()?;
        *self.long_press_helper.borrow_mut()=Some(CheckLongPressHelper::new(result)?);
        *self.dot_params.borrow_mut()=Some(DrawParams::default());
        TextView::set_ellipsize(result.view(),Some(Ellipsize::End))?;
        // The actual LauncherAccessibilityDelegate remains the original field
        // supplied by Launcher.onCreate, not a nullable default or fake object.
        self.activity()?.accessibility_delegate()?.install_on(result.view())?;
        self.set_text_alpha(result.view(),1.0)?;
        Ok(())
    }
    fn activity(&self)->Result<Rc<Launcher>,CallbackFailure>{
        self.activity.borrow().as_ref().and_then(Weak::upgrade)
            .ok_or_else(||missing("BubbleTextView escaped its original ActivityContext root"))
    }
    fn modified_color(&self)->u32{
        let alpha=self.text_alpha.get();if alpha==0.0{return 0;}
        let alpha=native_java_math_sdk::round_float((self.text_color.get()>>24) as f32*alpha);
        (self.text_color.get()&0x00ff_ffff)|((alpha.clamp(0,255) as u32)<<24)
    }
    pub fn set_text_color(&self,view:&View,color:u32)->Result<(),CallbackFailure>{
        self.text_color.set(color);
        let retired=self.text_color_state_list.borrow_mut().take();drop(retired);
        TextView::set_text_color(view,self.modified_color())
    }
    pub fn set_text_colors(&self,view:&View,colors:Option<ColorStateList>)->Result<(),CallbackFailure>{
        let colors=colors.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.text_color.set(colors.default_color());
        let retired=self.text_color_state_list.replace(Some(colors.clone()));drop(retired);
        if self.text_alpha.get()==1.0{TextView::set_text_colors(view,Some(&colors))}
        else{TextView::set_text_color(view,self.modified_color())}
    }
    pub fn set_text_alpha(&self,view:&View,alpha:f32)->Result<(),CallbackFailure>{
        self.text_alpha.set(alpha);
        let colors=self.text_color_state_list.borrow().clone();
        if let Some(colors)=colors{self.set_text_colors(view,Some(colors))}
        else{TextView::set_text_color(view,self.modified_color())}
    }
    pub fn set_text_visibility(&self,view:&View,visible:bool)->Result<(),CallbackFailure>{
        self.set_text_alpha(view,if visible{1.0}else{0.0})
    }
    pub fn set_icon(&self,view:&View,icon:Option<Arc<FastBitmapDrawable>>)->Result<(),CallbackFailure>{
        if self.is_icon_visible.get(){self.apply_compound_drawables(view,icon.as_ref().map(|icon|icon.drawable()))?;}
        let retired=self.icon.replace(icon);drop(retired);
        let icon=self.icon.borrow().clone();
        if let Some(icon)=icon{icon.drawable().set_visible(view.window_visibility()?==0&&view.is_shown()?,false)?;}
        Ok(())
    }
    fn apply_compound_drawables(&self,view:&View,icon:Option<&native_drawable_client::Drawable>)
        ->Result<(),CallbackFailure>{
        let Some(icon)=icon else{return Ok(());};
        self.disable_relayout.set(self.icon.borrow().is_some());
        icon.set_bounds([0,0,self.icon_size.get(),self.icon_size.get()])?;
        if self.layout_horizontal.get(){TextView::set_compound_drawables_relative(view,[Some(icon),None,None,None])?;}
        else{TextView::set_compound_drawables(view,[None,Some(icon),None,None])?;}
        if self.enable_icon_update_animation.get(){
            let previous=self.icon.borrow().clone();
            if let Some(previous)=previous.filter(|icon|icon.is_placeholder()){
                // The actual active View is the animation's complete external
                // root; the Application issuer is its same enclosing code/
                // component source, not a code-only object in the APP payload.
                previous.animate_icon_update(icon,view,self.application.source_binding())?;
            }
        }
        // Original normal-only suffix: a failure above leaves this prefix.
        self.disable_relayout.set(false);Ok(())
    }
    pub fn apply_icon_and_label(&self,view:&View,info:&ItemInfoRef)->Result<(),CallbackFailure>{
        let mut flags=if matches!(self.display.get(),DISPLAY_WORKSPACE|DISPLAY_FOLDER|DISPLAY_TASKBAR){
            crate::icons::bitmap_info::FLAG_THEMED}else{0};
        if self.hide_badge.get(){flags|=crate::icons::bitmap_info::FLAG_NO_BADGE;}
        let context=view.context()?;
        
        // Same original method; its owner reads the live receiver fields at
        // both original points without retaining a row lock across the factory.
        let icon=info.new_icon(&context,flags)?;
        self.dot_params.borrow_mut().as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?.app_color=icon.icon_color() as u32;
        let context=view.context()?;
        let theme=context.theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let color=crate::graphics::graphics_utils::attr_color(&theme,crate::r::NOTIFICATIONDOTCOLOR)? as u32;
        self.dot_params.borrow_mut().as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?.dot_color=color;
        self.set_icon(view,Some(icon))?;
        self.apply_label(view,info)
    }
    pub fn apply_label(&self,view:&View,info:&ItemInfoRef)->Result<(),CallbackFailure>{
        if let Some(label)=info.read(|info|info.title.clone()){
            let retired=self.last_original_text.replace(Some(label.clone()));drop(retired);
            let retired=self.last_modified_text.replace(self.last_original_text.borrow().clone());drop(retired);
            let matcher=crate::image::class_fields()?.bubble_text_view_fields.matcher()?;
            let points=crate::search::string_matcher_utility::get_list_of_breakpoints(&label,&matcher);
            let retired=self.break_points.replace(Some(points));drop(retired);
            TextView::set_text(view,Some(&label))?;
        }
        if let Some(description)=info.read(|info|info.content_description.clone()){
            if read_icon(info,ItemInfoWithIcon::is_disabled)?{
                return Err(missing("BubbleTextView original disabled_app_label formatted resource is not paired"));
            }
            view.set_content_description(Some(&description))?;
        }
        Ok(())
    }
    /// Same original ItemInfo tag: no flattened Intent, copied row or separate
    /// BTV tag cache. The independent code root covers its final release.
    fn set_item_info(&self,view:&View,info:&ItemInfoRef)->Result<(),CallbackFailure>{
        
        let tag=crate::model_item_tag::value(info.clone());
        view.set_tag(Some(&tag))
    }
    fn tagged_item(&self,view:&View)->Result<Option<ItemInfoRef>,CallbackFailure>{
        Ok(view.tag()?.as_ref().and_then(crate::model_item_tag::read))
    }
    pub fn apply_from_workspace_item(&self,view:&View,info:Arc<Mutex<WorkspaceItemInfo>>)
        ->Result<(),CallbackFailure>{
        let info=ItemInfoRef::Workspace(info);
        self.apply_icon_and_label(view,&info)?;
        self.set_item_info(view,&info)?;
        self.apply_loading_state(&info)?;
        self.apply_dot_state(view,&info,false)?;
        self.set_download_state_content_description(&info,read_icon(&info,ItemInfoWithIcon::progress_level)?)
    }
    pub fn apply_from_application_info(&self,view:&View,info:Arc<Mutex<AppInfo>>)
        ->Result<(),CallbackFailure>{
        let info=ItemInfoRef::App(info);
        self.apply_icon_and_label(view,&info)?;
        self.set_item_info(view,&info)?;
        self.verify_high_res(view)?;
        if read_icon(&info,|info|info.runtime_status_flags)?&((1<<10)|(1<<11))!=0{
            return Err(missing("selected BubbleTextView installation-progress Drawable is not paired"));
        }
        self.apply_dot_state(view,&info,false)?;
        self.set_download_state_content_description(&info,read_icon(&info,ItemInfoWithIcon::progress_level)?)
    }
    pub fn apply_from_item_info_with_icon(&self,view:&View,info:&ItemInfoRef)
        ->Result<(),CallbackFailure>{
        self.apply_icon_and_label(view,info)?;
        self.set_item_info(view,info)?;
        self.verify_high_res(view)?;
        self.set_download_state_content_description(info,read_icon(info,ItemInfoWithIcon::progress_level)?)
    }
    fn apply_loading_state(&self,info:&ItemInfoRef)->Result<(),CallbackFailure>{
        let loading=read_icon(info,|info|info.runtime_status_flags&(1<<11)!=0)?
            ||match info{ItemInfoRef::Workspace(info)=>{
                let info=info.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                info.status&3!=0&&info.status&(1<<3)==0
            },_=>return Err(missing("applyLoadingState requires its original WorkspaceItemInfo cast"))}
            ||read_icon(info,|info|info.runtime_status_flags&(1<<10)!=0)?;
        if loading{return Err(missing("selected BubbleTextView preload/progress state is not paired"));}
        // Original flag operand is evaluated even though this overload's
        // PreloadIconDrawable argument is null. It is not folded away.
        let _=crate::config::feature_flags::FeatureFlags::enable_download_app_ux_v2(&self.application)?;
        Ok(())
    }
    fn set_download_state_content_description(&self,info:&ItemInfoRef,_progress:i32)
        ->Result<(),CallbackFailure>{
        if read_icon(info,|info|info.runtime_status_flags)?&((1<<10)|(1<<11))!=0{
            return Err(missing("selected BubbleTextView percentage/installing description is not paired"));
        }
        Ok(())
    }
    pub fn apply_dot_state(&self,view:&View,info:&ItemInfoRef,animate:bool)
        ->Result<(),CallbackFailure>{
        if self.icon.borrow().is_none(){return Ok(());}
        let was_dotted=self.dot_info.borrow().is_some();
        let dot=self.activity()?.get_dot_info_for_item(info)?;
        let retired=self.dot_info.replace(dot);drop(retired);
        let is_dotted=self.dot_info.borrow().is_some();
        let scale=if is_dotted{1.0}else{0.0};
        let profile=self.activity()?.device_profile()?;
        let renderer=if self.display.get()==DISPLAY_ALL_APPS{
            profile.dot_renderer_all_apps()?
        }else{profile.dot_renderer_workspace()?};
        let retired=self.dot_renderer.replace(Some(renderer));drop(retired);
        if was_dotted||is_dotted{
            if animate&&(was_dotted^is_dotted)&&view.is_shown()?{
                self.cancel_dot_scale_anim()?;
                return Err(missing("selected BubbleTextView notification-dot animation is not paired"));
            }else{
                self.cancel_dot_scale_anim()?;
                self.dot_params.borrow_mut().as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?.scale=scale;
                view.invalidate()?;
            }
        }
        let description=info.read(|info|info.content_description.clone());
        if let Some(description)=description.filter(|text|!text.is_empty()){
            if read_icon(info,ItemInfoWithIcon::is_disabled)?{
                return Err(missing("selected notification-dot disabled label format is not paired"));
            }else if self.dot_info.borrow().is_some(){
                return Err(missing("selected notification-dot ICU app/count label format is not paired"));
            }else{view.set_content_description(Some(&description))?;}
        }
        Ok(())
    }
    fn cancel_dot_scale_anim(&self)->Result<(),CallbackFailure>{
        let animator=self.dot_scale_anim.borrow().clone();
        if let Some(animator)=animator{animator.as_value_animator().cancel()?;}
        Ok(())
    }
    /// Original recycler reset. Preserve each assignment/cancel prefix and
    /// never clear an old IconLoadRequest when its real cancel failed.
    pub fn reset(&self,view:&View)->Result<(),CallbackFailure>{
        let old=self.dot_info.replace(None);drop(old);
        {let mut fields=self.dot_params.borrow_mut();let params=fields.as_mut()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            params.dot_color=0;params.app_color=0;}
        self.cancel_dot_scale_anim()?;
        self.dot_params.borrow_mut().as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?.scale=0.0;
        self.force_hide_dot.set(false);
        view.set_background(None)?;
        if crate::config::feature_flags::FeatureFlags::enable_twoline_allapps(&self.application)?
            ||crate::config::feature_flags::FeatureFlags::enable_twoline_devicesearch(&self.application)?{
            TextView::set_max_lines(view,1)?;
        }
        view.set_tag(None)?;
        let pending=self.icon_load_request.borrow().clone();
        if let Some(pending)=pending{pending.cancel()?;
            let old=self.icon_load_request.borrow_mut().take();drop(old);}
        Ok(())
    }
    pub fn set_long_press_timeout_factor(&self,factor:f32)->Result<(),CallbackFailure>{
        self.long_press_helper.borrow().as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .set_long_press_timeout_factor(factor);Ok(())
    }
    /// The same cancel/clear prefix and original cache worker request. This
    /// inward field never owns its full View source; accepted Messages do.
    pub fn verify_high_res(&self,view:&View)->Result<(),CallbackFailure>{
        let previous=self.icon_load_request.borrow().clone();
        if let Some(previous)=previous{
            previous.cancel()?;
            let retired=self.icon_load_request.borrow_mut().take();drop(retired);
        }
        let Some(info)=self.tagged_item(view)? else{return Ok(());};
        if !matches!(&info,ItemInfoRef::App(_)|ItemInfoRef::Workspace(_)){return Ok(());}
        if read_icon(&info,|info|info.bitmap.clone())?.is_low_res()?{
            let state=crate::image::class_fields()?.launcher_app_state(&self.application)?;
            let original=self.original_view.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let request=state.icon_cache().update_icon_in_background(Arc::new(IconReceiver{original}),info)?;
            let retired=self.icon_load_request.replace(Some(request));drop(retired);
        }
        Ok(())
    }
    fn reapply_item_info(&self,view:&View,info:&ItemInfoRef)->Result<(),CallbackFailure>{
        if self.tagged_item(view)?.as_ref().map_or(false,|tag|same_item(tag,info)){
            let retired=self.icon_load_request.borrow_mut().take();drop(retired);
            self.disable_relayout.set(true);self.enable_icon_update_animation.set(true);
            read_icon(info,|info|info.bitmap.clone())?.icon.as_ref()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.prepare_to_draw()?;
            match info{
                ItemInfoRef::App(info)=>self.apply_from_application_info(view,info.clone())?,
                ItemInfoRef::Workspace(item)=>{
                    self.apply_from_workspace_item(view,item.clone())?;
                    self.activity()?.invalidate_parent(info)?;
                },
                _=>self.apply_from_item_info_with_icon(view,info)?,
            }
            // This suffix is deliberately not finally: an original callback,
            // bitmap or bind failure leaves its exact already-applied prefix.
            self.disable_relayout.set(false);self.enable_icon_update_animation.set(false);
        }
        Ok(())
    }
    fn measure(&self,view:&View,width:i32,height:i32)->Result<(),CallbackFailure>{
        if self.center_vertically.get(){
            let metrics=TextView::paint(view)?.font_metrics();
            let cell_height=self.icon_size.get().wrapping_add(TextView::compound_drawable_padding(view)?)
                .wrapping_add(native_java_math_sdk::ceil((metrics.bottom-metrics.top) as f64) as i32);
            // Keep original signed wrapping subtraction then Java /2 truncation.
            let top=(height&0x3fff_ffff).wrapping_sub(cell_height)/2;
            let geometry=view.geometry()?;
            view.set_padding([geometry[2],top,geometry[4],geometry[5]])?;
        }
        let activity=self.activity()?;
        let two_line=(crate::config::feature_flags::FeatureFlags::enable_twoline_allapps(activity.application_context())?
                &&self.display.get()==DISPLAY_ALL_APPS)
            ||(crate::config::feature_flags::FeatureFlags::enable_twoline_devicesearch(activity.application_context())?
                &&self.display.get()==DISPLAY_SEARCH_RESULT);
        let original=self.last_original_text.borrow().clone();
        if let Some(original)=original.filter(|_|two_line){
            let padding=TextView::compound_padding(view)?;
            let limited_width=(width&0x3fff_ffff).wrapping_sub(padding[0]).wrapping_sub(padding[2]);
            let points=self.break_points.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let modified=modify_title_to_support_multi_line(limited_width,&original,&mut TextView::paint(view)?,&points)?;
            let same=self.last_modified_text.borrow().as_ref().map_or(false,|text|text==&modified);
            if !same{
                let retired=self.last_modified_text.replace(Some(modified.clone()));drop(retired);
                TextView::set_text(view,Some(&modified))?;
                let multiline=modified.contains(&0x0a);
                TextView::set_single_line(view,!multiline)?;
                TextView::set_max_lines(view,if multiline{2}else{1})?;
            }
        }
        TextView::on_measure(view,width,height)
    }
    fn check_for_ellipsis(&self,view:&View)->Result<(),CallbackFailure>{
        if !crate::config::feature_flags::FeatureFlags::enable_icon_label_auto_scaling(&self.application)?{
            return Ok(());
        }
        let width=view.geometry()?[0];
        let padding=TextView::compound_padding(view)?;
        let width=width.wrapping_sub(padding[0]).wrapping_sub(padding[2]) as f32;
        if width<=0.0{return Ok(());}
        TextView::set_letter_spacing(view,0.0)?;
        let text=TextView::text_string(view)?;
        let mut paint=TextView::paint(view)?;
        if paint.measure_string(Some(text.as_units()))?<width{return Ok(());}
        let spacing={
            let minimum=-0.05;
            paint.set_letter_spacing(minimum);
            if paint.measure_string(Some(text.as_units()))?>width{minimum}else{
                let mut low=0.0;let mut high=minimum;
                for _ in 0..20{
                    let value=(low+high)/2.0;
                    paint.set_letter_spacing(value);
                    if paint.measure_string(Some(text.as_units()))?<width{high=value;}else{low=value;}
                }
                high
            }
        };
        // Original normal-only reset precedes the TextView setter's own diff
        // and relayout. A failed measure does not execute this suffix.
        paint.set_letter_spacing(0.0);
        TextView::set_letter_spacing(view,spacing)
    }
    pub(crate) unsafe fn draw(&self,view:&View,canvas:&native_canvas_sdk::Canvas)->Result<(),CallbackFailure>{
        self.draw_without_dot(view,canvas)?;
        unsafe { self.draw_dot_if_necessary(view,canvas) }
    }
    pub(crate) fn draw_without_dot(&self,view:&View,canvas:&native_canvas_sdk::Canvas)->Result<(),CallbackFailure>{
        TextView::on_draw(view,canvas)
    }
    pub(crate) unsafe fn draw_dot_if_necessary(&self,view:&View,canvas:&native_canvas_sdk::Canvas)->Result<(),CallbackFailure>{
        let should_draw=!self.force_hide_dot.get()&&(self.dot_info.borrow().is_some()
            ||self.dot_params.borrow().as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.scale>0.0);
        if should_draw{
            let g=view.geometry()?;let size=self.icon_size.get();
            let (left,top)=if self.layout_horizontal.get(){
                (if self.is_rtl.get(){g[0].wrapping_sub(size).wrapping_sub(g[4])}else{g[2]},g[1].wrapping_sub(size)/2)
            }else{(g[0].wrapping_sub(size)/2,g[3])};
            let scale=crate::graphics::icon_shape::IconShape::normalization_scale()?;
            let mut scaled=[left,top,left.wrapping_add(size),top.wrapping_add(size)];
            crate::utilities::Utilities::scale_rect_about_center(&mut scaled,scale);
            self.dot_params.borrow_mut().as_mut().unwrap().icon_bounds=scaled;
            let [x,y]=view.scroll()?;canvas.translate(x as f32,y as f32)?;
            let renderer=self.dot_renderer.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            // DrawParams is a private synchronous value; do not keep its APP
            // field loan over draw's original Canvas/native failure boundary.
            let params={let fields=self.dot_params.borrow();let p=fields.as_ref().unwrap();
                DrawParams{dot_color:p.dot_color,app_color:p.app_color,icon_bounds:p.icon_bounds,scale:p.scale,left_align:p.left_align}};
            unsafe { renderer.draw(canvas,Some(&params)) }?;
            canvas.translate(x.wrapping_neg() as f32,y.wrapping_neg() as f32)?;
        }
        Ok(())
    }
}
/// Original BTV's StringBuilder/UTF16 breakpoint algorithm. Text measurement
/// uses the SAME TextPaint; no font engine, width cache or Unicode substitute.
fn modify_title_to_support_multi_line(limited_width:i32,title:&[u16],
    paint:&mut native_graphics_paint_client::Paint,points:&[i32])->Result<Vec<u16>,CallbackFailure>{
    if paint.measure_string(Some(title))?<=limited_width as f32{return Ok(title.to_vec());}
    let mut running_width=0.;let mut output=Vec::new();
    output.try_reserve_exact(16).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
    let mut string_ptr=0;
    for index in 0..=points.len(){
        let end=if index<points.len(){points[index].wrapping_add(1)as usize}else{title.len()};
        // These are this same class's private getListOfBreakpoints results.
        // Do not turn an invalid producer into an unrelated Rust slice panic.
        let word=title.get(string_ptr..end).ok_or_else(||missing("BTV private breakpoint range lost its original UTF16 producer"))?;
        let word_width=paint.measure_string(Some(word))?;running_width+=word_width;
        if running_width<=limited_width as f32{
            output.try_reserve(word.len()).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
            output.extend_from_slice(word);
        }else if index==0{return Ok(title.to_vec());}
        else{
            let mut remaining=&title[string_ptr..];
            // With the original private breakpoint producer the next remainder
            // contains at least its current word. A preceding trailing-space
            // breakpoint still leaves that final space, not an empty sequence.
            if remaining.is_empty(){return Err(missing("BTV private breakpoint produced an empty codePointAt remainder"));}
            let kind=native_character_sdk::get_type(crate::search::string_matcher_utility::code_point_at(remaining,0));
            if kind==12||kind==13{remaining=if remaining.len()>1{&remaining[1..]}else{&[]};}
            output.try_reserve(1+remaining.len()).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
            output.push(0x0a);output.extend_from_slice(remaining);return Ok(output);
        }
        if index>=points.len(){break;}string_ptr=end;
    }
    Ok(output)
}
/// Pure resident source capture on MODEL; the adapter never transports or
/// borrows BubbleTextView's Rc/RefCell across threads. Its worker Message
/// already owns a full source when it asks for the subsequent MAIN source.
struct IconReceiver{original:native_view_client::ViewWeak}
impl ItemInfoUpdateReceiver for IconReceiver{
    fn original_source(&self)->Result<native_application_abi::SharedReference,CallbackFailure>{
        Ok(self.original.rooted()?.shared_callback_source())
    }
    fn reapply_item_info(&self,info:&ItemInfoRef)->Result<(),CallbackFailure>{
        let result=self.original.rooted()?;
        BubbleTextView::with_base(&result, |base, view| base.reapply_item_info(view, info))
    }
}
/// Original same row field read. No storage loan reaches an Android call or
/// callback; neither the icon info nor its Intent/bitmap is made authoritative
/// in a second UI snapshot.
fn read_icon<T>(info:&ItemInfoRef,read:impl FnOnce(&ItemInfoWithIcon)->T)->Result<T,CallbackFailure>{
    match info{
        ItemInfoRef::Workspace(info)=>Ok(read(&info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon_info)),
        ItemInfoRef::App(info)=>Ok(read(&info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon_info)),
        _=>Err(missing("this original row does not inherit ItemInfoWithIcon")),
    }
}
fn same_item(left:&ItemInfoRef,right:&ItemInfoRef)->bool{
    match(left,right){
        (ItemInfoRef::Workspace(left),ItemInfoRef::Workspace(right))=>Arc::ptr_eq(left,right),
        (ItemInfoRef::App(left),ItemInfoRef::App(right))=>Arc::ptr_eq(left,right),
        (ItemInfoRef::Folder(left),ItemInfoRef::Folder(right))=>Arc::ptr_eq(left,right),
        (ItemInfoRef::Widget(left),ItemInfoRef::Widget(right))=>Arc::ptr_eq(left,right),
        _=>false,
    }
}
fn drawable_state<T: BubbleFields>(
    receiver: ViewCallback<'_, T>, extra: i32,
) -> Result<Option<DrawableState>, CallbackFailure> {
    let state = TextView::on_create_drawable_state(receiver.view(), extra.wrapping_add(1))?;
    if receiver.fields().bubble().stay_pressed.get() {
        unsafe {
            state.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .merge(Some(&[crate::r::ANDROID_STATE_PRESSED]))
        }?;
    }
    Ok(state)
}

fn accessibility_delegate<T: BubbleFields>(
    receiver: ViewCallback<'_, T>, delegate: Option<&AccessibilityDelegate>,
) -> Result<(), CallbackFailure> {
    // This override only stores the original Launcher accessibility delegate.
    if let Some(delegate) = delegate {
        if crate::accessibility::launcher_accessibility_delegate::LauncherAccessibilityDelegate::is_base(delegate)? {
            receiver.view().set_accessibility_delegate_super(Some(delegate))?;
        }
    }
    Ok(())
}

fn missing(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(Unpaired(message))
}

#[derive(Debug)]
struct Unpaired(&'static str);
impl std::fmt::Display for Unpaired {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { out.write_str(self.0) }
}
impl std::error::Error for Unpaired {}
