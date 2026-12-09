// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/CheckBox.java
//   Copyright (C) 2006 The Android Open Source Project
// frameworks/base/core/java/com/android/internal/view/menu/ExpandedMenuView.java
//   Copyright (C) 2006 The Android Open Source Project

//! Original resource/parser inflation and the concrete built-in constructor path.
//! The monitor, transient arguments, Factory2 order and original close/finally
//! are retained. Unmigrated tag/exception receivers remain explicit failures.
#[cfg(native_framework_libcore)]
use crate::native_trace_client;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{LayoutInflater, LayoutInflaterReference};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{ClassifiedXmlResourceError, XmlResourceEvent, XmlResourceParser};
use crate::native_view::{ConstructorResources, View, ViewContext, ViewObject};
use std::sync::Arc;

const TRACE_TAG_VIEW: u64 = 1 << 3;
const ANDROID_THEME_ATTRIBUTE: u32 = 0x0101_0000;

// This original argument pair is borrowed only across one inflation recursion.
// A source is the caller/Factory's already accepted SAME parent, never a child
// or an allocation-derived substitute. Built-in private parents keep their
// existing explicit Factory-argument acceptance when one is actually needed.
#[derive(Clone, Copy)]
struct ParentView<'a> {
    allocation: &'a Arc<dyn ViewObject>,
    source: Option<&'a crate::native_view::ViewReference>,
}

struct CreatedView {
    allocation: Arc<dyn ViewObject>,
    context: Arc<dyn ViewContext>,
    // Keep the same accepted object through recursion. Declared
    // constructors preserve their original independent final acceptance.
    factory_return: Option<crate::native_view::ViewReference>,
    independent_result: bool,
}
impl CreatedView {
    fn parent(&self) -> ParentView<'_> {
        ParentView { allocation: &self.allocation, source: self.factory_return.as_ref() }
    }
    fn into_reference(mut self) -> Result<crate::native_view::ViewReference, CallbackFailure> {
        // Built-in ctor/Factory/parent already completed this exact receiver.
        // Declared constructors keep their original final acceptance; its
        // physical object stays held through acceptance and error readout.
        if !self.independent_result {
            if let Some(view) = self.factory_return.take() { return Ok(view); }
        }
        crate::native_view::ViewBinding::from_allocation(&self.allocation).rooted()
    }

}

impl LayoutInflater {
    /// Original resource overload: first virtual Resources read, getLayout,
    /// parser overload, then the same parser.close in finally, including error.
    /// # Safety
    /// The same original component/image remains rooted on its actual caller.
    pub unsafe fn inflate(self: &Arc<Self>, resource: u32,
        root: Option<crate::native_view::ViewReference>, attach_to_root: bool, ids: &ConstructorResources)
        -> Result<crate::native_view::ViewReference, CallbackFailure> {
        let reference = self.reference()?;
        reference.inflate(resource, root, attach_to_root, ids)
    }
}

impl LayoutInflater {
    /// Same LayoutInflater.inflate overload held by a ViewStub, with detached output.
    pub(crate) unsafe fn inflate_for_stub(&self, resource: u32, root: &crate::native_view::ViewReference,
        ids: &ConstructorResources)
        -> Result<crate::native_view::ViewReference, CallbackFailure> {
        // The original ViewStub holds this same inflater allocation. No new
        // inflater/context is made to invoke its actual resource overload.
        let context = self.context.rooted()?;
        let _context_object = context.retained_context()?;
        let bindings = self.fields.lock().unwrap_or_else(|error| error.into_inner()).private_factory.clone();
        let mut _private_factories = Vec::with_capacity(bindings.len());
        for binding in bindings { _private_factories.push(binding.retain()?); }
        let parent = Some((root.allocation()?, root.clone()));
        inflate_resource(self, &context, resource, parent, false, ids)?.into_reference()
    }
}

impl LayoutInflaterReference {
    /// Same original inflate(resource, root, attachToRoot), independently rooted.
    /// # Safety
    /// Invoke factories and the shared parser only on their original caller.
    /// root carries the actual complete parent argument throughout recursion;
    /// it is not reconstructed from that parent's allocation for local reads.
    pub unsafe fn inflate(&self, resource: u32, root: Option<crate::native_view::ViewReference>,
        attach_to_root: bool, ids: &ConstructorResources)
        -> Result<crate::native_view::ViewReference, CallbackFailure> {
        // Resolve the original argument before Resources/parser effects,
        // retaining its same completed source alongside that allocation.
        let parent = root.as_ref().map(|root| root.allocation().map(|allocation|
            (allocation, root.clone()))).transpose()?;
        inflate_resource(&self.inflater, &self.context, resource, parent, attach_to_root, ids)?.into_reference()
    }
}

unsafe fn inflate_resource(inflater: &LayoutInflater, context: &Arc<dyn ViewContext>,
    resource: u32,
    root: Option<(Arc<dyn ViewObject>, crate::native_view::ViewReference)>, attach_to_root: bool, ids: &ConstructorResources)
    -> Result<CreatedView, CallbackFailure> {
    let resources = context.view_resources()?;
    // initPrecompiledViews(false) is the real constructor's disabled pure-VM
    // implementation branch; it has no resource lookup or substitute View.
    let mut parser = resources.ok_or_else(native_throwable_sdk::null_pointer_failure)?
        .layout(resource).map_err(resource_failure)?;
    let result = inflate_parser(inflater, context, &mut parser, resource, root, attach_to_root, ids);
    parser.close();
    result
}

