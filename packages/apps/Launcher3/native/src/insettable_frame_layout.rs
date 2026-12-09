// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original InsettableFrameLayout fields/methods on its same FrameLayout superclass.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::views::declared_view::{DeclaredClass, VIEW_INTERFACES};
use crate::launcher_root_view::insets_diagnostic_marker;
use native_handler_runtime::CallbackFailure;
use native_view_client::{ConstructorContext, LayoutParams, LayoutParamsClass,
    ScopedViewResult, View, ViewCallback, ViewCallbacks};
use native_system_resources_client::XmlParserSdkView;
use std::cell::Cell;

fn dispatch_insets(child: &ScopedViewResult<'_>, insets: [i32; 4])
    -> Result<bool, CallbackFailure> {
    if let Some(interfaces) = VIEW_INTERFACES.get(child) {
        let Some(set_insets) = interfaces.set_insets else { return Ok(false); };
        set_insets(child, insets)?;
        return Ok(true);
    }
    Ok(false)
}

/// Original inherited Rect mInsets. Code is original declaring-image liveness,
/// not another Android Context/field/cache.
pub struct InsettableFrameLayout { insets:Cell<[i32;4]> }
pub trait InsettableClass:DeclaredClass{
    fn insettable_frame(&self)->&InsettableFrameLayout;
}
impl InsettableFrameLayout {
    pub fn new()->Self{Self{insets:Cell::new([0;4])}}
    pub fn insets(&self)->[i32;4]{self.insets.get()}
    /// Original live child loop; the Rect commit is after all actual child operations.
    pub fn set_insets(&self,view:&View,insets:[i32;4])->Result<(),CallbackFailure>{
        insets_diagnostic_marker("insets.frame.enter");
        insets_diagnostic_marker("insets.frame.count.enter");
        let count=view.child_count()?;
        insets_diagnostic_marker("insets.frame.count.return");
        for index in 0..count{
            insets_diagnostic_marker("insets.frame.child.enter");
            let child=view.child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            insets_diagnostic_marker("insets.frame.child.return");
            self.set_child_insets(&child,insets,self.insets.get())?;
        }
        self.insets.set(insets);
        insets_diagnostic_marker("insets.frame.return");
        Ok(())
    }
    fn set_child_insets(&self,child:&native_view_client::ScopedViewResult<'_>,new:[i32;4],old:[i32;4])
        ->Result<(),CallbackFailure>{
        // The original cast happens BEFORE instanceof Insettable, even for an implementing child.
        insets_diagnostic_marker("insets.child.params_get.enter");
        let params=child.view().layout_params()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        insets_diagnostic_marker("insets.child.params_get.return");
        insets_diagnostic_marker("insets.child.params_class.enter");
        let ignore = LayoutFields::for_params(&params)?.ok_or_else(|| native_throwable_sdk::class_cast_message(Some(
            &"LayoutParams cannot be cast to InsettableFrameLayout.LayoutParams".to_utf16_vec())))?;
        insets_diagnostic_marker("insets.child.params_class.return");
        insets_diagnostic_marker("insets.child.callback.enter");
        let insettable=dispatch_insets(child,new)?;
        insets_diagnostic_marker("insets.child.callback.return");
        if !insettable&&!ignore{
            insets_diagnostic_marker("insets.child.margins.enter");
            let mut margins=params.margins()?;
            for index in 0..4{margins[index]=margins[index].wrapping_add(new[index].wrapping_sub(old[index]));}
            params.set_margin_fields(margins)?;
            insets_diagnostic_marker("insets.child.margins.return");
        }
        insets_diagnostic_marker("insets.child.params_set.enter");
        child.view().set_layout_params(Some(&params))?;
        insets_diagnostic_marker("insets.child.params_set.return");
        Ok(())
    }
    /// Original static dispatchInsets does not assign child LayoutParams.
    pub fn dispatch_insets(parent:&View,insets:[i32;4])->Result<(),CallbackFailure>{
        let count=parent.child_count()?;
        for index in 0..count{
            let child=parent.child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            dispatch_insets(&child,insets)?;
        }
        Ok(())
    }
    /// Original inherited virtuals of the declaring FrameLayout subclass.
    pub const fn callbacks<T: InsettableClass>() -> ViewCallbacks<T> {
        ViewCallbacks {
            on_view_added: Some(|entry, child| entry.fields().insettable_frame().on_view_added(entry.view(), child)),
            generate_layout_params: Some(layout_params::<T>),
            check_layout_params: Some(|_, params| Ok(LayoutFields::for_params(params)?.is_some())),
            copy_layout_params: Some(|_, params| LayoutFields::copied(params)),
            ..ViewCallbacks::INHERITED
        }
    }
    pub(crate) fn on_view_added(&self,view:&View,child:&native_view_client::ScopedViewResult<'_>)->Result<(),CallbackFailure>{
        if !view.is_attached_to_window()?{return Ok(());}
        self.set_child_insets(child,self.insets.get(),[0;4])
    }
}

fn layout_params<T>(_: ViewCallback<'_, T>, context: Option<&ConstructorContext>, attributes: Option<&XmlParserSdkView>)
    -> Result<LayoutParams, CallbackFailure> {
    let context = context.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let attributes = attributes.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    LayoutFields::xml(context, attributes)
}

pub struct LayoutFields{ignore_insets:Cell<bool>}
static LAYOUT_PARAMS_CLASS: LayoutParamsClass<LayoutFields> =
    LayoutParamsClass::new("com.android.launcher3.InsettableFrameLayout$LayoutParams");

impl LayoutFields {
    pub(crate) fn new() -> Self { Self { ignore_insets: Cell::new(false) } }

    pub(crate) fn ignore_insets(&self) -> bool { self.ignore_insets.get() }

    fn for_params(params: &LayoutParams) -> Result<Option<bool>, CallbackFailure> {
        let own = LAYOUT_PARAMS_CLASS.with(params, |fields| Ok(fields.map(Self::ignore_insets)))?;
        if own.is_some() {
            return Ok(own);
        }
        crate::views::base_drag_layer::BaseDragLayerLayoutParams::ignore_insets(params)
    }

    fn xml(context: &ConstructorContext, attributes: &XmlParserSdkView) -> Result<LayoutParams, CallbackFailure> {
        let params = native_frame_layout_client::FrameLayout::subclass_layout_params_from_xml(
            context, attributes, LAYOUT_PARAMS_CLASS.declare(Self::new()))?;
        LAYOUT_PARAMS_CLASS.with(&params, |fields| {
            fields.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?
                .initialize_xml(context, attributes)
        })?;
        Ok(params)
    }

    pub(crate) fn initialize_xml(&self,context:&ConstructorContext,attributes:&XmlParserSdkView)
        ->Result<(),CallbackFailure>{
        let theme=context.theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut parser=native_system_resources_client::XmlResourceParser::from_sdk_view(attributes.clone())
            .map_err(|_|CallbackFailure::new(UnpairedAttributes))?;
        let mut values=theme.obtain_styled_attributes_xml_classified(&mut parser,
            &crate::r::INSETTABLEFRAMELAYOUT_LAYOUT,0,0)?;
        self.ignore_insets.set(values.get_boolean_classified(
            crate::r::INSETTABLEFRAMELAYOUT_LAYOUT_LAYOUT_IGNOREINSETS,false)?);
        values.recycle_classified()
    }
    fn copied(source: &LayoutParams) -> Result<LayoutParams, CallbackFailure> {
        native_frame_layout_client::FrameLayout::copy_subclass_layout_params(
            source, LAYOUT_PARAMS_CLASS.declare(Self::new()))
    }
}
#[derive(Debug)]
struct UnpairedAttributes;
impl std::fmt::Display for UnpairedAttributes{
    fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
        out.write_str("LayoutParams original AttributeSet has no matching XmlBlock owner")
    }
}
impl std::error::Error for UnpairedAttributes{}
