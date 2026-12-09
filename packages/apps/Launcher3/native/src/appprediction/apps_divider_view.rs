// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original quickstep floating divider. NONE is the actual initial type;
//! resources/TextPaint/Onboarding constructor reads still execute normally.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{launcher::Launcher,all_apps::{floating_header_view::FloatingHeaderView,floating_header_row::Rows},
    views::{declared_view::DeclaredClass}};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::XmlParserSdkView;
use native_view_client::{ConstructorContext,View,ViewCallback,ViewCallbacks,ViewClass,ViewOverrides,ViewResult,ViewMember,ViewWeak};
use std::{cell::{Cell,RefCell},rc::{Rc,Weak}};
#[derive(Clone,Copy,PartialEq,Eq)]
enum DividerType{None,Line,Label}
pub struct AppsDividerView{
    activity:Weak<Launcher>,view:RefCell<Option<ViewWeak<Self>>>,
    paint:RefCell<Option<Rc<native_text_paint_client::TextPaint>>>,kind:Cell<DividerType>,stroke:Cell<u32>,label_color:Cell<u32>,
    show_label:Cell<bool>,parent:RefCell<Option<ViewWeak<FloatingHeaderView>>>,tabs_hidden:Cell<bool>,rows:RefCell<Rows>,scrolled_out:Cell<bool>,size:Cell<[i32;2]>,
}
pub(crate) static CLASS: ViewClass<AppsDividerView> = ViewClass::new();
impl DeclaredClass for AppsDividerView{const NAME:&'static str="com.android.launcher3.appprediction.AppsDividerView";
    const VIEW_CLASS: &'static ViewClass<Self> = &CLASS;
}
impl AppsDividerView{
    pub fn construct(context:&ConstructorContext,attrs:Option<&XmlParserSdkView>,style:i32,activity:Weak<Launcher>)->Result<ViewResult,CallbackFailure>{
        if style!=0{return Err(crate::boundary("nonzero AppsDivider View style requires the original three-argument View SDK constructor"));}
        let fields=Self{activity,view:RefCell::new(None),paint:RefCell::new(None),kind:Cell::new(DividerType::None),
            stroke:Cell::new(0),label_color:Cell::new(0),show_label:Cell::new(false),parent:RefCell::new(None),tabs_hidden:Cell::new(false),rows:RefCell::new(Rc::new(Vec::new())),scrolled_out:Cell::new(false),size:Cell::new([0;2])};
        let declaration = CLASS.declare::<DividerCallbacks>(fields, Self::NAME).with_overlapping_rendering(false);
        let original = View::new_subclass(context, attrs, &Self::NAME.to_utf16_vec(), declaration)?;
        let original = CLASS.own(original)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let this = original.fields();
        *this.view.borrow_mut() = Some(original.downgrade()?);
        *this.paint.borrow_mut()=Some(Rc::new(native_text_paint_client::TextPaint::new()?));this.kind.set(DividerType::None);
        let dark=crate::util::themes::attr_boolean(context,crate::r::ATTR_ISMAINCOLORDARK)?;
        let resources=original.view().resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let width=resources.dimension(crate::r::DIMEN_ALL_APPS_DIVIDER_WIDTH).map_err(|e|e.into_callback_failure())?;
        let height=original.view().resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.dimension(crate::r::DIMEN_ALL_APPS_DIVIDER_HEIGHT).map_err(|e|e.into_callback_failure())?;this.size.set([width,height]);
        this.stroke.set(context_color(context,if dark{crate::r::COLOR_ALL_APPS_PREDICTION_ROW_SEPARATOR_DARK}else{crate::r::COLOR_ALL_APPS_PREDICTION_ROW_SEPARATOR})?);
        this.label_color.set(context_color(context,if dark{crate::r::COLOR_ALL_APPS_LABEL_TEXT_DARK}else{crate::r::COLOR_ALL_APPS_LABEL_TEXT})?);
        let actual_context=original.view().context()?;let launcher=crate::views::activity_context::lookup_launcher(Some(&actual_context),&this.activity)?;
        let prefs=launcher.onboarding_prefs();this.show_label.set(match prefs{None=>true,Some(prefs)=>!prefs.has_reached_max_count(crate::util::onboarding_prefs::OnboardingPrefs::ALL_APPS_VISITED_COUNT)?});
        Ok(original.into_result())
    }
    fn original_view_field(&self)->Result<ViewWeak<Self>,CallbackFailure>{self.view.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)}
    fn original(&self) -> Result<ViewResult, CallbackFailure> {
        self.original_view_field()?.rooted()
    }

    pub unsafe fn setup(&self,parent:&ViewMember<FloatingHeaderView>,rows:&Rows,tabs_hidden:bool)->Result<(),CallbackFailure>{unsafe { self.setup_with_source(None,parent,rows,tabs_hidden) }}
    pub(crate) unsafe fn setup_in_source(&self,source:&ViewResult,parent:&ViewMember<FloatingHeaderView>,rows:&Rows,tabs_hidden:bool)->Result<(),CallbackFailure>{unsafe { self.setup_with_source(Some(source),parent,rows,tabs_hidden) }}
    unsafe fn setup_with_source(&self,source:Option<&ViewResult>,parent:&ViewMember<FloatingHeaderView>,rows:&Rows,tabs_hidden:bool)->Result<(),CallbackFailure>{
        // Original parent/tabs/rows assignment order. Rows are immutable after
        // publication. Only predecessors are read by updateDividerType; do not
        // retain this divider through its own array, or the never-read suffix.
        let old=self.parent.replace(Some(parent.weak_binding()?));drop(old);
        self.tabs_hidden.set(tabs_hidden);
        let original=self.original_view_field()?;
        let next=if let Some(end)=rows.iter().position(|row|row.same_divider(&original)){
            let mut prefix=Vec::new();
            prefix.try_reserve_exact(end).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
            prefix.extend_from_slice(&rows[..end]);Rc::new(prefix)
        }else{rows.clone()};
        let old=self.rows.replace(next);drop(old);
        unsafe { self.update_divider_type_in_source(source) }
    }
    pub unsafe fn set_show_all_apps_label(&self,value:bool)->Result<(),CallbackFailure>{if self.show_label.get()!=value{self.show_label.set(value);unsafe { self.update_divider_type() }?;}Ok(())}
    fn with_original_view<R>(&self,source:Option<&ViewResult>,call:impl FnOnce(&View)->Result<R,CallbackFailure>)->Result<R,CallbackFailure>{
        if let Some(source)=source{call(source.view())}else{let original=self.original()?;call(original.view())}
    }
    pub fn expected_height(&self)->Result<i32,CallbackFailure>{let original=self.original()?;self.expected_height_in_source(original.view())}
    pub(crate) fn expected_height_in_source(&self,source:&View)->Result<i32,CallbackFailure>{let geometry=source.geometry()?;Ok(geometry[3].wrapping_add(geometry[5]))}
    pub fn should_draw(&self)->bool{self.kind.get()!=DividerType::None}
    unsafe fn update_divider_type(&self)->Result<(),CallbackFailure>{unsafe { self.update_divider_type_in_source(None) }}
    unsafe fn update_divider_type_in_source(&self,source:Option<&ViewResult>)->Result<(),CallbackFailure>{let kind=if !self.tabs_hidden.get(){DividerType::None}else{
        let rows=self.rows.borrow().clone();let mut sections=0i32;
        for row in rows.iter(){if row.should_draw()?{sections=sections.wrapping_add(1);}}
        if self.show_label.get()&&sections>0{DividerType::Label}else if sections==1{DividerType::Line}else{DividerType::None}};
        if kind==self.kind.get(){return Ok(());}self.kind.set(kind);
        let(top,bottom)=match kind{DividerType::Line=>{
            let bottom=self.with_original_view(source,|view|view.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.dimension(crate::r::DIMEN_ALL_APPS_PREDICTION_ROW_DIVIDER_HEIGHT).map_err(|e|e.into_callback_failure()))?;
            let paint=self.paint.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;paint.paint().set_color(self.stroke.get());(0,bottom)},
            DividerType::Label=>return Err(crate::boundary("positive prediction-section AllApps label StaticLayout is outside the selected absent-prediction branch")),DividerType::None=>(0,0)};
        self.with_original_view(source,|view|{let geometry=view.geometry()?;view.set_padding([geometry[2],top,geometry[4],bottom])?;
            self.update_view_visibility_in_source(Some(view))?;view.invalidate()?;view.request_layout()})?;
        let parent = self.parent.borrow().clone();
        if let Some(parent) = parent {
            unsafe { parent.upgrade_on_owner()?.fields().on_height_updated() }?;
        }
        Ok(())
    }
    fn update_view_visibility(&self)->Result<(),CallbackFailure>{self.update_view_visibility_in_source(None)}
    fn update_view_visibility_in_source(&self,source:Option<&View>)->Result<(),CallbackFailure>{
        let set=|view:&View|view.set_visibility(if self.kind.get()==DividerType::None{8}else if self.scrolled_out.get(){4}else{0});
        if let Some(source)=source{set(source)}else{let original=self.original()?;set(original.view())}
    }
    pub fn set_vertical_scroll(&self,scroll:i32,out:bool)->Result<(),CallbackFailure>{self.original()?.view().set_translation_y(scroll as f32)?;self.scrolled_out.set(out);self.update_view_visibility()}
    pub(crate) fn set_vertical_scroll_in_source(&self,source:&View,scroll:i32,out:bool)->Result<(),CallbackFailure>{source.set_translation_y(scroll as f32)?;self.scrolled_out.set(out);self.update_view_visibility_in_source(Some(source))}
    unsafe fn on_draw(&self,canvas:&native_canvas_sdk::Canvas)->Result<(),CallbackFailure>{match self.kind.get(){DividerType::None=>Ok(()),DividerType::Label=>Err(crate::boundary("positive AllApps label drawing is outside the selected absent-prediction branch")),DividerType::Line=>{
        let geometry=self.original()?.view().geometry()?;let size=self.size.get();let left=geometry[0].wrapping_sub(size[0]).wrapping_div(2);let top=geometry[1].wrapping_sub(geometry[5].wrapping_div(2));
        let paint=self.paint.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?.paint();
        canvas.draw_round_rect(Some([left as f32,top as f32,left.wrapping_add(size[0])as f32,top.wrapping_add(size[1])as f32]),size[1]as f32,size[1]as f32,Some(&paint))}}
    }
}
fn context_color(context:&ConstructorContext,id:u32)->Result<u32,CallbackFailure>{let resources=context.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let theme=context.theme()?;resources.color_with_theme(id,theme.as_ref()).map_err(|e|e.into_callback_failure())}
struct DividerCallbacks;

impl ViewOverrides<AppsDividerView> for DividerCallbacks {
    const CALLBACKS: ViewCallbacks<AppsDividerView> = ViewCallbacks {
        on_draw: Some(|entry, canvas| unsafe { entry.fields().on_draw(canvas) }),
        on_measure: Some(measure),
        ..ViewCallbacks::INHERITED
    };
}

fn measure(entry: ViewCallback<'_, AppsDividerView>, width: i32, _height: i32) -> Result<(), CallbackFailure> {
    let view = entry.view();
    let width = View::default_size(view.suggested_minimum_width()?, width);
    let geometry = view.geometry()?;
    view.set_measured_dimension(width, geometry[5].wrapping_add(geometry[3]))
}