unsafe fn inflate_parser(inflater: &LayoutInflater, context: &Arc<dyn ViewContext>,
    parser: &mut XmlResourceParser, source_layout: u32,
    root: Option<(Arc<dyn ViewObject>, crate::native_view::ViewReference)>,
    attach_to_root: bool, ids: &ConstructorResources)
    -> Result<CreatedView, CallbackFailure> {
    let (root, mut root_source) = match root {
        Some((allocation, source)) => (Some(allocation), Some(source)), None => (None, None),
    };
    let _constructor_monitor = inflater.constructor_monitor.enter();
    native_trace_client::trace_begin(TRACE_TAG_VIEW, Some("inflate"));
    let previous_context = {
        let mut fields = inflater.fields.lock().unwrap_or_else(|error| error.into_inner());
        std::mem::replace(&mut fields.constructor_context, Some(context.clone()))
    };
    // This original notification is outside the catch/finally block. It does
    // not create AttachInfo for an unattached root.
    if let Some(root) = &root {
        root.inherited_view().notify_renderer_of_expensive_frame_if_attached()?;
    }
    let result = (|| {
        let event = advance_to_root(parser)?;
        let name = event.name.as_deref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if name == "merge" {
            if root.is_none() || !attach_to_root {
                return Err(inflate_exception("<merge /> can be used only with a valid ViewGroup root and attachToRoot=true"));
            }
            let root = root.as_ref().expect("original merge root guard");
            inflate_children(inflater, parser, event.depth, ParentView { allocation: root,
                source: root_source.as_ref() }, context, source_layout, false, ids)?;
            return Ok(CreatedView { allocation: root.clone(), context: context.clone(),
                factory_return: root_source.take(), independent_result: false });
        }
        let temporary = create_from_tag(inflater, root.as_ref().map(|root| ParentView {
            allocation: root, source: root_source.as_ref() }), name, context.clone(), parser,
            source_layout, ids)?;
        let returned_root = {
        if root.is_none() {
            temporary.allocation.inherited_view().notify_renderer_of_expensive_frame_if_attached()?;
        }
        let parameters = if let Some(root) = &root {
            let group = root.inherited_group().ok_or_else(|| native_throwable_sdk::class_cast_message(
                Some(&"layout root is not a ViewGroup".to_utf16_vec())))?;
            let parameters = group.generate_layout_params(parser)?;
            if !attach_to_root { temporary.allocation.inherited_view().set_layout_params(Some(parameters.clone()))?; }
            Some(parameters)
        } else { None };
        inflate_children(inflater, parser, event.depth, temporary.parent(), &temporary.context,
            source_layout, true, ids)?;
        if let Some(root) = &root {
            if attach_to_root {
                root.inherited_group().expect("same original root checked before child recursion")
                    .add_view_in_source(Some(temporary.allocation.clone()), -1,
                        parameters.expect("same original non-null root's LayoutParams"),
                        temporary.factory_return.as_ref(), root_source.as_ref())?;
            }
        }
        if attach_to_root { root } else { None }
        };
        match returned_root {
            Some(root) => Ok(CreatedView { allocation: root, context: context.clone(),
                factory_return: root_source.take(), independent_result: false }),
            None => Ok(temporary),
        }
    })();
    // Original catches need the real wrapper, message/cause and explicit empty
    // stack. Unknown Native failures are not relabelled as Android Exceptions.
    let result = result.map_err(|original| wrap_inflate_catch(context, parser, original));
    let previous_attributes = {
        let mut fields = inflater.fields.lock().unwrap_or_else(|error| error.into_inner());
        fields.constructor_context = previous_context;
        fields.constructor_attributes.take()
    };
    drop(previous_attributes);
    native_trace_client::trace_end(TRACE_TAG_VIEW);
    result
}

fn next(parser: &mut XmlResourceParser) -> Result<XmlResourceEvent, CallbackFailure> {
    parser.next_event_typed().map_err(|error| match error {
        ClassifiedXmlResourceError::Parser(error) | ClassifiedXmlResourceError::Resource(error) =>
            resource_failure(error),
    })
}

fn advance_to_root(parser: &mut XmlResourceParser) -> Result<XmlResourceEvent, CallbackFailure> {
    loop {
        let event = next(parser)?;
        if event.event_type == 2 { return Ok(event); }
        if event.event_type == 1 {
            let mut message = parser.position_description()?.unwrap_or_else(|| "null".to_utf16_vec());
            message.extend(": No start tag found!".encode_utf16());
            return Err(inflate_exception_units(Some(&message)));
        }
    }
}

unsafe fn create_from_tag(inflater: &LayoutInflater, parent: Option<ParentView<'_>>,
    name: &str, context: Arc<dyn ViewContext>, parser: &mut XmlResourceParser,
    source_layout: u32, ids: &ConstructorResources) -> Result<CreatedView, CallbackFailure> {
    create_from_tag_themed(inflater, parent, name, context, parser, source_layout, ids, false)
}

