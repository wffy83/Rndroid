// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/FrameLayout.java
// Copyright (C) 2006 The Android Open Source Project

//! Original FrameLayout(Context), used by the concrete DecorView allocation.
//! The one-argument constructor does not run the separate four-argument style suffix.
use native_handler_runtime::CallbackFailure;
use crate::native_view::{ConstructorResources, DrawableReference, View, ViewConstructorOverrides,
    ViewContext, ViewGroup, ViewObject, ViewReference};
use native_system_resources_client::styleables as r;
use std::sync::{Arc, Mutex};
mod measurement;
mod layout;
mod sdk;
mod inset_margins_sdk;

#[allow(dead_code)]
struct Fields {
    measure_all_children: bool,
    foreground_padding: [i32; 4],
    match_parent_children: Vec<crate::native_view::ViewBinding>,
}

/// One FrameLayout with the same inherited View/ViewGroup, not a copied hierarchy node.
pub struct FrameLayout {
    group: Arc<ViewGroup>,
    fields: Mutex<Fields>,
}

struct ConstructorMethods<'a> {
    fields: &'a Mutex<Fields>,
    background: Option<&'a dyn Fn(Option<DrawableReference>) -> Result<(), CallbackFailure>>,
    application_class: Option<Arc<crate::native_view::ApplicationClass>>,
}
impl ViewConstructorOverrides for ConstructorMethods<'_> {
    fn application_class(&self) -> Option<Arc<crate::native_view::ApplicationClass>> {
        self.application_class.clone()
    }
    fn is_frame_layout(&self) -> bool { true }
    fn on_set_alpha(&self, view: &View, alpha: i32) -> Result<bool, CallbackFailure> {
        let view = ViewObject::inherited_view(view);
        self.application_class.as_ref().and_then(|class| unsafe {
            class.on_set_alpha(&view, alpha) }).unwrap_or(Ok(false))
    }
    unsafe fn set_background(&self, view: &Arc<View>, background: Option<DrawableReference>)
        -> Result<(), CallbackFailure> {
        match self.background {
            Some(setter) => setter(background),
            None => view.set_background_drawable(background),
        }
    }
    unsafe fn set_foreground_gravity(&self, view: &Arc<View>, gravity: i32)
        -> Result<(), CallbackFailure> {
        set_foreground_gravity(view, self.fields, gravity)
    }
}
impl ViewObject for FrameLayout {
    fn accessibility_class_name(&self) -> &'static [u16] {
        crate::native_view::declaration_name!("android.widget.FrameLayout")
    }
    fn should_delay_child_pressed_state_super(&self)->bool{false}
    fn declaration_name(&self) -> std::result::Result<&'static [u16], CallbackFailure> {
        Ok(crate::native_view::declaration_name!("android.widget.FrameLayout"))
    }
    fn frame_layout_superclass(&self) -> Option<&Self> { Some(self) }
    unsafe fn on_layout(&self, changed: bool, left: i32, top: i32, right: i32, bottom: i32)
        -> Result<(), CallbackFailure> {
        if let Some(result) = self.view().application_class().and_then(|class|
            class.on_layout(self.view(), changed, [left, top, right, bottom])) { return result; }
        self.layout_children(left, top, right, bottom, false)
    }
    unsafe fn on_measure(&self, width_spec: i32, height_spec: i32) -> Result<(), CallbackFailure> {
        self.measure_in_read(width_spec, height_spec, None)
    }
    unsafe fn on_measure_in_read(&self, width_spec: i32, height_spec: i32,
        source: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.measure_in_read(width_spec, height_spec, Some(source))
    }
    unsafe fn measure_child_with_margins_in_read(&self, child: &crate::native_view::ViewReadLoan<'_>,
        spec: [i32; 2], used: [i32; 2]) -> Result<(), CallbackFailure> {
        self.group().measure_child_with_margins_in_read(child, spec[0], used[0], spec[1], used[1])
    }
    fn inherited_view(&self) -> Arc<View> { self.view().clone() }
    fn inherited_group(&self) -> Option<Arc<ViewGroup>> { Some(self.group().clone()) }
    fn group_layout(&self) -> Option<&dyn crate::native_view::ViewGroupLayout> { Some(self) }
    fn on_finish_inflate(&self) -> Result<(), CallbackFailure> {
        if let Some(result) = unsafe { self.view().application_class().and_then(|class|
            class.on_finish_inflate(self.view())) } { return result; }
        // FrameLayout inherits View.onFinishInflate's empty body.
        Ok(())
    }
    fn resolve_layout_params(&self) -> Result<(), CallbackFailure> {
        self.group().resolve_layout_params_super()
    }
    fn resolve_layout_params_in_read(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.group().resolve_layout_params_super_in_read(Some(read))
    }
    fn on_set_alpha(&self, alpha: i32) -> Result<bool, CallbackFailure> {
        unsafe { self.view().application_class().and_then(|class|
            class.on_set_alpha(self.view(), alpha)).unwrap_or(Ok(false)) }
    }
    fn has_transient_state(&self) -> bool { self.group().has_transient_state() }
    unsafe fn invalidate_drawable(&self, who: *const std::ffi::c_void)
        -> Result<(), CallbackFailure> { self.view().invalidate_drawable_super(who) }
}
impl crate::native_view::ViewGroupLayout for FrameLayout {
    fn default_layout_params(&self)
        -> Result<Option<Arc<dyn crate::native_view::LayoutParamsObject>>, CallbackFailure> {
        if let Some(result) = unsafe { self.view().application_class().and_then(|class|
            class.default_layout_params(self.view())) } { return result; }
        // FrameLayout's own override uses MATCH_PARENT; a declaring APP override
        // (including its legal null or failure) returns before this superclass body.
        Ok(Some(LayoutParams::new(-1, -1)))
    }
    fn on_view_added(&self,child:&Arc<dyn crate::native_view::ViewObject>, source:Option<&crate::native_view::ViewReference>, child_source:Option<&crate::native_view::ViewReference>)->Result<(),CallbackFailure>{
        unsafe{self.view().application_class().and_then(|class|
            class.on_view_added(self.view(),child,source,child_source)).unwrap_or(Ok(()))}
    }
    fn on_view_removed(&self, child: &Arc<dyn crate::native_view::ViewObject>, source:Option<&crate::native_view::ViewReference>, child_source:Option<&crate::native_view::ViewReference>) -> Result<(), CallbackFailure> {
        if let Some(result)=unsafe{self.view().application_class().and_then(|class|
            class.on_view_removed(self.view(),child,source,child_source))}{return result;}
        // FrameLayout inherits the actual empty ViewGroup superclass callback.
        Ok(())
    }
    unsafe fn generate_layout_params(&self, parser: &mut native_system_resources_client::XmlResourceParser)
        -> Result<Arc<dyn crate::native_view::LayoutParamsObject>, CallbackFailure> {
        if let Some(result)=self.view().application_class().and_then(|class|
            class.generate_layout_params(self.view(),parser)){return result;}
        let context = self.view().context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(LayoutParams::new_xml(context.as_ref(), parser)?)
    }
    fn check_layout_params(&self, params: &Arc<dyn crate::native_view::LayoutParamsObject>) -> Result<bool,CallbackFailure> {
        if let Some(result)=unsafe{self.view().application_class().and_then(|class|
            class.check_layout_params(self.view(),params.clone()))}{return result;}
        Ok(params.is_frame_layout())
    }
    fn copy_layout_params(&self, params: &Arc<dyn crate::native_view::LayoutParamsObject>)
        -> Result<Arc<dyn crate::native_view::LayoutParamsObject>, CallbackFailure> {
        if let Some(result)=unsafe{self.view().application_class().and_then(|class|
            class.copy_layout_params(self.view(),params.clone()))}{return result;}
        let preserve = View::preserve_margin_params_in_layout_param_conversion();
        let margins = if preserve {
            match params.margin_fields() {
                Some(margins) => crate::native_view::MarginLayoutParams::copy_of(margins),
                None => crate::native_view::MarginLayoutParams::from_base(params.base()),
            }
        } else { crate::native_view::MarginLayoutParams::from_base(params.base()) };
        let gravity = if preserve && params.is_frame_layout() {
            params.frame_gravity().expect("same original FrameLayout class projection")
        } else { -1 };
        Ok(Arc::new(LayoutParams { margins, gravity: Mutex::new(gravity) }))
    }

