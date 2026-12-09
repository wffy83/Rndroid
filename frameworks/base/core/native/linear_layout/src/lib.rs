// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/LinearLayout.java
// Copyright (C) 2006 The Android Open Source Project

//! Original LinearLayout constructor, two-axis measurement, baseline and layout.
//! Children, parameters and divider remain their actual original allocations.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::styleables as r;
use crate::native_view::{ConstructorResources, DrawableReference, View, ViewContext, ViewGroup, ViewObject};
use std::sync::{Arc, Mutex};
mod measurement;
mod layout;
mod horizontal;
mod divider;
mod properties;
mod sdk;

struct ConstructorMethods{class:Option<Arc<crate::native_view::ApplicationClass>>}
impl crate::native_view::ViewConstructorOverrides for ConstructorMethods{
    fn application_class(&self)->Option<Arc<crate::native_view::ApplicationClass>>{self.class.clone()}
    fn is_frame_layout(&self)->bool{false}
    unsafe fn set_background(&self,view:&Arc<View>,value:Option<DrawableReference>)->Result<(),CallbackFailure>{view.set_background_drawable(value)}
    unsafe fn set_foreground_gravity(&self,view:&Arc<View>,value:i32)->Result<(),CallbackFailure>{view.set_foreground_gravity(value)}
    fn on_set_alpha(&self,view:&View,alpha:i32)->Result<bool,CallbackFailure>{
        let view=ViewObject::inherited_view(view);
        unsafe{self.class.as_ref().and_then(|class|class.on_set_alpha(&view,alpha)).unwrap_or(Ok(false))}
    }
}

struct Compatibility { initialized: bool, remeasure_weighted_children: bool }
static COMPATIBILITY: Mutex<Compatibility> = Mutex::new(Compatibility {
    initialized: false, remeasure_weighted_children: true });

struct Fields {
    baseline_aligned: bool,
    baseline_aligned_child_index: i32,
    baseline_child_top: i32,
    orientation: i32,
    gravity: i32,
    total_length: i32,
    weight_sum: f32,
    use_largest_child: bool,
    baselines: Option<Box<Baselines>>,
    divider: Option<DrawableReference>,
    divider_width: i32,
    divider_height: i32,
    action_menu_dividers: bool,
    show_dividers: i32,
    divider_padding: i32,
    layout_direction: i32,
    allow_inconsistent_measurement: bool,
}

struct Baselines {
    ascent: [i32; 4],
    descent: [i32; 4],
}

impl Default for Baselines {
    fn default() -> Self {
        Self { ascent: [-1; 4], descent: [-1; 4] }
    }
}