#[allow(clippy::too_many_arguments)] // Original include keeps its explicit theme-override bit.
unsafe fn create_from_tag_themed(inflater: &LayoutInflater, parent: Option<ParentView<'_>>,
    name: &str, context: Arc<dyn ViewContext>, parser: &mut XmlResourceParser,
    source_layout: u32, ids: &ConstructorResources, ignore_theme: bool)
    -> Result<CreatedView, CallbackFailure> {
    let name = if name == "view" {
        let attributes = crate::native_xml::as_attribute_set(Some(crate::native_system_resources::xml_attribute_set(parser)?));
        attributes.attributes().attribute_value(crate::native_xml::xml_pull_attributes::Lookup::Name {
            namespace: None, name: Some(&[99, 108, 97, 115, 115]),
        })?.map(|name| name.as_ref().clone())
    } else { Some(name.to_utf16_vec()) };
    if ignore_theme {
        return create_from_tag_with_context(inflater, parent, name.as_deref(), context, parser,
            source_layout, ids);
    }
    let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let mut attributes = theme.obtain_styled_attributes_xml_classified(parser,
        &[ANDROID_THEME_ATTRIBUTE], 0, 0)?;
    let theme_id = attributes.get_resource_id_classified(0, 0)?;
    if theme_id != 0 {
        // The true wrapper is constructed before recycle. It is not replaced by
        // the original Context or by a Theme-only copy while its body is absent.
        let wrapped = context.clone().wrap_theme(theme_id as u32)?;
        attributes.recycle_classified()?;
        return create_from_tag_with_context(inflater, parent, name.as_deref(), wrapped, parser,
            source_layout, ids);
    }
    attributes.recycle_classified()?;
    create_from_tag_with_context(inflater, parent, name.as_deref(), context, parser, source_layout, ids)
}

unsafe fn create_from_tag_with_context(inflater: &LayoutInflater,
    parent: Option<ParentView<'_>>, name: Option<&[u16]>, context: Arc<dyn ViewContext>,
    parser: &mut XmlResourceParser, source_layout: u32, ids: &ConstructorResources)
    -> Result<CreatedView, CallbackFailure> {
    // The XML theme wrapper/TypedArray work is outside createViewFromTag's try.
    let catch_context = context.clone();
    let result = (|| {
    // tryCreateView begins with name.equals(TAG_1995). A missing <view class>
    // reaches this original NPE only after theme/wrapper/recycle, inside this
    // catch and before Factory or declared-constructor arguments are read.
    let name = name.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let parent_object = parent.map(|parent| match parent.source {
        Some(source) => Ok(source.as_reference()),
        None => parent.allocation.inherited_view().reference().map(|view| view.as_reference()),
    }).transpose()?;
    let context_object = context.retained_context()?;
    let factory_context = crate::native_view::constructor_context::for_inflation(context.clone(), context_object);
    let parent = parent_object.map(|reference| {
        crate::native_view::object_abi::View::issue(reference, &factory_context)
    });
    let parser_object = parser.sdk_view()?;
    let (factory2, factory, private) = {
        let fields = inflater.fields.lock().unwrap_or_else(|error| error.into_inner());
        (fields.factory2.clone(), fields.factory.clone(), fields.private_factory.clone())
    };
    let mut returned = match factory2.or(factory) {
        Some(factory) => factory.on_create_view(parent.as_ref(), name, &factory_context, &parser_object)?,
        None => None,
    };
    if returned.is_none() {
        for binding in private {
            let factory = binding.retain()?;
            returned = factory.on_create_view(parent.as_ref(), name, &factory_context, &parser_object)?;
            if returned.is_some() { break; }
        }
    }
    if let Some(returned) = returned {
        let view = crate::native_view::ViewReference::from_borrowed_reference(returned.borrowed_reference())
            .ok_or_else(|| unpaired("returned Factory View SDK projection"))?;
        let allocation = view.allocation()?;
        let context = allocation.inherited_view().context().cloned()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        return Ok(CreatedView { allocation, context, factory_return: Some(view), independent_result: false });
    }
    let previous_context = {
        let mut fields = inflater.fields.lock().unwrap_or_else(|error| error.into_inner());
        // AttributeSet retention uses the original XmlBlock.Parser Arc.
        // The paired cursor itself is still used only on the current owner.
        fields.constructor_attributes = Some(native_application_abi::SharedReference::from_owned(parser_object.into_reference()));
        std::mem::replace(&mut fields.constructor_context, Some(context.clone()))
    };
    native_trace_client::trace_begin_utf16(TRACE_TAG_VIEW, Some(name));
    // createView's constructor-argument finally precedes its catch; the enclosing
    // createViewFromTag restores its own argument only after that catch/trace finally.
    // These are the same original argument slot, including recursive constructors.
    let constructor_context = {
        let mut fields = inflater.fields.lock().unwrap_or_else(|error| error.into_inner());
        std::mem::replace(&mut fields.constructor_context, Some(context.clone()))
    };
    let mut declared_return = None;
    let result = construct_builtin(inflater, name, context.clone(), parser, source_layout, ids,
        &mut declared_return);
    inflater.fields.lock().unwrap_or_else(|error| error.into_inner()).constructor_context = constructor_context;
    let result = result.map_err(|original| wrap_constructor_catch(&context, parser, name, original));
    native_trace_client::trace_end(TRACE_TAG_VIEW);
    inflater.fields.lock().unwrap_or_else(|error| error.into_inner()).constructor_context = previous_context;
    result.map(|allocation| {
        let (factory_return, independent_result) = match declared_return {
            Some((view, independent)) => (Some(view), independent),
            None => (None, false),
        };
        CreatedView { allocation, context, factory_return, independent_result }
    })
    })();
    result.map_err(|original| wrap_tag_catch(&catch_context, parser, name, original))
}