    fn copy_window_layout_params(&self, (width, height): (i32, i32))
        -> Result<Arc<dyn crate::native_view::LayoutParamsObject>, CallbackFailure> {
        // WindowManager.LayoutParams inherits plain ViewGroup.LayoutParams.
        Ok(LayoutParams::new(width, height))
    }
}

/// Original FrameLayout.LayoutParams, retaining its same MarginLayoutParams.
pub struct LayoutParams { margins: crate::native_view::MarginLayoutParams, gravity: Mutex<i32> }
impl LayoutParams {
    /// Original width/height constructor, gravity initially UNSPECIFIED_GRAVITY.
    pub fn new(width: i32, height: i32) -> Arc<Self> {
        Arc::new(Self { margins: crate::native_view::MarginLayoutParams::new(width, height),
            gravity: Mutex::new(-1) })
    }
    /// Original XML superclass and independent FrameLayout_Layout suffix.
    /// # Safety
    /// Context and this cursor remain on their original synchronous owner.
    pub unsafe fn new_xml(context: &dyn ViewContext,
        parser: &mut native_system_resources_client::XmlResourceParser)
        -> Result<Arc<Self>, CallbackFailure> {
        let layout = Arc::new(Self {
            margins: crate::native_view::MarginLayoutParams::new_xml(context, parser)?, gravity: Mutex::new(-1) });
        let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut attributes = theme.obtain_styled_attributes_xml(parser, &r::FRAMELAYOUT_LAYOUT, 0, 0)
            .map_err(read_diagnostic)?;
        *layout.gravity.lock().unwrap_or_else(|error| error.into_inner()) =
            attributes.get_int(r::FRAMELAYOUT_LAYOUT_LAYOUT_GRAVITY, -1)?;
        attributes.recycle().map_err(read_diagnostic)?;
        Ok(layout)
    }
    /// Same current public gravity field.
    pub fn gravity(&self) -> i32 { *self.gravity.lock().unwrap_or_else(|error| error.into_inner()) }
}
impl crate::native_view::LayoutParamsObject for LayoutParams {
    fn class_name(&self) -> &'static str { "android.widget.FrameLayout$LayoutParams" }
    fn base(&self) -> &crate::native_view::LayoutParams { self.margins.base() }
    fn is_frame_layout(&self) -> bool { true }
    fn is_linear_layout(&self) -> bool { false }
    fn margin_fields(&self) -> Option<&crate::native_view::MarginLayoutParams> { Some(&self.margins) }
    fn frame_gravity(&self) -> Option<i32> { Some(self.gravity()) }
    fn set_frame_gravity(&self,gravity:i32)->Result<(),CallbackFailure>{
        *self.gravity.lock().unwrap_or_else(|error|error.into_inner())=gravity;Ok(())
    }
    fn linear_values(&self) -> Option<(f32, i32)> { None }
    fn resolve_layout_direction(&self, direction: i32) { self.margins.resolve_layout_direction(direction); }
}
impl FrameLayout {
    unsafe fn measure_in_read(&self, width_spec: i32, height_spec: i32,
        source: Option<&crate::native_view::ViewReadLoan<'_>>) -> Result<(), CallbackFailure> {
        if let Some(result) = self.view().application_class().and_then(|class|
            class.on_measure(self.view(), width_spec, height_spec)) { return result; }
        self.on_measure_super_in_read(self, width_spec, height_spec, source)
    }
    /// FrameLayout(Context) calls ViewGroup(Context), then initializes its own fields.
    /// # Safety
    /// Context overrides run on their original owner with the component/image rooted.
    pub unsafe fn new_context(context: Arc<dyn ViewContext>, class_name: &[u16],
        resources: &ConstructorResources) -> Result<Arc<Self>, CallbackFailure> {
        Self::new_context_with_background(context, class_name, resources, None)
    }