/// The actual LinearLayout with its original inherited ViewGroup allocation.
pub struct LinearLayout { group: Arc<ViewGroup>, fields: Mutex<Fields> }
impl ViewObject for LinearLayout {
    fn accessibility_class_name(&self) -> &'static [u16] {
        crate::native_view::declaration_name!("android.widget.LinearLayout")
    }
    fn should_delay_child_pressed_state_super(&self)->bool{false}
    fn declaration_name(&self) -> std::result::Result<&'static [u16], CallbackFailure> {
        Ok(crate::native_view::declaration_name!("android.widget.LinearLayout"))
    }
    fn linear_layout_superclass(&self) -> Option<&Self> { Some(self) }
    unsafe fn on_layout(&self, changed: bool, left: i32, top: i32, right: i32, bottom: i32)
        -> Result<(), CallbackFailure> {
        let view = self.group.view();
        if let Some(result) = view.application_class().and_then(|class|
            class.on_layout(view, changed, [left, top, right, bottom])) { return result; }
        self.layout_super([left, top, right, bottom])
    }
    unsafe fn on_measure(&self, width_spec: i32, height_spec: i32) -> Result<(), CallbackFailure> {
        self.measure_in_read(width_spec, height_spec, None)
    }
    unsafe fn on_measure_in_read(&self, width_spec: i32, height_spec: i32,
        source: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.measure_in_read(width_spec, height_spec, Some(source))
    }
    unsafe fn on_draw(&self, canvas: &crate::native_view::DrawingCanvas<'_>) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).divider.is_none() { return Ok(()); }
        if self.orientation() == 1 { self.draw_dividers_vertical(canvas) }
        else { self.draw_dividers_horizontal(canvas) }
    }
    fn get_baseline(&self) -> Result<i32, CallbackFailure> { self.baseline() }
    unsafe fn on_rtl_properties_changed(&self, direction: i32) -> Result<(), CallbackFailure> {
        let changed = {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            let changed = fields.layout_direction != direction;
            if changed { fields.layout_direction = direction; }
            changed
        };
        if changed && self.orientation() == 0 { self.group.view().request_layout()?; }
        Ok(())
    }
    fn inherited_view(&self) -> Arc<View> { self.group.view().clone() }
    fn inherited_group(&self) -> Option<Arc<ViewGroup>> { Some(self.group.clone()) }
    fn group_layout(&self) -> Option<&dyn crate::native_view::ViewGroupLayout> { Some(self) }
    fn on_finish_inflate(&self) -> Result<(), CallbackFailure> {
        if let Some(result)=unsafe{self.group.view().application_class().and_then(|class|class.on_finish_inflate(self.group.view()))}{return result;}
        // LinearLayout has no override of View.onFinishInflate.
        Ok(())
    }
    fn resolve_layout_params(&self) -> Result<(), CallbackFailure> {
        self.group.resolve_layout_params_super()
    }
    fn resolve_layout_params_in_read(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.group.resolve_layout_params_super_in_read(Some(read))
    }
    fn on_set_alpha(&self, _alpha: i32) -> Result<bool, CallbackFailure> { Ok(false) }
    fn has_transient_state(&self) -> bool { self.group.has_transient_state() }
    unsafe fn invalidate_drawable(&self, who: *const std::ffi::c_void)
        -> Result<(), CallbackFailure> { self.group.view().invalidate_drawable_super(who) }
}
impl crate::native_view::ViewGroupLayout for LinearLayout {
    fn default_layout_params(&self)
        -> Result<Option<Arc<dyn crate::native_view::LayoutParamsObject>>, CallbackFailure> {
        if let Some(result) = unsafe { self.group.view().application_class().and_then(|class|
            class.default_layout_params(self.group.view())) } {
            return result;
        }
        Ok(LinearLayout::default_layout_params(self).map(|params| params as Arc<dyn crate::native_view::LayoutParamsObject>))
    }
    fn on_view_removed(&self, _child: &Arc<dyn crate::native_view::ViewObject>, _source:Option<&crate::native_view::ViewReference>,
        _child_source:Option<&crate::native_view::ViewReference>) -> Result<(), CallbackFailure> {
        // LinearLayout inherits the actual empty ViewGroup superclass callback.
        Ok(())
    }
    unsafe fn generate_layout_params(&self, parser: &mut native_system_resources_client::XmlResourceParser)
        -> Result<Arc<dyn crate::native_view::LayoutParamsObject>, CallbackFailure> {
        let context = self.group.view().context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(LayoutParams::new_xml(context.as_ref(), parser)?)
    }
    fn check_layout_params(&self, params: &Arc<dyn crate::native_view::LayoutParamsObject>) -> Result<bool, CallbackFailure> {
        if let Some(result)=unsafe{self.group.view().application_class().and_then(|class|
            class.check_layout_params(self.group.view(),params.clone()))}{return result;}
        Ok(params.is_linear_layout())
    }
    fn copy_layout_params(&self, params: &Arc<dyn crate::native_view::LayoutParamsObject>)
        -> Result<Arc<dyn crate::native_view::LayoutParamsObject>, CallbackFailure> {
        if let Some(result)=unsafe{self.group.view().application_class().and_then(|class|
            class.copy_layout_params(self.group.view(),params.clone()))}{return result;}
        Ok(LayoutParams::copy_from(params.as_ref(), View::preserve_margin_params_in_layout_param_conversion()))
    }
}