unsafe fn construct_builtin(inflater: &LayoutInflater, name: &[u16], context: Arc<dyn ViewContext>,
    parser: &mut XmlResourceParser, source_layout: u32, ids: &ConstructorResources,
    declared_return: &mut Option<(crate::native_view::ViewReference, bool)>)
    -> Result<Arc<dyn ViewObject>, CallbackFailure> {
    if inflater.fields.lock().unwrap_or_else(|error| error.into_inner()).filter.is_some() {
        return Err(unpaired("LayoutInflater Filter.onLoadClass"));
    }
    let view_context = context.clone();
    // Only built-in dispatch needs scalar names. Every declared/Factory/error
    // consumer below keeps the original UTF-16, including isolated surrogates.
    let scalar_name = String::from_utf16(name).ok();
    match scalar_name.as_deref().unwrap_or("") {
        "FrameLayout" | "android.widget.FrameLayout" => Ok(crate::native_frame_layout::FrameLayout::new_styled_xml(
            view_context, &"android.widget.FrameLayout".to_utf16_vec(), ids, parser, source_layout)?),
        "android.window.SplashScreenView" => Ok(crate::native_splash_screen_view::SplashScreenView::new_xml(
            view_context, ids, parser, source_layout)?),
        "com.android.internal.widget.DialogTitle" => {
            let (widget, view) = crate::native_dialog_title::DialogTitle::new_xml(view_context, ids, parser, source_layout)?;
            *declared_return = Some((view, false));
            Ok(widget)
        }
        "com.android.internal.widget.ButtonBarLayout" => Ok(crate::native_button_bar_layout::ButtonBarLayout::new_xml(
            view_context, ids, parser, source_layout)?),
        "com.android.internal.view.menu.ListMenuItemView" => Ok(crate::native_menu::row::ListMenuItemView::new_xml(
            view_context, ids, parser, source_layout)?),
        "com.android.internal.view.menu.ExpandedMenuView" => Ok(crate::native_adapter::list_view::ListView::new_expanded_menu_xml(
            view_context, ids, parser, source_layout)?),
        "com.android.internal.view.menu.IconMenuView" => Ok(crate::native_menu::icon_view::IconMenuView::new_xml(
            view_context, ids, parser, source_layout)?),
        "com.android.internal.view.menu.IconMenuItemView" => {
            let (widget, view) = crate::native_menu::icon_item::IconMenuItemView::new_xml(view_context, ids, parser, source_layout)?;
            *declared_return = Some((view, false));
            Ok(widget)
        }
        "com.android.internal.view.menu.ActionMenuItemView" => Ok(crate::native_toolbar::action_menu::ActionMenuItemView::new_xml(
            view_context, ids, parser, source_layout)?),
        "com.android.internal.widget.AlertDialogLayout" => Ok(crate::native_alert_dialog_layout::AlertDialogLayout::new_styled(
            view_context, ids, Some(parser), source_layout, [0, 0])?),
        "com.android.internal.widget.ActionBarContainer" => Ok(crate::native_toolbar::action_bar_container::ActionBarContainer::new(
            view_context, ids, Some(parser), source_layout)?),
        "com.android.internal.widget.ActionBarOverlayLayout" => Ok(crate::native_toolbar::action_bar_overlay_layout::ActionBarOverlayLayout::new(
            view_context, ids, parser, source_layout)?),
        "com.android.internal.widget.ActionBarContextView" => Ok(crate::native_toolbar::context_view::ActionBarContextView::new(
            view_context, ids, Some(parser), source_layout)?),
        "ScrollView" | "android.widget.ScrollView" => Ok(crate::native_scroll_view::ScrollView::new_xml(
            view_context, ids, parser, source_layout)?),
        "ListView" | "android.widget.ListView" => Ok(crate::native_adapter::list_view::ListView::new_xml(
            view_context, ids, parser, source_layout)?),
        "Spinner" | "android.widget.Spinner" => {
            use crate::native_adapter::spinner::{Spinner, MODE_THEME, SPINNER_STYLE};
            Ok(Spinner::new(view_context, ids, Some(parser), source_layout, [SPINNER_STYLE, 0], MODE_THEME, None)?)
        }
        "com.android.internal.app.AlertController$RecycleListView" => Ok(crate::native_adapter::list_view::ListView::new_alert_list_xml(
            view_context, ids, parser, source_layout)?),
        "LinearLayout" | "android.widget.LinearLayout" => Ok(crate::native_linear_layout::LinearLayout::new_xml(
            view_context, ids, parser, source_layout)?),
        "ActionMenuView" | "android.widget.ActionMenuView" => Ok(crate::native_toolbar::action_menu::ActionMenuView::new(
            view_context, ids, Some(parser), source_layout)?),
        "RelativeLayout" | "android.widget.RelativeLayout" => Ok(crate::native_relative_layout::RelativeLayout::new_styled_with_class(
            view_context, &"android.widget.RelativeLayout".to_utf16_vec(), ids, Some(parser), source_layout, 0, None)?),
        "TextView" | "android.widget.TextView" => {
            let (widget, view) = crate::native_text_view::TextView::new_xml(view_context, ids, parser, source_layout)?;
            *declared_return = Some((view, false));
            Ok(widget)
        }
        "EditText" | "android.widget.EditText" => {
            let class = crate::native_view::declaration_name!("android.widget.EditText");
            let (widget, view) = crate::native_edit_text::EditText::new_styled_with_class(
                view_context, ids, Some(parser), source_layout, None, class, None)?;
            *declared_return = Some((view, false));
            Ok(widget)
        }
        "Chronometer" | "android.widget.Chronometer" => {
            let (widget, view) = crate::native_text_view::chronometer::new_xml(view_context, ids, parser, source_layout)?;
            *declared_return = Some((view, false));
            Ok(widget)
        }
        "Button" | "android.widget.Button" => {
            let (widget, view) = crate::native_button::Button::new_xml(view_context,ids,parser,source_layout)?;
            *declared_return = Some((view, false));
            Ok(widget)
        }
        "Switch" | "android.widget.Switch" => {
            let (widget, view) = crate::native_button::switch::Switch::new_xml(view_context, ids, parser, source_layout)?;
            *declared_return = Some((view, false));
            Ok(widget)
        }
        "RadioButton" | "android.widget.RadioButton" => {
            let (widget, view) = crate::native_button::radio_button::RadioButton::new_xml(view_context, ids, parser, source_layout)?;
            *declared_return = Some((view, false));
            Ok(widget)
        }
        "CheckBox" | "android.widget.CheckBox" => {
            let (widget, view) = crate::native_button::compound_button::CheckBox::new_xml(view_context, ids, parser, source_layout)?;
            *declared_return = Some((view, false));
            Ok(widget)
        }
        "CheckedTextView" | "android.widget.CheckedTextView" => {
            let (widget, view) = crate::native_button::checked_text_view::CheckedTextView::new_xml(
                view_context, ids, parser, source_layout)?;
            *declared_return = Some((view, false));
            Ok(widget)
        }
        "ImageView" | "android.widget.ImageView" => Ok(crate::native_image_view::ImageView::new_xml(
            view_context,ids,parser,source_layout)?),
        "ImageButton" | "android.widget.ImageButton" => Ok(crate::native_image_view::ImageView::new_image_button_xml(
            view_context, ids, parser, source_layout)?),
        "ProgressBar" | "android.widget.ProgressBar" => Ok(crate::native_progress_bar::ProgressBar::new_xml(
            view_context, ids, parser, source_layout)?),
        "View" | "android.view.View" => {
            let view = View::new_styled_xml(view_context, &"android.view.View".to_utf16_vec(),
                ids, parser, source_layout)?;
            let allocation: Arc<dyn ViewObject> = view.clone();
            view.bind_allocation(&allocation);
            Ok(allocation)
        }
        "Space" | "android.widget.Space" => Ok(crate::native_space::Space::new_xml(
            view_context, ids, parser, source_layout)?),
        "Toolbar" | "android.widget.Toolbar" => Ok(crate::native_toolbar::Toolbar::new_xml(
            view_context, ids, parser, source_layout)?),
        "ViewStub" | "android.view.ViewStub" => {
            let stub = crate::native_view_stub::ViewStub::new_xml(view_context, ids, parser)?;
            let clone = inflater.clone_in_context(&context)?;
            stub.set_layout_inflater(clone);
            Ok(stub)
        }
        _ => {
            if let Some(constructors) = context.declared_view_constructors()? {
                let original_context = context.retained_context()?;
                let argument = crate::native_view::constructor_context::for_inflation(context.clone(), original_context);
                let attributes = parser.sdk_view()?;
                if let Some(returned) = constructors.create_view(name, &argument, &attributes)? {
                    let view = crate::native_view::ViewReference::from_borrowed_reference(&returned.object)
                        .ok_or_else(|| unpaired("declared constructor's original View result"))?;
                    let allocation = view.allocation()?;
                    // Do not discard the constructor's completed source and
                    // reconstruct it for each subsequent inflation operation.
                    // This is the same existing Factory2 return channel.
                    *declared_return = Some((view, true));
                    return Ok(allocation);
                }
            }
            Err(unpaired("original layout class constructor"))
        }
    }
}