    /// Decor's actual setBackgroundDrawable override is dispatched while the
    /// original PhoneWindow field is still null during superclass construction.
    /// # Safety
    /// The setter is the concrete constructor's original synchronous method.
    pub unsafe fn new_context_with_background(context: Arc<dyn ViewContext>, class_name: &[u16],
        resources: &ConstructorResources,
        background: Option<&dyn Fn(Option<DrawableReference>) -> Result<(), CallbackFailure>>)
        -> Result<Arc<Self>, CallbackFailure> {
        Self::new_context_class(context, class_name, resources, background, None)
    }

    /// Same original one-argument superclass call for an APP declaring class.
    /// # Safety
    /// The class metadata and Context are rooted on the original main owner.
    pub unsafe fn new_context_with_class(context: Arc<dyn ViewContext>, class_name: &[u16],
        resources: &ConstructorResources, application_class: Option<Arc<crate::native_view::ApplicationClass>>)
        -> Result<Arc<Self>, CallbackFailure> {
        Self::new_context_class(context, class_name, resources, None, application_class)
    }

    unsafe fn new_context_class(context: Arc<dyn ViewContext>, class_name: &[u16],
        resources: &ConstructorResources,
        background: Option<&dyn Fn(Option<DrawableReference>) -> Result<(), CallbackFailure>>,
        application_class: Option<Arc<crate::native_view::ApplicationClass>>)
        -> Result<Arc<Self>, CallbackFailure> {
        let fields = Mutex::new(Fields {
            measure_all_children: false, foreground_padding: [0; 4],
            match_parent_children: Vec::new(),
        });
        let methods = ConstructorMethods { fields: &fields, background, application_class };
        let group = ViewGroup::new_styled_with_overrides(context, class_name, resources,
            None, 0, &methods)?;
        // FrameLayout's explicit field initializers run after super; a gravity
        // call inside View may have temporarily written these same four fields.
        fields.lock().unwrap_or_else(|error| error.into_inner()).foreground_padding = [0; 4];
        let frame = Arc::new(Self { group, fields });
        let allocation: Arc<dyn ViewObject> = frame.clone();
        frame.view().bind_allocation(&allocation);
        Ok(frame)
    }