/// Original LinearLayout.LayoutParams with the same inherited margin fields.
pub struct LayoutParams { margins: crate::native_view::MarginLayoutParams, values: Mutex<(f32, i32)> }
impl LayoutParams {
    pub(crate) fn copy_from(params: &dyn crate::native_view::LayoutParamsObject, preserve: bool) -> Arc<Self> {
        Arc::new(Self::copy_fields(params, preserve))
    }
    pub(crate) fn copy_fields(params: &dyn crate::native_view::LayoutParamsObject, preserve: bool) -> Self {
        let margins = if preserve {
            match params.margin_fields() {
                Some(margins) => crate::native_view::MarginLayoutParams::copy_of(margins),
                None => crate::native_view::MarginLayoutParams::from_base(params.base()),
            }
        } else { crate::native_view::MarginLayoutParams::from_base(params.base()) };
        let values = if preserve && params.is_linear_layout() {
            params.linear_values().expect("same original LinearLayout class projection")
        } else { (0.0, -1) };
        Self { margins, values: Mutex::new(values) }
    }
    /// Original size constructor, weight zero and gravity unspecified.
    pub fn new(width: i32, height: i32) -> Arc<Self> {
        Arc::new(Self::from_size(width, height))
    }
    pub(crate) fn from_size(width: i32, height: i32) -> Self {
        Self { margins: crate::native_view::MarginLayoutParams::new(width, height),
            values: Mutex::new((0.0, -1)) }
    }
    /// Original XML margin constructor followed by weight and gravity suffix.
    /// # Safety
    /// The original Context/component root and same parser stay on this caller.
    pub unsafe fn new_xml(context: &dyn ViewContext,
        parser: &mut native_system_resources_client::XmlResourceParser)
        -> Result<Arc<Self>, CallbackFailure> {
        Ok(Arc::new(unsafe { Self::from_attributes(context, Some(parser))? }))
    }
    pub(crate) unsafe fn from_attributes(context: &dyn ViewContext,
        mut parser: Option<&mut native_system_resources_client::XmlResourceParser>)
        -> Result<Self, CallbackFailure> {
        let margins = unsafe { crate::native_view::MarginLayoutParams::from_attributes(context, parser.as_deref_mut())? };
        let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut attributes = match parser {
            Some(parser) => theme.obtain_styled_attributes_xml_classified(parser, &r::LINEARLAYOUT_LAYOUT, 0, 0),
            None => theme.obtain_styled_attributes_null_classified(&r::LINEARLAYOUT_LAYOUT, 0, 0),
        }?;
        let weight = attributes.get_float_classified(r::LINEARLAYOUT_LAYOUT_LAYOUT_WEIGHT, 0.0)?;
        let gravity = attributes.get_int(r::LINEARLAYOUT_LAYOUT_LAYOUT_GRAVITY, -1)?;
        attributes.recycle_classified()?;
        Ok(Self { margins, values: Mutex::new((weight, gravity)) })
    }
    /// Current public weight/gravity fields of this exact parameter allocation.
    pub fn values(&self) -> (f32, i32) { *self.values.lock().unwrap_or_else(|error| error.into_inner()) }
}
impl crate::native_view::LayoutParamsObject for LayoutParams {
    fn class_name(&self) -> &'static str { "android.widget.LinearLayout$LayoutParams" }
    fn base(&self) -> &crate::native_view::LayoutParams { self.margins.base() }
    fn is_frame_layout(&self) -> bool { false }
    fn is_linear_layout(&self) -> bool { true }
    fn margin_fields(&self) -> Option<&crate::native_view::MarginLayoutParams> { Some(&self.margins) }
    fn frame_gravity(&self) -> Option<i32> { None }
    fn linear_values(&self) -> Option<(f32, i32)> { Some(self.values()) }
    fn set_linear_weight(&self,value:f32)->Result<(),CallbackFailure>{
        self.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner).0=value;Ok(())
    }
    fn set_linear_layout_gravity(&self, value: i32) -> Result<(), CallbackFailure> {
        self.set_layout_gravity(value);
        Ok(())
    }
    fn resolve_layout_direction(&self, direction: i32) { self.margins.resolve_layout_direction(direction); }
}
impl LinearLayout {
    /// Run LinearLayout's own measurement for the same receiver and child hierarchy.
    /// # Safety
    /// The caller retains the actual View and source on their owning Looper through callbacks.
    pub(crate) unsafe fn measure_super(
        &self, width: i32, height: i32, source: Option<&crate::native_view::ViewReadLoan<'_>>,
    ) -> Result<(), CallbackFailure> {
        if self.orientation() == 1 {
            self.measure_vertical(width, height, source)
        } else {
            self.measure_horizontal(width, height, source)
        }
    }

    /// # Safety
    /// The caller retains the same receiver and child hierarchy on their owning Looper.
    pub(crate) unsafe fn layout_super(&self, [left, top, right, bottom]: [i32; 4])
        -> Result<(), CallbackFailure> {
        if self.orientation() == 1 {
            self.layout_vertical(left, top, right, bottom)
        } else {
            self.layout_horizontal(left, top, right, bottom)
        }
    }