#[allow(clippy::too_many_arguments)] // Original rInflate recursion carries independent caller facts.
unsafe fn inflate_children(inflater: &LayoutInflater, parser: &mut XmlResourceParser, depth: i32,
    parent: ParentView<'_>, context: &Arc<dyn ViewContext>, source_layout: u32,
    finish_inflate: bool, ids: &ConstructorResources) -> Result<(), CallbackFailure> {
    loop {
        let event = next(parser)?;
        if event.event_type == 1 || (event.event_type == 3 && event.depth <= depth) { break; }
        if event.event_type != 2 { continue; }
        let name = event.name.as_deref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        match name {
            "requestFocus" => return Err(unpaired("LayoutInflater requestFocus/restoreDefaultFocus")),
            "tag" => return Err(unpaired("LayoutInflater ViewTag/setTag")),
            "include" => {
                if event.depth == 0 { return Err(inflate_exception("<include /> cannot be the root element")); }
                parse_include(inflater, parser, event.depth, parent, context.clone(), ids)?;
            },
            "merge" => return Err(inflate_exception("<merge /> must be the root element")),
            _ => {
                let child = create_from_tag(inflater, Some(parent), name, context.clone(), parser,
                    source_layout, ids)?;
                let group = parent.allocation.inherited_group().ok_or_else(|| native_throwable_sdk::class_cast_message(
                Some(&"layout parent is not a ViewGroup".to_utf16_vec())))?;
                let parameters = group.generate_layout_params(parser)?;
                inflate_children(inflater, parser, event.depth, child.parent(), &child.context,
                source_layout, true, ids)?;
                group.add_view_in_source(Some(child.allocation.clone()), -1, parameters,
                child.factory_return.as_ref(), parent.source)?;
            }
        }
    }
    if finish_inflate { parent.allocation.on_finish_inflate()?; }
    Ok(())
}