    /// FrameLayout(Context, AttributeSet)'s actual style suffix over the same
    /// inherited ViewGroup and live XmlBlock START_TAG.
    /// # Safety
    /// Invoke on the original inflater owner, keeping this Context/component/image
    /// and parser cursor live until the real constructor or its failure returns.
    pub unsafe fn new_styled_xml(context: Arc<dyn ViewContext>, class_name: &[u16],
        resources: &ConstructorResources,
        parser: &mut native_system_resources_client::XmlResourceParser,
        source_layout_id: u32) -> Result<Arc<Self>, CallbackFailure> {
        Self::new_styled_with_class(context, class_name, resources, Some(parser),
            source_layout_id, None)
    }

    /// FrameLayout(Context, AttributeSet), including an actual null AttributeSet.
    /// # Safety
    /// Parser/Context/declaring image remain live on the original constructor owner.
    pub unsafe fn new_styled_with_class(context: Arc<dyn ViewContext>, class_name: &[u16],
        resources: &ConstructorResources,
        parser: Option<&mut native_system_resources_client::XmlResourceParser>,
        source_layout_id: u32, application_class: Option<Arc<crate::native_view::ApplicationClass>>)
        -> Result<Arc<Self>, CallbackFailure> {
        Self::new_styled_with_class_and_style(context, class_name, resources, parser, source_layout_id, [0, 0], application_class)
    }