    pub(crate) fn use_action_menu_dividers(&self) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).action_menu_dividers = true;
    }

    unsafe fn measure_in_read(&self, width: i32, height: i32,
        source: Option<&crate::native_view::ViewReadLoan<'_>>) -> Result<(), CallbackFailure> {
        if let Some(result) = self.group.view().application_class().and_then(|class|
            class.on_measure(self.group.view(), width, height)) { return result; }
        self.measure_super(width, height, source)
    }
    /// Original four-argument constructor with the inflater's same live XML.
    /// # Safety
    /// Context overrides execute on their original caller with this actual image
    /// and XML cursor retained throughout every successful and failing prefix.
    pub unsafe fn new_xml(context: Arc<dyn ViewContext>, resources: &ConstructorResources,
        parser: &mut native_system_resources_client::XmlResourceParser, source_layout_id: u32)
        -> Result<Arc<Self>, CallbackFailure> {
        Self::new_styled(context, resources, Some(parser), source_layout_id, [0, 0])
    }

    /// Original Context constructor with null attributes and zero default styles.
    /// # Safety
    /// Retain this actual Context/component through the synchronous constructor.
    pub unsafe fn new_context(context: Arc<dyn ViewContext>, resources: &ConstructorResources)
        -> Result<Arc<Self>, CallbackFailure> {
        Self::new_styled(context, resources, None, 0, [0, 0])
    }

    /// Original four-argument styled construction with nullable attributes.
    /// # Safety
    /// Use the original constructor thread, same parser and rooted Context/image.
    pub unsafe fn new_styled(context: Arc<dyn ViewContext>, resources: &ConstructorResources,
        parser: Option<&mut native_system_resources_client::XmlResourceParser>, source_layout_id: u32,
        style: [u32; 2]) -> Result<Arc<Self>, CallbackFailure> {
        Self::new_styled_with_class(context,&"android.widget.LinearLayout".to_utf16_vec(),resources,parser,source_layout_id,style,None)
    }
    /// Same constructor, actual declaring class and original style sequence.
    /// # Safety
    /// Actual Context/XML and independent declaration/code through RETURN.
    pub unsafe fn new_styled_with_class(context:Arc<dyn ViewContext>,name:&[u16],resources:&ConstructorResources,
        mut parser:Option<&mut native_system_resources_client::XmlResourceParser>,source_layout_id:u32,style:[u32;2],
        class:Option<Arc<crate::native_view::ApplicationClass>>)->Result<Arc<Self>,CallbackFailure>{
        let methods=ConstructorMethods{class};
        let group=if methods.class.is_some(){ViewGroup::new_styled_with_style_and_overrides(context.clone(),name,resources,
            parser.as_deref_mut(),source_layout_id,style,&methods)?}else{ViewGroup::new_styled_with_style(context.clone(),name,resources,
            parser.as_deref_mut(),source_layout_id,style)?};
        let layout = Arc::new(Self { group, fields: Mutex::new(Fields {
            baseline_aligned: true, baseline_aligned_child_index: -1, baseline_child_top: 0,
            orientation: 0, gravity: 0x0080_0033, total_length: 0, weight_sum: 0.0,
            use_largest_child: false, baselines: None,
            divider: None, divider_width: 0, divider_height: 0, action_menu_dividers: false, show_dividers: 0,
            divider_padding: 0, layout_direction: -1, allow_inconsistent_measurement: false }) });
        let allocation: Arc<dyn ViewObject> = layout.clone();
        layout.group.view().bind_allocation(&allocation);
        let initialized = COMPATIBILITY.lock().unwrap_or_else(|error| error.into_inner()).initialized;
        if !initialized {
            let target = context.application_target_sdk()?;
            let mut compatibility = COMPATIBILITY.lock().unwrap_or_else(|error| error.into_inner());
            compatibility.remeasure_weighted_children = target >= 28;
            compatibility.initialized = true;
        }
        let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut attributes = match parser {
            Some(parser) => theme.obtain_styled_attributes_xml_classified(parser, &r::LINEARLAYOUT, style[0], style[1]),
            None => theme.obtain_styled_attributes_null_classified(&r::LINEARLAYOUT, style[0], style[1]),
        }?;
        layout.group.view().save_attribute_data_for_styleable()?;
        let orientation = attributes.get_int(r::LINEARLAYOUT_ORIENTATION, -1)?;
        if orientation >= 0 { layout.set_orientation(orientation)?; }
        let gravity = attributes.get_int(r::LINEARLAYOUT_GRAVITY, -1)?;
        if gravity >= 0 { layout.set_gravity(gravity)?; }
        let baseline_aligned = attributes.get_boolean_classified(r::LINEARLAYOUT_BASELINEALIGNED, true)?;
        if !baseline_aligned {
            layout.fields.lock().unwrap_or_else(|error| error.into_inner()).baseline_aligned = false;
        }
        let weight_sum = attributes.get_float_classified(r::LINEARLAYOUT_WEIGHTSUM, -1.0)?;
        layout.fields.lock().unwrap_or_else(|error| error.into_inner()).weight_sum = weight_sum;
        let baseline_index = attributes.get_int(r::LINEARLAYOUT_BASELINEALIGNEDCHILDINDEX, -1)?;
        layout.fields.lock().unwrap_or_else(|error| error.into_inner()).baseline_aligned_child_index = baseline_index;
        let largest = attributes.get_boolean_classified(r::LINEARLAYOUT_MEASUREWITHLARGESTCHILD, false)?;
        layout.fields.lock().unwrap_or_else(|error| error.into_inner()).use_largest_child = largest;
        let show_dividers = attributes.get_int(r::LINEARLAYOUT_SHOWDIVIDERS, 0)?;
        layout.fields.lock().unwrap_or_else(|error| error.into_inner()).show_dividers = show_dividers;
        let divider_padding = attributes.get_dimension_pixel_size(r::LINEARLAYOUT_DIVIDERPADDING, 0)?;
        layout.fields.lock().unwrap_or_else(|error| error.into_inner()).divider_padding = divider_padding;
        let divider = crate::native_system_resources::styled_drawable(&attributes, r::LINEARLAYOUT_DIVIDER)?
            .map(|drawable| Arc::new(Mutex::new(drawable)));
        layout.set_divider_drawable(divider)?;
        let target = context.application_target_sdk()?;
        layout.fields.lock().unwrap_or_else(|error| error.into_inner()).allow_inconsistent_measurement =
            target <= 23;
        attributes.recycle_classified()?;
        Ok(layout)
    }

    /// Original orientation assignment before requestLayout, without range normalization.
    pub fn set_orientation(&self, orientation: i32) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            if fields.orientation == orientation { return Ok(()); }
            fields.orientation = orientation;
        }
        self.group.view().request_layout()
    }

    /// Original gravity normalization occurs only when the incoming value differs.
    pub fn set_gravity(&self, mut gravity: i32) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            if fields.gravity == gravity { return Ok(()); }
            if gravity & 0x0080_0007 == 0 { gravity |= 0x0080_0003; }
            if gravity & 0x70 == 0 { gravity |= 0x30; }
            fields.gravity = gravity;
        }
        self.group.view().request_layout()
    }

    /// Actual divider setter: identity check, member write, width then height,
    /// setWillNotDraw and requestLayout. Failures keep the original written prefix.
    /// # Safety
    /// Drawable and View callbacks execute on the original constructor/owner.
    pub unsafe fn set_divider_drawable(&self, divider: Option<DrawableReference>)
        -> Result<(), CallbackFailure> {
        let previous = {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            if same_drawable(&fields.divider, &divider) { return Ok(()); }
            std::mem::replace(&mut fields.divider, divider.clone())
        };
        drop(previous);
        if let Some(divider) = divider {
            let handle = divider.lock().unwrap_or_else(|error| error.into_inner()).as_native_handle();
            let width = crate::native_graphics_drawable::borrow_instance(handle).intrinsic_width()?;
            self.fields.lock().unwrap_or_else(|error| error.into_inner()).divider_width = width;
            let height = crate::native_graphics_drawable::borrow_instance(handle).intrinsic_height()?;
            self.fields.lock().unwrap_or_else(|error| error.into_inner()).divider_height = height;
        } else {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            fields.divider_width = 0;
            fields.divider_height = 0;
        }
        let showing = {
            let fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            fields.show_dividers != 0 && fields.divider.is_some()
        };
        self.group.view().set_will_not_draw(!showing)?;
        self.group.view().request_layout()
    }
}

fn same_drawable(left: &Option<DrawableReference>, right: &Option<DrawableReference>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(left), Some(right)) => Arc::ptr_eq(left, right),
        _ => false,
    }
}