unsafe fn parse_include(inflater: &LayoutInflater, parser: &mut XmlResourceParser, depth: i32,
    parent: ParentView<'_>, mut context: Arc<dyn ViewContext>, ids: &ConstructorResources)
    -> Result<(), CallbackFailure> {
    let group = parent.allocation.inherited_group().ok_or_else(||
        inflate_exception("<include /> can only be used inside of a ViewGroup"))?;
    let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let mut theme_array = theme.obtain_styled_attributes_xml_classified(parser,
        &[ANDROID_THEME_ATTRIBUTE], 0, 0)?;
    let theme_id = theme_array.get_resource_id_classified(0, 0)?;
    let has_theme_override = theme_id != 0;
    if has_theme_override { context = context.clone().wrap_theme(theme_id as u32)?; }
    theme_array.recycle_classified()?;

    let attributes = crate::native_xml::as_attribute_set(Some(crate::native_system_resources::xml_attribute_set(parser)?));
    let attrs = attributes.attributes();
    let lookup = crate::native_xml::xml_pull_attributes::Lookup::Name {
        namespace: None, name: Some(&[108, 97, 121, 111, 117, 116]),
    };
    let mut layout = attrs.attribute_resource_value(lookup, 0)? as u32;
    if layout == 0 {
        let value = attrs.attribute_value(lookup)?;
        let Some(value) = value.filter(|value| !value.is_empty()) else {
            return Err(inflate_exception("You must specify a layout in the include tag: <include layout=\"@layout/layoutID\" />"));
        };
        let resources = context.view_resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let package = context.package_name()?;
        // Original substring(1), not a parsed '?attr/' replacement or a default ID.
        layout = crate::native_system_resources::resource_identifier_with_defaults(&resources,
            &value[1..], Some(&[97, 116, 116, 114]), package.as_deref())?;
    }
    let temporary = {
        let mut fields = inflater.fields.lock().unwrap_or_else(|error| error.into_inner());
        fields.temp_value.get_or_insert_with(Default::default).clone()
    };
    if layout != 0 {
        let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if crate::native_system_resources::resolve_theme_attribute(&theme, layout, &temporary, true)? {
            layout = temporary.with_fields(|value| value.resource_id as u32);
        }
    }
    if layout == 0 {
        // Re-read the live same AttributeSet after external lookup/theme calls.
        let value = attrs.attribute_value(lookup)?;
        let mut message = "You must specify a valid layout reference. The layout ID ".to_utf16_vec();
        message.extend_from_slice(value.as_deref().map(Vec::as_slice).unwrap_or(&[110, 117, 108, 108]));
        message.extend(" is not valid.".encode_utf16());
        return Err(inflate_exception_units(Some(&message)));
    }
    // Original precompiled/VM branch is disabled by this inflater's constructor.
    let resources = context.view_resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let mut child_parser = resources.layout(layout).map_err(resource_failure)?;
    let result = (|| {
        let event = loop {
            let event = next(&mut child_parser)?;
            if event.event_type == 2 { break event; }
            if event.event_type == 1 {
                let mut message = parser_state_description(&context, &child_parser)?
                    .unwrap_or_else(|| "null".to_utf16_vec());
                message.extend(": No start tag found!".encode_utf16());
                return Err(inflate_exception_units(Some(&message)));
            }
        };
        let name = event.name.as_deref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if name == "merge" {
            inflate_children(inflater, &mut child_parser, event.depth, parent, &context, layout, false, ids)?;
        } else {
            let child = create_from_tag_themed(inflater, Some(parent), name, context.clone(),
                &mut child_parser, layout, ids, has_theme_override)?;
            let result = (|| {
            // Original Include styleable is attrs.xml's [android:id, android:visibility].
            let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let mut array = theme.obtain_styled_attributes_xml_classified(parser,
                &[0x0101_00d0, 0x0101_00dc], 0, 0)?;
            let id = array.get_resource_id_classified(0, -1)?;
            let visibility = array.get_int(1, -1)?;
            array.recycle_classified()?;
            let parameters = match group.generate_layout_params(parser) {
                Ok(parameters) => parameters,
                Err(error) if native_throwable_sdk::borrowed_readout(&error)
                    .map_or(false, |readout| readout.operations.runtime_exception) =>
                    group.generate_layout_params(&mut child_parser)?,
                Err(error) => return Err(error),
            };
            child.allocation.inherited_view().set_layout_params(Some(parameters.clone()))?;
            inflate_children(inflater, &mut child_parser, event.depth, child.parent(),
                &child.context, layout, true, ids)?;
            if id != -1 { child.allocation.inherited_view().set_id(id); }
            if let 0..=2 = visibility {
                child.allocation.inherited_view().set_visibility([0, 4, 8][visibility as usize])?;
            }
            group.add_view_in_source(Some(child.allocation.clone()), -1, parameters,
                child.factory_return.as_ref(), parent.source)?;
            Ok(())
            })();
            result?;
        }
        Ok(())
    })();
    child_parser.close();
    result?;
    // Consume only the original include element on its original outer cursor.
    loop {
        let event = next(parser)?;
        if event.event_type == 1 || (event.event_type == 3 && event.depth <= depth) { break; }
    }
    Ok(())
}

fn resource_failure(mut error: native_resources_read_abi::ResourceReadError) -> CallbackFailure {
    match error.original.take() {
        Some(original) => native_binder_failure_sdk::status_to_callback_failure(
            binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original)),
        None => CallbackFailure::new(error),
    }
}
unsafe fn wrap_inflate_catch(context: &Arc<dyn ViewContext>, parser: &XmlResourceParser,
    original: CallbackFailure) -> CallbackFailure {
    use native_throwable_sdk::{borrowed_readout, CatchMembership};
    // A known owner readout, not the Result type or a class-name string, establishes
    // the original catch. Unclassified Native errors and java.lang.Error escape.
    if !native_throwable_sdk::is_exception(&original) { return original; }
    let Some(readout) = borrowed_readout(&original) else { return original; };
    let Some(root) = (unsafe { readout.root() }) else { return original; };
    let Some(description) = (unsafe { root.description.as_ref() }) else { return original; };
    let membership = description.catch_membership();
    let message = if membership == Some(CatchMembership::XmlPullParser) {
        // XmlPullParserException's nullable getMessage is the entire message.
        description.message().map(<[u16]>::to_vec)
    } else {
        // The generic catch evaluates parser position and virtual Resources only
        // after the failure, at getParserStateDescription's original points.
        let position = match parser_state_description(context, parser) {
            Ok(position) => position,
            Err(failure) => return failure,
        };
        let mut output = position.unwrap_or_else(|| "null".to_utf16_vec());
        output.extend(": ".encode_utf16());
        match description.message() {
            Some(message) => output.extend_from_slice(message),
            None => output.extend("null".encode_utf16()),
        }
        Some(output)
    };
    inflate_exception_cause(message.as_deref(), &original)
}