    /// Same original four-argument superclass constructor for ScrollView. Existing
    /// two-argument entries above retain their original zero-style parameters.
    /// # Safety
    /// Same Context/declaring allocation and optional parser on the original owner.
    pub unsafe fn new_styled_with_class_and_style(context: Arc<dyn ViewContext>, class_name: &[u16],
        resources: &ConstructorResources,
        mut parser: Option<&mut native_system_resources_client::XmlResourceParser>,
        source_layout_id: u32, style: [u32; 2], application_class: Option<Arc<crate::native_view::ApplicationClass>>)
        -> Result<Arc<Self>, CallbackFailure> {
        let fields = Mutex::new(Fields {
            measure_all_children: false, foreground_padding: [0; 4],
            match_parent_children: Vec::new(),
        });
        let methods = ConstructorMethods { fields: &fields, background: None, application_class };
        let group = ViewGroup::new_styled_with_style_and_overrides(context.clone(), class_name, resources,
            parser.as_deref_mut(), source_layout_id, style, &methods)?;
        fields.lock().unwrap_or_else(|error| error.into_inner()).foreground_padding = [0; 4];
        let frame = Arc::new(Self { group, fields });
        let allocation: Arc<dyn ViewObject> = frame.clone();
        frame.view().bind_allocation(&allocation);
        let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut attributes = match parser {
            Some(parser) => theme.obtain_styled_attributes_xml(parser, &r::FRAMELAYOUT, style[0], style[1]),
            None => theme.obtain_styled_attributes_null(&r::FRAMELAYOUT, style[0], style[1]),
        }.map_err(read_diagnostic)?;
        frame.view().save_attribute_data_for_styleable()?;
        if attributes.get_boolean_classified(r::FRAMELAYOUT_MEASUREALLCHILDREN, false)? {
            frame.set_measure_all_children(true);
        }
        attributes.recycle().map_err(read_diagnostic)?;
        Ok(frame)
    }

    /// Original field assignment; no layout request is made by this setter.
    pub fn set_measure_all_children(&self, measure_all: bool) {
        self.fields.lock().unwrap_or_else(|error| error.into_inner())
            .measure_all_children = measure_all;
    }

    /// Actual superclass object, with its original mutable children and flags.
    pub fn group(&self) -> &Arc<ViewGroup> { &self.group }
    /// The same allocation's inherited View.
    pub fn view(&self) -> &Arc<View> { self.group.view() }

    // Keep the same list state across reentrant measure callbacks. Retire
    // the previous children outside the field lock and reuse the backing array
    // if a callback has not already installed storage.
    fn clear_match_parent_children(&self) {
        let mut children = {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            if fields.match_parent_children.is_empty() {
                return;
            }
            std::mem::take(&mut fields.match_parent_children)
        };
        children.clear();
        let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
        if fields.match_parent_children.capacity() == 0 {
            fields.match_parent_children = children;
        }
    }

    fn add_match_parent_child(&self, child: crate::native_view::ViewBinding)
        -> Result<(), CallbackFailure> {
        let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
        let children = &mut fields.match_parent_children;
        if children.capacity() == 0 {
            children.try_reserve_exact(1)
        } else {
            children.try_reserve(1)
        }.map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        children.push(child);
        Ok(())
    }

    /// Original virtual FrameLayout gravity setter on this same inherited View.
    /// # Safety
    /// Drawable and layout callbacks execute on the original calling owner.
    pub unsafe fn set_foreground_gravity(&self, gravity: i32) -> Result<(), CallbackFailure> {
        set_foreground_gravity(self.view(), &self.fields, gravity)
    }
}

// Preserve the original gravity/null guard and the foreground lease's branch-local Drop.
#[allow(clippy::unnecessary_unwrap)]
unsafe fn set_foreground_gravity(view: &Arc<View>, fields: &Mutex<Fields>, gravity: i32)
    -> Result<(), CallbackFailure> {
    if view.foreground_gravity() == gravity { return Ok(()); }
    view.set_foreground_gravity(gravity)?;
    let foreground = view.foreground();
    if view.foreground_gravity() == 0x77 && foreground.is_some() {
        let foreground = foreground.expect("same original foreground after non-null guard");
        let handle = foreground.lock().unwrap_or_else(|error| error.into_inner()).as_native_handle();
        let mut padding = crate::native_graphics_drawable::Insets::default();
        if crate::native_graphics_drawable::borrow_instance(handle).get_padding(&mut padding)? {
            fields.lock().unwrap_or_else(|error| error.into_inner()).foreground_padding =
                [padding.left, padding.top, padding.right, padding.bottom];
        }
    } else {
        fields.lock().unwrap_or_else(|error| error.into_inner()).foreground_padding = [0; 4];
    }
    view.request_layout()
}

fn read_diagnostic(message: String) -> CallbackFailure {
    CallbackFailure::new(native_resources_read_abi::ResourceReadError {
        not_found: false, message, original: None,
    })
}