fn caught_exception(original: &CallbackFailure) -> bool {
    // Reuse the actual producer's Exception facts. A declared base Throwable
    // (Other), Error, ThreadDeath or opaque Native failure is not Exception.
    native_throwable_sdk::is_exception(original)
}

unsafe fn wrap_tag_catch(context: &Arc<dyn ViewContext>, parser: &XmlResourceParser,
    name: Option<&[u16]>, original: CallbackFailure) -> CallbackFailure {
    if native_throwable_sdk::catch_membership(&original)
        == Some(native_throwable_sdk::CatchMembership::InflateException) || !caught_exception(&original) {
        return original;
    }
    wrap_class_failure(context, parser, name.unwrap_or(&[110, 117, 108, 108]), original)
}

unsafe fn wrap_constructor_catch(context: &Arc<dyn ViewContext>, parser: &XmlResourceParser,
    name: &[u16], original: CallbackFailure) -> CallbackFailure {
    if !caught_exception(&original) { return original; }
    // Concrete class resolution is the original constructor receiver, not a new
    // Java reflection/class-loader mechanism. The actual built-in class is known.
    let scalar_name = String::from_utf16(name).ok();
    let class = match scalar_name.as_deref().unwrap_or("") {
        "FrameLayout" => "android.widget.FrameLayout",
        "LinearLayout" => "android.widget.LinearLayout",
        "ActionMenuView" => "android.widget.ActionMenuView",
        "RelativeLayout" => "android.widget.RelativeLayout",
        "TextView" => "android.widget.TextView",
        "Chronometer" => "android.widget.Chronometer",
        "Button" => "android.widget.Button",
        "Switch" => "android.widget.Switch",
        "RadioButton" => "android.widget.RadioButton",
        "CheckBox" => "android.widget.CheckBox",
        "CheckedTextView" => "android.widget.CheckedTextView",
        "EditText" => "android.widget.EditText",
        "ImageView" => "android.widget.ImageView",
        "ImageButton" => "android.widget.ImageButton",
        "ProgressBar" => "android.widget.ProgressBar",
        "View" => "android.view.View",
        "ViewStub" => "android.view.ViewStub",
        "Space" => "android.widget.Space",
        "Toolbar" => "android.widget.Toolbar",
        "ScrollView" => "android.widget.ScrollView",
        "ListView" => "android.widget.ListView",
        "Spinner" => "android.widget.Spinner",
        _ => return wrap_class_failure(context, parser, name, original),
    };
    wrap_class_failure(context, parser, &class.to_utf16_vec(), original)
}

unsafe fn wrap_class_failure(context: &Arc<dyn ViewContext>, parser: &XmlResourceParser,
    name: &[u16], original: CallbackFailure) -> CallbackFailure {
    let position = match parser_state_description(context, parser) {
        Ok(position) => position,
        Err(failure) => return failure,
    };
    let mut message = position.unwrap_or_else(|| "null".to_utf16_vec());
    message.extend(": Error inflating class ".encode_utf16());
    message.extend_from_slice(name);
    inflate_exception_cause(Some(&message), &original)
}

unsafe fn parser_state_description(context: &Arc<dyn ViewContext>, parser: &XmlResourceParser)
    -> Result<Option<Vec<u16>>, CallbackFailure> {
    use native_system_resources_client::Resources;
    let source = Resources::attribute_set_source_res_id(Some(parser));
    // Xml.asAttributeSet returns this actual XmlBlock.Parser's own facet. The
    // same owner handle observes close/next and escapes independently if retained.
    let attributes = crate::native_xml::as_attribute_set(Some(crate::native_system_resources::xml_attribute_set(parser)?));
    let position = attributes.attributes().position_description()?.map(|text| text.as_ref().clone());
    if source == 0 { return Ok(position); }
    let mut output = position.unwrap_or_else(|| "null".to_utf16_vec());
    output.extend(" in ".encode_utf16());
    let resources = context.view_resources()?;
    let name = resources.ok_or_else(native_throwable_sdk::null_pointer_failure)?
        .resource_name(source).map_err(resource_failure)?;
    output.extend(name.encode_utf16());
    Ok(Some(output))
}

fn inflate_exception_cause(message: Option<&[u16]>, original: &CallbackFailure) -> CallbackFailure {
    use native_throwable_print_abi::{caused, BorrowedException, LocalExceptionReadout};
    let Some(cause) = native_throwable_sdk::retained_cause(original) else {
        // This remains a missing producer readout, never a fabricated Throwable.
        return original.clone();
    };
    extern "C" { fn native_stack_trace_capture() -> *mut std::ffi::c_void; }
    let description = native_throwable_text_abi::Description::utf16("android.view.InflateException", message)
        .with_catch_membership(native_throwable_text_abi::CatchMembership::InflateException)
        .with_parcel_exception_code(0);
    let operations = LocalExceptionReadout { print_no_args: None,
        describe: Some(caused::native_throwable_caused_describe_utf8),
        print_stack: Some(caused::native_throwable_caused_print), leaf_view: None,
        root_view: Some(caused::native_throwable_caused_root_view),
        get_cause: Some(caused::native_throwable_caused_get_cause), runtime_exception: true,
        java_error: false, thread_death: false, unknown_host: false, dead_system: false,
    };
    unsafe {
        let payload = caused::native_throwable_caused_create(description,
            native_stack_trace_capture(), cause);
        let readout = BorrowedException { context: payload, operations };
        let failure = CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
            error: native_thread_abi::Failure { payload,
                destroy: Some(caused::native_throwable_caused_release), describe: operations.describe },
            print_stack: operations.print_stack, thread_death: false, readout,
        });
        // Fresh shared constructor, with its owning failure retained throughout.
        // UnsupportedReadout does not silently turn an unavailable trace into [].
        match native_throwable_print_abi::leaf::set_empty_stack_trace(readout) {
            Ok(()) => failure,
            Err(code) => CallbackFailure::new(EmptyStackReadout { code: code as u32, original: failure }),
        }
    }
}

#[derive(Debug)]
struct EmptyStackReadout {
    code: u32,
    original: CallbackFailure,
}
impl std::fmt::Display for EmptyStackReadout {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "original InflateException empty-stack readout unavailable: {}", self.code)
    }
}
impl std::error::Error for EmptyStackReadout {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> { Some(&self.original) }
}
fn inflate_exception(message: &str) -> CallbackFailure {
    inflate_exception_units(Some(&message.to_utf16_vec()))
}
fn inflate_exception_units(message: Option<&[u16]>) -> CallbackFailure {
    use native_throwable_print_abi::{leaf, BorrowedException, LocalExceptionReadout};
    use native_throwable_sdk::{ConstructorResult, ThrowableReference};
    extern "C" { fn native_stack_trace_capture() -> *mut std::ffi::c_void; }
    let trace = unsafe { native_stack_trace_capture() };
    let description = native_throwable_text_abi::Description::utf16("android.view.InflateException", message)
        .with_catch_membership(native_throwable_text_abi::CatchMembership::InflateException)
        .with_parcel_exception_code(0);
    let data = unsafe { leaf::native_throwable_leaf_create(description, trace) };
    unsafe { native_throwable_sdk::constructor_failure(ConstructorResult {
        reference: ThrowableReference { data,
            retain: leaf::native_throwable_leaf_retain, release: leaf::native_throwable_leaf_release,
            readout: BorrowedException { context: data, operations: LocalExceptionReadout { print_no_args: None,
                describe: None, print_stack: Some(leaf::native_throwable_leaf_print),
                leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None, get_cause: None,
                runtime_exception: true, java_error: false, thread_death: false,
                unknown_host: false, dead_system: false,
            } },
        }, failure: std::ptr::null_mut(),
    }) }
}
fn unpaired(part: &'static str) -> CallbackFailure { CallbackFailure::new(Unpaired(part)) }
#[derive(Debug)]
struct Unpaired(&'static str);
impl std::fmt::Display for Unpaired {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "original LayoutInflater receiver is unpaired: {}", self.0)
    }
}
impl std::error::Error for Unpaired {}
