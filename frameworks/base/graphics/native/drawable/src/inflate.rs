// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use super::model::{
    ColorState, ColorStateList, DrawableConstantState, DrawableKind, GradientState, GradientType,
    Insets, ShapeType, WrapperKind,
};
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
use super::model::{
    AnimatorValue, ContainerItem, ImageState, LayerItem, VectorAnimatorTrack, VectorNode, VectorState,
};
#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
use super::render::inspect_image;
use super::DrawableError;
use native_framework_resources::{
    CompiledResourceXml, CompiledXmlAttribute, CompiledXmlEventKind, ResourceAssets,
    StyledResourceValue, SystemContextThemeGeneration,
};
use std::collections::BTreeMap;
use std::sync::Arc;

mod animated_vector;
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
mod adaptive;
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
pub(crate) mod bitmap;
mod animation_scale_list;
mod container;
pub(crate) mod gradient;
pub(crate) mod layer;
pub(crate) mod ripple;
pub(crate) mod vector;
pub(crate) mod wrappers;

const TYPE_NULL: u8 = 0;
const TYPE_REFERENCE: u8 = 1;
const TYPE_STRING: u8 = 3;
#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
const TYPE_FLOAT: u8 = 4;
#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
const TYPE_DIMENSION: u8 = 5;
const TYPE_FRACTION: u8 = 6;
const TYPE_INT_DEC: u8 = 16;
#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
const TYPE_INT_BOOLEAN: u8 = 18;
const TYPE_FIRST_COLOR: u8 = 28;
const TYPE_LAST_COLOR: u8 = 31;

#[derive(Clone, Debug)]
struct Value {
    source: Option<StyledResourceValue>,
    data_type: u8,
    data: u32,
    // Retain the original header snapshot even when the legacy parser is not selected.
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    resource_id: u32,
    changing_configurations: u32,
    string: Option<String>,
}

impl Value {
    fn from_styled(value: &StyledResourceValue) -> Self {
        Self {
            source: Some(value.clone()),
            data_type: value.data_type(),
            data: value.data(),
            resource_id: value.resource_id(),
            changing_configurations: value.changing_configurations(),
            string: value.string_value().map(str::to_owned),
        }
    }

    fn from_raw(value: &CompiledXmlAttribute) -> Self {
        Self {
            source: None,
            data_type: value.data_type,
            data: value.data,
            resource_id: if value.data_type == TYPE_REFERENCE {
                value.data
            } else {
                0
            },
            changing_configurations: 0,
            string: value.string_value.clone(),
        }
    }

    #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
    fn bool(&self, default: bool) -> bool {
        match self.data_type {
            TYPE_INT_BOOLEAN | TYPE_INT_DEC..=TYPE_LAST_COLOR => self.data != 0,
            _ => self
                .string
                .as_deref()
                .map_or(default, |value| value == "true"),
        }
    }

    #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
    fn int(&self, default: i32) -> i32 {
        match self.data_type {
            TYPE_INT_DEC..=TYPE_LAST_COLOR => self.data as i32,
            _ => self
                .string
                .as_deref()
                .and_then(|value| value.parse().ok())
                .unwrap_or(default),
        }
    }

    #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
    fn float(&self, default: f32, density: f32) -> f32 {
        match self.data_type {
            TYPE_FLOAT => f32::from_bits(self.data),
            TYPE_DIMENSION => {
                complex_to_float(self.data) * dimension_unit_scale(self.data, density)
            }
            TYPE_FRACTION => complex_to_float(self.data),
            TYPE_INT_DEC..=TYPE_LAST_COLOR => self.data as i32 as f32,
            _ => self
                .string
                .as_deref()
                .and_then(parse_float)
                .unwrap_or(default),
        }
    }

    #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
    fn dimension(&self, default: i32, density: f32) -> i32 {
        self.float(default as f32, density).round() as i32
    }

    #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
    fn reference(&self) -> Option<u32> {
        (self.resource_id != 0)
            .then_some(self.resource_id)
            .or_else(|| (self.data_type == TYPE_REFERENCE && self.data != 0).then_some(self.data))
    }
}

#[derive(Clone, Debug)]
pub(crate) struct XmlNode {
    name: String,
    line: u32,
    themed_row: bool,
    // Keep header construction and its allocation prefix identical for live consumers.
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    attrs: BTreeMap<String, Value>,
    styled: BTreeMap<u32, Value>,
    raw_attrs: Vec<CompiledXmlAttribute>,
    // The live cursor does not build the legacy recursive child tree.
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    children: Vec<XmlNode>,
}

impl XmlNode {
    #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
    fn attr(&self, name: &str) -> Option<&Value> {
        self.attrs.get(name)
    }

    #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
    fn bool(&self, name: &str, default: bool) -> bool {
        self.attr(name).map_or(default, |value| value.bool(default))
    }

    #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
    fn int(&self, name: &str, default: i32) -> i32 {
        self.attr(name).map_or(default, |value| value.int(default))
    }

    #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
    fn float(&self, name: &str, default: f32, density: f32) -> f32 {
        self.attr(name)
            .map_or(default, |value| value.float(default, density))
    }

    #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
    fn dimension(&self, name: &str, default: i32, density: f32) -> i32 {
        self.attr(name)
            .map_or(default, |value| value.dimension(default, density))
    }

    #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
    fn string(&self, name: &str) -> Option<&str> {
        self.attr(name).and_then(|value| value.string.as_deref())
    }

    #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
    fn reference(&self, name: &str) -> Option<u32> {
        self.attr(name).and_then(Value::reference)
    }

    fn error(&self, message: &str) -> DrawableError {
        DrawableError::Inflate(format!("line {} <{}>: {message}", self.line, self.name))
    }
}

#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
pub(crate) fn inflate_resource(
    resources: &ResourceAssets,
    theme: Option<&SystemContextThemeGeneration>,
    resource_id: u32,
    density_override: i32,
    stack: &mut Vec<u32>,
) -> Result<DrawableConstantState, DrawableError> {
    let resolved = resources.resolve_resource(resource_id, density_override as u16, true)?;
    inflate_resolved(resources, theme, resolved, density_override, stack)
}

#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
fn inflate_resolved(
    resources: &ResourceAssets,
    theme: Option<&SystemContextThemeGeneration>,
    resolved: native_framework_resources::ResolvedResourceValue,
    density_override: i32,
    stack: &mut Vec<u32>,
) -> Result<DrawableConstantState, DrawableError> {
    let resource_id = resolved.requested_resource_id();
    let configurations =
        native_activity_info_config::from_native(resolved.changing_configurations());
    if (TYPE_FIRST_COLOR..=TYPE_LAST_COLOR).contains(&resolved.data_type()) {
        return Ok(DrawableConstantState {
            kind: DrawableKind::Color(Arc::new(std::sync::Mutex::new(ColorState::new(
                resolved.data(),
            )))),
            intrinsic_width: -1,
            intrinsic_height: -1,
            // Inline ColorDrawable's ColorState does not absorb ResourcesImpl value flags.
            changing_configurations: 0,
            density: resolved.density(),
            auto_mirrored: false,
            initial_visible: true,
            tint: None,
            tint_mode: 5,
            base_alpha: 1.0,
        });
    }
    if resolved.data_type() != TYPE_STRING {
        return Err(DrawableError::NotFound(format!(
            "resource #0x{resource_id:08x} is neither a color nor a drawable asset"
        )));
    }
    let path = resolved.string_value().ok_or_else(|| {
        DrawableError::NotFound(format!("resource #0x{resource_id:08x} has no asset path"))
    })?;
    if stack.contains(&resource_id) {
        return Err(DrawableError::NotFound(format!(
            "recursive drawable reference at #0x{resource_id:08x}"
        )));
    }
    stack.push(resource_id);
    let result = (|| {
        if path.ends_with(".xml") {
            let mut xml = resolved.open_compiled_xml()?;
            let node = parse_document(&mut xml, theme)?;
            let mut constant = compile_node(resources, theme, &node, density_override, stack)?;
            constant.changing_configurations |= configurations;
            constant.density = resolved.density();
            Ok(constant)
        } else {
            let bytes = resolved.read_asset()?;
            image_constant(bytes, resolved.density(), resources, None).map(|mut constant| {
                constant.changing_configurations |= configurations;
                constant
            })
        }
    })();
    stack.pop();
    result
}

#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
fn parse_document(
    xml: &mut CompiledResourceXml,
    theme: Option<&SystemContextThemeGeneration>,
) -> Result<XmlNode, DrawableError> {
    loop {
        let event = xml.next_event()?;
        match event.kind {
            CompiledXmlEventKind::StartTag => {
                return parse_node(xml, theme, event.name, event.line_number)
            }
            CompiledXmlEventKind::EndDocument => {
                return Err(DrawableError::Inflate(
                    "drawable XML has no start tag".to_owned(),
                ))
            }
            _ => {}
        }
    }
}

fn parse_node_header(
    xml: &mut CompiledResourceXml,
    theme: Option<&SystemContextThemeGeneration>,
    name: Option<String>,
    line: u32,
) -> Result<XmlNode, DrawableError> {
    parse_node_header_with_styleable(xml, theme, name, line, None)
}

fn parse_node_header_with_styleable(
    xml: &mut CompiledResourceXml,
    theme: Option<&SystemContextThemeGeneration>,
    name: Option<String>,
    line: u32,
    styleable: Option<&[&str]>,
) -> Result<XmlNode, DrawableError> {
    let name = name
        .ok_or_else(|| DrawableError::Inflate("compiled XML start tag has no name".to_owned()))?;
    let raw_attrs = xml.attributes()?;
    let mut requested = styleable
        .unwrap_or_else(|| attribute_names_for_tag(&name))
        .iter()
        .filter_map(|name| framework_attribute_id(name))
        .collect::<Vec<_>>();
    if styleable.is_none() {
        requested.extend(
            raw_attrs
                .iter()
                .map(|attribute| attribute.name_resource_id)
                .filter(|id| *id != 0),
        );
    }
    requested.sort_unstable();
    requested.dedup();
    let styled = match theme {
        Some(theme) => xml.styled_attributes(theme, &requested, 0, 0)?,
        None => xml.unthemed_attributes(&requested)?,
    };
    let mut attrs = BTreeMap::new();
    for value in &styled {
        if value.data_type() == TYPE_NULL {
            continue;
        }
        if let Some(name) = framework_attribute_name(value.attribute_id()).or_else(|| {
            raw_attrs
                .iter()
                .find(|raw| raw.name_resource_id == value.attribute_id())
                .map(|raw| raw.name.as_str())
        }) {
            attrs.insert(name.to_owned(), Value::from_styled(value));
        }
    }
    for raw in &raw_attrs {
        attrs
            .entry(raw.name.clone())
            .or_insert_with(|| Value::from_raw(raw));
    }
    Ok(XmlNode {
        name,
        line,
        themed_row: false,
        attrs,
        styled: styled
            .iter()
            .map(|value| (value.attribute_id(), Value::from_styled(value)))
            .collect(),
        raw_attrs,
        children: Vec::new(),
    })
}

#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
fn parse_node(
    xml: &mut CompiledResourceXml,
    theme: Option<&SystemContextThemeGeneration>,
    name: Option<String>,
    line: u32,
) -> Result<XmlNode, DrawableError> {
    let mut node = parse_node_header(xml, theme, name, line)?;
    loop {
        let event = xml.next_event()?;
        match event.kind {
            CompiledXmlEventKind::StartTag => {
                node.children
                    .push(parse_node(xml, theme, event.name, event.line_number)?);
            }
            CompiledXmlEventKind::EndTag => break,
            CompiledXmlEventKind::EndDocument => {
                return Err(node.error("drawable tag is not closed"))
            }
            _ => {}
        }
    }
    Ok(node)
}

pub(crate) fn inflate_live_resource(
    authority: &Arc<super::DrawableResourceAuthority>,
    resource_id: u32,
    density_override: i32,
    stack: &mut Vec<u32>,
    uptime: u64,
) -> Result<Option<super::DrawableInstance>, DrawableError> {
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    if let Some(resources)=&authority.color_resources{
        let handle=resources.load_drawable_resource(resource_id,density_override,uptime)?;
        return Ok(handle.map(super::owner_abi::into_instance));
    }
    let resolved = authority
        .resources
        .resolve_resource(resource_id, density_override as u16, true)?;
    inflate_live_resolved(authority, resolved, density_override, stack, uptime)
}

fn inflate_live_resolved(
    authority: &Arc<super::DrawableResourceAuthority>,
    resolved: native_framework_resources::ResolvedResourceValue,
    density_override: i32,
    stack: &mut Vec<u32>,
    uptime: u64,
) -> Result<Option<super::DrawableInstance>, DrawableError> {
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    {
        let _ = stack;
        if let Some(resources) = &authority.color_resources {
            let handle = resources.load_drawable(&resolved, density_override, uptime)?;
            return Ok(handle.map(super::owner_abi::into_instance));
        }
        let handle = load_system_drawable(&resolved, density_override as u16, uptime)?;
        Ok(handle.map(super::owner_abi::into_instance))
    }
    #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
    {
        let configurations =
            native_activity_info_config::from_native(resolved.changing_configurations());
        let mut instance =
            inflate_uncached_resolved(authority, resolved, density_override, stack, uptime)?;
        instance.set_changing_configurations(configurations);
        Ok(Some(instance))
    }
}

#[cfg(any(feature = "owner_abi", native_framework_libcore))]
fn load_system_drawable(value: &native_framework_resources::ResolvedResourceValue,
    density: u16, uptime: u64) -> Result<Option<super::DrawableInstanceHandle>, DrawableError> {
    #[cfg(native_framework_libcore)]
    return Ok(value.load_drawable(density, uptime)?);
    #[cfg(not(native_framework_libcore))]
    {
        // SAFETY: This standalone reader adopts the unique instance from its source.
        let handle = unsafe { value.load_drawable_handle(density, uptime)? };
        Ok(handle.map(|value| unsafe { super::owner_abi::adopt_resource_result(value) }))
    }
}

fn load_system_color(value: &native_framework_resources::ResolvedResourceValue)
    -> Result<ColorStateList, native_framework_resources::PackageResourcesError> {
    #[cfg(native_framework_libcore)]
    return value.load_color();
    #[cfg(not(native_framework_libcore))]
    // SAFETY: This standalone reader adopts the exact ColorStateList held by its source.
    Ok(unsafe { ColorStateList::from_native_handle(value.load_color_handle()?) })
}

// ResourcesImpl calls this only after its cache lookup. Nested loads return through the
// ordinary entry above to the same ResourcesImpl; its lookup stack spans these C calls.
pub(crate) fn inflate_uncached_resolved(
    authority: &Arc<super::DrawableResourceAuthority>,
    resolved: native_framework_resources::ResolvedResourceValue,
    density_override: i32,
    stack: &mut Vec<u32>,
    uptime: u64,
) -> Result<super::DrawableInstance, DrawableError> {
    let id = resolved.requested_resource_id();
    let is_xml = resolved.data_type() == TYPE_STRING
        && resolved
            .string_value()
            .map_or(false, |path| path.ends_with(".xml"));
    let mut instance = if is_xml {
        if stack.contains(&id) {
            return Err(DrawableError::NotFound(format!(
                "recursive drawable reference at #0x{id:08x}"
            )));
        }
        stack.push(id);
        let result = (|| {
            let mut xml = resolved.open_compiled_xml()?;
            loop {
                let event = xml.next_event()?;
                match event.kind {
                    CompiledXmlEventKind::StartTag => {
                        return inflate_live_current_tag(
                            authority,
                            &mut xml,
                            event.name,
                            event.line_number,
                            density_override,
                            stack,
                            uptime,
                        )
                    }
                    CompiledXmlEventKind::EndDocument => {
                        return Err(super::parser_exception("No start tag found".to_owned()))
                    }
                    _ => {}
                }
            }
        })();
        stack.pop();
        result?
    } else if (TYPE_FIRST_COLOR..=TYPE_LAST_COLOR).contains(&resolved.data_type()) {
        let mut constant = simple_constant(
            DrawableKind::Color(Arc::new(std::sync::Mutex::new(ColorState::new(
                resolved.data(),
            )))),
            -1,
            -1,
        );
        constant.density = resolved.density();
        super::DrawableInstance::from_constant_state(Arc::new(constant), authority.clone(), uptime)?
    } else {
        #[cfg(any(feature = "owner_abi", native_framework_libcore))]
        {
            return Err(DrawableError::NotFound(format!(
                "original ImageDecoder drawable path is not attached for resource #0x{id:08x}"
            )));
        }
        #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
        {
            let constant = inflate_resolved(
                &authority.resources,
                authority.theme.as_ref(),
                resolved,
                density_override,
                stack,
            )?;
            super::DrawableInstance::from_constant_state(
                Arc::new(constant),
                Arc::clone(authority),
                uptime,
            )?
        }
    };
    instance.source_density_override = density_override;
    Ok(instance)
}

fn inflate_live_child(
    authority: &Arc<super::DrawableResourceAuthority>,
    xml: &mut CompiledResourceXml,
    name: Option<String>,
    line: u32,
    density: i32,
    stack: &mut Vec<u32>,
    uptime: u64,
) -> Result<Arc<std::sync::Mutex<super::DrawableInstance>>, DrawableError> {
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    {
        let declared = if name.as_deref() == Some("drawable") {
            xml.attributes()?.into_iter()
                .find(|attribute| attribute.name == "class"
                    && attribute.namespace_uri.as_deref().is_none_or(str::is_empty))
                .map(|attribute| attribute.xml_value()).transpose()?.flatten()
        } else {
            name.as_ref().filter(|name| name.contains('.')
                && name.as_str() != "com.android.internal.graphics.drawable.AnimationScaleListDrawable").cloned()
        };
        if let Some(class) = declared {
            let units: Vec<_> = class.encode_utf16().collect();
            let original = match &authority.color_resources {
                Some(loader) => loader.declared_drawable(&units)?,
                None => None,
            }.ok_or_else(|| missing_drawable_class(&class, &units))?;
            let original = unsafe { super::sdk::original_for_declared_xml(original) }?;
            original.lock().unwrap().source_density_override = density;
            // Keep the same declaration and parser cursor through its inflate override.
            unsafe { super::owner_abi::borrow_instance(Arc::as_ptr(&original).cast()) }.inflate_declared()?;
            return Ok(original);
        }
    }
    inflate_live_current_tag(authority, xml, name, line, density, stack, uptime)
        .map(super::model::share_instance)
}

#[cfg(any(feature = "owner_abi", native_framework_libcore))]
fn missing_drawable_class(class: &str, _units: &[u16]) -> DrawableError {
    let message = format!("Class not found {class}");
    #[cfg(native_framework_libcore)]
    {
        let thrown = unsafe {
            native_throwable_sdk::constructor_failure(
                crate::native_throwable_sdk_owner::class_not_found_exception(_units),
            )
        };
        let Some(cause) = native_throwable_sdk::retained_cause(&thrown) else {
            return DrawableError::Original(thrown);
        };
        let message: Vec<_> = message.encode_utf16().collect();
        let inflated = unsafe {
            native_throwable_sdk::constructor_failure(
                crate::native_throwable_sdk_owner::runtime_declared_message_cause(
                    "android.view.InflateException", Some(&message), cause,
                ),
            )
        };
        DrawableError::Original(inflated)
    }
    #[cfg(not(native_framework_libcore))]
    super::parser_exception(message)
}

fn inflate_live_current_tag(
    authority: &Arc<super::DrawableResourceAuthority>,
    xml: &mut CompiledResourceXml,
    name: Option<String>,
    line: u32,
    density_override: i32,
    stack: &mut Vec<u32>,
    uptime: u64,
) -> Result<super::DrawableInstance, DrawableError> {
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    if matches!(name.as_deref(), Some("bitmap" | "nine-patch")){
        return bitmap::inflate(authority,xml,name,line,density_override,uptime);
    }
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    if name.as_deref()==Some("adaptive-icon"){
        return adaptive::inflate(authority,xml,name,line,density_override,stack,uptime);
    }
    let theme = authority.theme.as_ref();
    if name.as_deref() == Some("com.android.internal.graphics.drawable.AnimationScaleListDrawable")
    {
        return animation_scale_list::inflate(
            authority,
            xml,
            name,
            line,
            density_override,
            stack,
            uptime,
        );
    }
    if name.as_deref() == Some("animated-vector") {
        return animated_vector::inflate(authority, xml, name, line, stack, uptime);
    }
    if name.as_deref() == Some("vector") {
        let mut instance = super::DrawableInstance::uninflated_wrapper(
            Arc::new(simple_constant(
                DrawableKind::NativeVector(Arc::new(std::sync::Mutex::new(None))),
                -1,
                -1,
            )),
            authority.clone(),
            uptime,
        )?;
        if let DrawableKind::NativeVector(state) = &instance.constant.kind {
            let mut tree = state.lock().unwrap().take().unwrap();
            let result = vector::inflate_root(authority, &mut tree, xml, name, line);
            *state.lock().unwrap() = Some(tree);
            result?;
        }
        instance.source_density_override = density_override;
        instance.vector_update_local(Some(authority.resources.density_dpi()), true)?;
        return Ok(instance);
    }
    if matches!(name.as_deref(), Some("selector" | "animated-selector")) {
        return container::inflate(authority, xml, name, line, density_override, stack, uptime);
    }
    if name.as_deref() == Some("shape") {
        return gradient::inflate(authority, xml, name, line, density_override, uptime);
    }
    if name.as_deref() == Some("layer-list")
        || (cfg!(any(feature = "owner_abi", native_framework_libcore)) && name.as_deref() == Some("transition"))
    {
        return layer::inflate(authority, xml, name, line, density_override, stack, uptime);
    }
    if name.as_deref() == Some("ripple") {
        return ripple::inflate(authority, xml, name, line, density_override, stack, uptime);
    }
    if name.as_deref() == Some("color") {
        // DrawableInflater invokes the no-arg constructor (including Paint) before inflate.
        let state = Arc::new(std::sync::Mutex::new(ColorState::new(0)));
        let mut instance = super::DrawableInstance::from_constant_state(
            Arc::new(simple_constant(
                DrawableKind::Color(Arc::clone(&state)),
                -1,
                -1,
            )),
            Arc::clone(authority),
            uptime,
        )?;
        instance.source_density_override = density_override;
        let node = parse_node_header(xml, theme, name, line)?;
        use native_framework_resources::typed_array::{self, AttributeValue};
        let selected = |name: &str| {
            framework_attribute_id(name)
                .and_then(|id| node.styled.get(&id))
                .map_or_else(AttributeValue::default, |value| AttributeValue {
                    data_type: u32::from(value.data_type),
                    data: value.data,
                    native_configurations: value.changing_configurations,
                })
        };
        instance.visible = typed_array::get_boolean(selected("visible"), true)?;
        let mut values = [selected("color")];
        let configurations = typed_array::changing_configurations(&values);
        let theme_attrs = typed_array::extract_theme_attrs(&mut values).map(Arc::from);
        {
            let mut state = state.lock().unwrap_or_else(|p| p.into_inner());
            state.changing_configurations |= configurations;
            state.theme_attrs = theme_attrs;
        }
        let color = typed_array::get_color(values[0], 0, || {
            if theme.is_some() {
                return Err(native_framework_resources::PackageResourcesError::Bridge(
                    "themed ResourcesImpl complex-color loader is not attached".to_owned(),
                ));
            }
            let value = framework_attribute_id("color")
                .and_then(|id| node.styled.get(&id))
                .and_then(|value| value.source.as_ref())
                .ok_or_else(|| {
                    native_framework_resources::PackageResourcesError::Bridge(
                        "ColorDrawable color has no originating TypedArray value".to_owned(),
                    )
                })?;
            if let Some(resources) = &authority.color_resources {
                let color = resources.load_color(&value.as_resolved_value())?;
                return Ok(color.default_color());
            }
            let color = load_system_color(&value.as_resolved_value())?;
            Ok(color.default_color())
        })?;
        {
            let mut state = state.lock().unwrap_or_else(|p| p.into_inner());
            state.base_color = color;
            state.use_color = color;
        }
        // ColorDrawable.inflate does not consume child/end tags. Its caller owns the cursor.
        return Ok(instance);
    }
    let tag = match name.as_deref() {
        Some("inset") => Some(WrapperTag::Inset),
        Some("scale") => Some(WrapperTag::Scale),
        _ => None,
    };
    if let Some(tag) = tag {
        let node = parse_node_header(xml, theme, name, line)?;
        wrappers::inflate(authority, &node, density_override, stack, tag, xml, uptime)
    } else {
        #[cfg(any(feature = "owner_abi", native_framework_libcore))]
        {
            Err(DrawableError::Inflate(format!(
                "original streaming Drawable owner is not attached for tag {}",
                name.as_deref().unwrap_or("(missing)")
            )))
        }
        #[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
        {
            // Remaining owners retain their pre-existing parser until their actual instance and
            // factory migrations. Wrapper factories never accept metadata-only container success.
            let node = parse_node(xml, theme, name, line)?;
            let constant = compile_node(&authority.resources, theme, &node, density_override, stack)?;
            let mut instance = super::DrawableInstance::from_constant_state(
                Arc::new(constant),
                Arc::clone(authority),
                uptime,
            )?;
            instance.source_density_override = density_override;
            Ok(instance)
        }
    }
}

#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
fn compile_node(
    resources: &ResourceAssets,
    theme: Option<&SystemContextThemeGeneration>,
    node: &XmlNode,
    density_override: i32,
    stack: &mut Vec<u32>,
) -> Result<DrawableConstantState, DrawableError> {
    let density = resources.density_dpi().max(1) as f32 / 160.0;
    let mut constant = match node.name.as_str() {
        "color" => color_drawable(resources, theme, node, density_override, stack)?,
        "bitmap" => image_from_xml(
            resources,
            theme,
            node,
            density_override,
            stack,
            ImageTag::Bitmap,
        )?,
        "nine-patch" => image_from_xml(
            resources,
            theme,
            node,
            density_override,
            stack,
            ImageTag::NinePatch,
        )?,
        "animated-image" => image_from_xml(
            resources,
            theme,
            node,
            density_override,
            stack,
            ImageTag::Animated,
        )?,
        "selector" => return Err(node.error("selector requires its live streaming owner")),
        "animated-selector" => {
            return Err(node.error("animated-selector requires its live streaming owner"))
        }
        "level-list" => level_list(resources, theme, node, density_override, stack)?,
        "layer-list" => {
            return Err(node.error("LayerDrawable requires the original streaming constructor"))
        }
        "transition" => layer_list(resources, theme, node, density_override, stack, true)?,
        "animation-list" => animation_list(resources, theme, node, density_override, stack)?,
        "inset" => wrapper(
            resources,
            theme,
            node,
            density_override,
            stack,
            WrapperTag::Inset,
        )?,
        "clip" => wrapper(
            resources,
            theme,
            node,
            density_override,
            stack,
            WrapperTag::Clip,
        )?,
        "scale" => wrapper(
            resources,
            theme,
            node,
            density_override,
            stack,
            WrapperTag::Scale,
        )?,
        "rotate" => wrapper(
            resources,
            theme,
            node,
            density_override,
            stack,
            WrapperTag::Rotate,
        )?,
        "animated-rotate" => wrapper(
            resources,
            theme,
            node,
            density_override,
            stack,
            WrapperTag::AnimatedRotate,
        )?,
        "shape" => {
            return Err(node.error("GradientDrawable requires the original streaming constructor"))
        }
        "vector" => vector(resources, theme, node, density_override, stack, density)?,
        "animated-vector" => animated_vector(resources, theme, node, density_override, stack)?,
        "ripple" => {
            return Err(node.error("RippleDrawable requires the original streaming constructor"))
        }
        "adaptive-icon" => adaptive_icon(resources, theme, node, density_override, stack)?,
        "drawable" => {
            return Err(
                node.error("custom Java drawable classes are unavailable in Native-only product")
            )
        }
        tag => return Err(node.error(&format!("unknown platform drawable tag {tag}"))),
    };
    // Wrappers only read their own styleables. Drawable.inflate reads visibility, not generic
    // tint/autoMirror, and the original wrapper owns child configuration propagation.
    if matches!(constant.kind, DrawableKind::Wrapper { .. }) {
        return Ok(constant);
    }
    constant.auto_mirrored |= node.bool("autoMirrored", false);
    constant.initial_visible = node.bool("visible", true);
    constant.tint = color_value(resources, theme, node.attr("tint"), density_override, stack)?;
    constant.tint_mode = node.int("tintMode", 5);
    if matches!(node.name.as_str(), "bitmap" | "nine-patch") {
        constant.base_alpha = node.float("alpha", 1.0, density).clamp(0.0, 1.0);
    }
    constant.changing_configurations |= node
        .attrs
        .values()
        .map(|value| native_activity_info_config::from_native(value.changing_configurations))
        .fold(0, |left, right| left | right);
    Ok(constant)
}

#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
fn color_drawable(
    _resources: &ResourceAssets,
    _theme: Option<&SystemContextThemeGeneration>,
    node: &XmlNode,
    _density_override: i32,
    _stack: &mut [u32],
) -> Result<DrawableConstantState, DrawableError> {
    Err(node.error("ColorDrawable child requires the original streaming instance constructor"))
}

#[derive(Clone, Copy)]
#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
enum ImageTag {
    Bitmap,
    NinePatch,
    Animated,
}

#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
fn image_from_xml(
    resources: &ResourceAssets,
    theme: Option<&SystemContextThemeGeneration>,
    node: &XmlNode,
    density_override: i32,
    stack: &mut Vec<u32>,
    tag: ImageTag,
) -> Result<DrawableConstantState, DrawableError> {
    let source = node
        .reference("src")
        .ok_or_else(|| node.error("requires a valid src attribute"))?;
    let resolved = resources.resolve_resource(source, density_override as u16, true)?;
    let bytes = resolved
        .read_asset()
        .map_err(|error| node.error(&format!("invalid src: {error}")))?;
    let mut constant = image_constant(bytes, resolved.density(), resources, Some(tag))?;
    let state = match &mut constant.kind {
        DrawableKind::Bitmap(state)
        | DrawableKind::NinePatch(state)
        | DrawableKind::AnimatedImage(state) => state,
        _ => return Err(node.error("src did not decode as an image")),
    };
    state.gravity = node.int("gravity", 119);
    state.filter = node.bool("filter", state.filter);
    state.tile_x = node.int("tileModeX", node.int("tileMode", -1));
    state.tile_y = node.int("tileModeY", node.int("tileMode", -1));
    state.repeat_count = node.int("repeatCount", state.repeat_count);
    state.auto_start = node.bool("autoStart", false);
    constant.auto_mirrored = node.bool("autoMirrored", false);
    let _ = (theme, stack);
    Ok(constant)
}

#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
fn image_constant(
    bytes: Vec<u8>,
    source_density: u16,
    resources: &ResourceAssets,
    expected: Option<ImageTag>,
) -> Result<DrawableConstantState, DrawableError> {
    let info = inspect_image(&bytes)?;
    if matches!(expected, Some(ImageTag::NinePatch)) && !info.nine_patch {
        return Err(DrawableError::Inflate(
            "<nine-patch> source has no valid npTc chunk".to_owned(),
        ));
    }
    if matches!(expected, Some(ImageTag::Animated)) && info.frame_count <= 1 {
        return Err(DrawableError::Inflate(
            "<animated-image> source is not animated".to_owned(),
        ));
    }
    let target_density = resources.density_dpi().max(1);
    let scale = if source_density == 0 || source_density == u16::MAX {
        1.0
    } else {
        target_density as f32 / f32::from(source_density)
    };
    let state = ImageState {
        encoded: bytes.into(),
        width: (info.width as f32 * scale).round() as i32,
        height: (info.height as f32 * scale).round() as i32,
        nine_patch: info.nine_patch,
        animated: info.frame_count > 1,
        repeat_count: info.repetition_count,
        auto_start: false,
        frame_durations: info.frame_durations,
        gravity: 119,
        filter: true,
        tile_x: -1,
        tile_y: -1,
    };
    let kind = if state.animated || matches!(expected, Some(ImageTag::Animated)) {
        DrawableKind::AnimatedImage(state.clone())
    } else if state.nine_patch || matches!(expected, Some(ImageTag::NinePatch)) {
        DrawableKind::NinePatch(state.clone())
    } else {
        DrawableKind::Bitmap(state.clone())
    };
    Ok(DrawableConstantState {
        kind,
        intrinsic_width: state.width,
        intrinsic_height: state.height,
        changing_configurations: 0,
        density: source_density,
        auto_mirrored: false,
        initial_visible: true,
        tint: None,
        tint_mode: 5,
        base_alpha: 1.0,
    })
}

#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
fn level_list(
    resources: &ResourceAssets,
    theme: Option<&SystemContextThemeGeneration>,
    node: &XmlNode,
    density_override: i32,
    stack: &mut Vec<u32>,
) -> Result<DrawableConstantState, DrawableError> {
    let mut items = Vec::new();
    for child in &node.children {
        if child.name != "item" {
            return Err(child.error("unexpected level-list child"));
        }
        let min = child.int("minLevel", 0);
        let max = child.int("maxLevel", 0);
        if max < 0 {
            return Err(child.error("<item> tag requires a 'maxLevel' attribute"));
        }
        items.push(ContainerItem {
            min_level: min,
            max_level: max,
            drawable: Arc::new(child_drawable(
                resources,
                theme,
                child,
                density_override,
                stack,
            )?),
        });
    }
    if items.is_empty() {
        return Err(node.error("level-list requires at least one item"));
    }
    let (width, height) = max_intrinsic(items.iter().map(|item| item.drawable.as_ref()));
    Ok(simple_constant(
        DrawableKind::LevelList { items },
        width,
        height,
    ))
}

#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
fn layer_list(
    resources: &ResourceAssets,
    theme: Option<&SystemContextThemeGeneration>,
    node: &XmlNode,
    density_override: i32,
    stack: &mut Vec<u32>,
    transition: bool,
) -> Result<DrawableConstantState, DrawableError> {
    let density = resources.density_dpi().max(1) as f32 / 160.0;
    let mut layers = Vec::new();
    for child in &node.children {
        if child.name != "item" {
            return Err(child.error("layer container accepts only item"));
        }
        let all = child.dimension("inset", 0, density);
        let insets = Insets {
            left: child.dimension("left", child.dimension("insetLeft", all, density), density),
            top: child.dimension("top", child.dimension("insetTop", all, density), density),
            right: child.dimension(
                "right",
                child.dimension("insetRight", all, density),
                density,
            ),
            bottom: child.dimension(
                "bottom",
                child.dimension("insetBottom", all, density),
                density,
            ),
        };
        let drawable = Arc::new(child_drawable(
            resources,
            theme,
            child,
            density_override,
            stack,
        )?);
        layers.push(LayerItem {
            drawable,
            insets,
            inset_start: child.dimension("start", i32::MIN, density),
            inset_end: child.dimension("end", i32::MIN, density),
            width: child.dimension("width", -1, density),
            height: child.dimension("height", -1, density),
            gravity: child.int("gravity", 0),
        });
    }
    if layers.is_empty() {
        return Err(node.error("layer container requires at least one item"));
    }
    let width = layers
        .iter()
        .map(|layer| {
            let content = if layer.width >= 0 {
                layer.width
            } else {
                layer.drawable.intrinsic_width
            };
            content
                .saturating_add(layer.insets.left)
                .saturating_add(layer.insets.right)
        })
        .max()
        .unwrap_or(-1);
    let height = layers
        .iter()
        .map(|layer| {
            let content = if layer.height >= 0 {
                layer.height
            } else {
                layer.drawable.intrinsic_height
            };
            content
                .saturating_add(layer.insets.top)
                .saturating_add(layer.insets.bottom)
        })
        .max()
        .unwrap_or(-1);
    if transition {
        Ok(simple_constant(
            DrawableKind::Transition { layers },
            width,
            height,
        ))
    } else {
        Err(node.error("LayerDrawable requires the original streaming constructor"))
    }
}

#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
fn animation_list(
    resources: &ResourceAssets,
    theme: Option<&SystemContextThemeGeneration>,
    node: &XmlNode,
    density_override: i32,
    stack: &mut Vec<u32>,
) -> Result<DrawableConstantState, DrawableError> {
    let mut frames = Vec::new();
    for child in &node.children {
        if child.name != "item" {
            return Err(child.error("animation-list accepts only item"));
        }
        let duration = child.int("duration", -1);
        if duration < 0 {
            return Err(child.error("animation item requires non-negative duration"));
        }
        frames.push((
            Arc::new(child_drawable(
                resources,
                theme,
                child,
                density_override,
                stack,
            )?),
            duration as u32,
        ));
    }
    if frames.is_empty() {
        return Err(node.error("animation-list requires at least one frame"));
    }
    let (width, height) = max_intrinsic(frames.iter().map(|(frame, _)| frame.as_ref()));
    Ok(simple_constant(
        DrawableKind::AnimationList {
            frames,
            one_shot: node.bool("oneshot", false),
        },
        width,
        height,
    ))
}

#[derive(Clone, Copy)]
enum WrapperTag {
    Inset,
    // Preserve the full parser's tag set and the live owner's existing wildcard rejection.
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    Clip,
    Scale,
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    Rotate,
    #[cfg_attr(any(feature = "owner_abi", native_framework_libcore), allow(dead_code))]
    AnimatedRotate,
}

#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
fn wrapper(
    _resources: &ResourceAssets,
    _theme: Option<&SystemContextThemeGeneration>,
    node: &XmlNode,
    _density_override: i32,
    _stack: &mut [u32],
    _tag: WrapperTag,
) -> Result<DrawableConstantState, DrawableError> {
    Err(node.error("wrapper child requires the original streaming instance constructor; this parent owner is not migrated"))
}

fn gradient_attribute(
    node: &XmlNode,
    name: &str,
) -> native_framework_resources::typed_array::AttributeValue {
    use native_framework_resources::typed_array::{self, AttributeValue};
    let value = framework_attribute_id(name).and_then(|id| node.styled.get(&id));
    let mut values = [
        value.map_or_else(AttributeValue::default, |value| AttributeValue {
            data_type: u32::from(value.data_type),
            data: value.data,
            native_configurations: value.changing_configurations,
        }),
    ];
    // The original GradientDrawable update extracts themes before dimension getters.
    // The streaming owner retains the complete styleable row before using these getters.
    typed_array::extract_theme_attrs(&mut values);
    values[0]
}

fn gradient_theme_row(node: &XmlNode) -> (u32, Option<Arc<[u32]>>) {
    use native_framework_resources::typed_array::{self, AttributeValue};
    // Generated AOSP styleable arrays use ascending attribute ids, not XML order.
    let mut ids = attribute_names_for_tag(&node.name)
        .iter()
        .filter_map(|name| framework_attribute_id(name))
        .collect::<Vec<_>>();
    ids.sort_unstable();
    ids.dedup();
    let mut values = ids
        .iter()
        .map(|id| {
            node.styled
                .get(id)
                .map_or_else(AttributeValue::default, |value| AttributeValue {
                    data_type: u32::from(value.data_type),
                    data: value.data,
                    native_configurations: value.changing_configurations,
                })
        })
        .collect::<Vec<_>>();
    let configurations = typed_array::changing_configurations(&values);
    let row = typed_array::extract_theme_attrs(&mut values).map(Arc::from);
    (configurations, row)
}

fn resolve_theme_row(
    name: &str,
    values: &[u32],
    theme: super::DrawableThemeRef<'_>,
) -> Result<XmlNode, DrawableError> {
    // Same generated styleable ordering as inflation/extractThemeAttrs; do not resolve IDs again.
    let mut attributes = attribute_names_for_tag(name).iter()
        .filter_map(|name| framework_attribute_id(name)).collect::<Vec<_>>();
    attributes.sort_unstable();
    attributes.dedup();
    let values = theme.resolve_attributes(values, &attributes)?;
    let styled = values.iter().map(|value|
        (value.attribute_id(), Value::from_styled(value))).collect();
    Ok(XmlNode { name: name.to_owned(), attrs: BTreeMap::new(), styled,
        children: Vec::new(), raw_attrs: Vec::new(), line: 0, themed_row: true })
}

fn gradient_dimension_pixel_size(
    resources: &ResourceAssets,
    node: &XmlNode,
    name: &str,
    fallback: i32,
) -> Result<i32, DrawableError> {
    Ok(
        native_framework_resources::typed_array::get_dimension_pixel_size(
            gradient_attribute(node, name),
            fallback,
            |unit, value| resources.apply_dimension(unit, value),
        )?,
    )
}

#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
fn vector(
    resources: &ResourceAssets,
    theme: Option<&SystemContextThemeGeneration>,
    node: &XmlNode,
    density_override: i32,
    stack: &mut [u32],
    density: f32,
) -> Result<DrawableConstantState, DrawableError> {
    let viewport_width = node.float("viewportWidth", 0.0, density);
    let viewport_height = node.float("viewportHeight", 0.0, density);
    let width = node.dimension("width", 0, density);
    let height = node.dimension("height", 0, density);
    if viewport_width <= 0.0 || viewport_height <= 0.0 || width <= 0 || height <= 0 {
        return Err(
            node.error("vector requires positive width, height, viewportWidth and viewportHeight")
        );
    }
    let nodes = vector_children(resources, theme, node, density_override, stack, density)?;
    if !contains_vector_path(&nodes) {
        return Err(node.error("vector requires at least one path"));
    }
    Ok(simple_constant(
        DrawableKind::Vector(VectorState {
            viewport_width,
            viewport_height,
            width,
            height,
            root_alpha: node.float("alpha", 1.0, density),
            auto_mirrored: node.bool("autoMirrored", false),
            nodes,
        }),
        width,
        height,
    ))
}

#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
fn vector_children(
    resources: &ResourceAssets,
    theme: Option<&SystemContextThemeGeneration>,
    node: &XmlNode,
    density_override: i32,
    stack: &mut [u32],
    density: f32,
) -> Result<Vec<VectorNode>, DrawableError> {
    let mut nodes = Vec::new();
    for child in &node.children {
        let vector_node = match child.name.as_str() {
            "group" => Ok(VectorNode::Group {
                name: child.string("name").map(str::to_owned),
                rotation: child.float("rotation", 0.0, density),
                pivot_x: child.float("pivotX", 0.0, density),
                pivot_y: child.float("pivotY", 0.0, density),
                scale_x: child.float("scaleX", 1.0, density),
                scale_y: child.float("scaleY", 1.0, density),
                translate_x: child.float("translateX", 0.0, density),
                translate_y: child.float("translateY", 0.0, density),
                children: vector_children(
                    resources,
                    theme,
                    child,
                    density_override,
                    stack,
                    density,
                )?,
            }),
            "path" => Ok(VectorNode::Path {
                name: child.string("name").map(str::to_owned),
                data: child
                    .string("pathData")
                    .ok_or_else(|| child.error("path requires pathData"))?
                    .to_owned(),
                fill: color_value(
                    resources,
                    theme,
                    child.attr("fillColor"),
                    density_override,
                    stack,
                )?,
                fill_alpha: child.float("fillAlpha", 1.0, density),
                stroke: color_value(
                    resources,
                    theme,
                    child.attr("strokeColor"),
                    density_override,
                    stack,
                )?,
                stroke_alpha: child.float("strokeAlpha", 1.0, density),
                stroke_width: child.float("strokeWidth", 0.0, density),
                stroke_cap: child.int("strokeLineCap", 0) as u8,
                stroke_join: child.int("strokeLineJoin", 0) as u8,
                stroke_miter: child.float("strokeMiterLimit", 4.0, density),
                fill_type: child.int("fillType", 0) as u8,
                trim_start: child.float("trimPathStart", 0.0, density),
                trim_end: child.float("trimPathEnd", 1.0, density),
                trim_offset: child.float("trimPathOffset", 0.0, density),
            }),
            "clip-path" => Ok(VectorNode::ClipPath {
                name: child.string("name").map(str::to_owned),
                data: child
                    .string("pathData")
                    .ok_or_else(|| child.error("clip-path requires pathData"))?
                    .to_owned(),
                fill_type: child.int("fillType", 0) as u8,
            }),
            tag => Err(child.error(&format!("unknown vector child {tag}"))),
        }?;
        nodes.push(vector_node);
    }
    Ok(nodes)
}

#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
fn animated_vector(
    resources: &ResourceAssets,
    theme: Option<&SystemContextThemeGeneration>,
    node: &XmlNode,
    density_override: i32,
    stack: &mut Vec<u32>,
) -> Result<DrawableConstantState, DrawableError> {
    let vector_id = node
        .reference("drawable")
        .ok_or_else(|| node.error("animated-vector requires drawable"))?;
    let vector = Arc::new(inflate_resource(
        resources,
        theme,
        vector_id,
        density_override,
        stack,
    )?);
    if !matches!(vector.kind, DrawableKind::Vector(_)) {
        return Err(node.error("animated-vector drawable is not a vector"));
    }
    let mut animations = Vec::new();
    for target in &node.children {
        if target.name != "target"
            || target.string("name").is_none()
            || target.reference("animation").is_none()
        {
            return Err(target.error("animated-vector target requires name and animation"));
        }
        animations.extend(load_vector_animator(
            resources,
            theme,
            target.reference("animation").unwrap_or_default(),
            density_override,
            stack,
            target.string("name").unwrap_or_default(),
        )?);
    }
    if animations.is_empty() {
        return Err(node.error("animated-vector requires at least one animator track"));
    }
    let infinite = animations.iter().any(|track| track.repeat_count < 0);
    let total_duration = animations
        .iter()
        .filter(|track| track.repeat_count >= 0)
        .map(animator_track_end)
        .max()
        .unwrap_or(300);
    let (width, height) = (vector.intrinsic_width, vector.intrinsic_height);
    Ok(simple_constant(
        DrawableKind::AnimatedVector {
            vector,
            animations,
            total_duration,
            infinite,
        },
        width,
        height,
    ))
}

#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
fn load_vector_animator(
    resources: &ResourceAssets,
    theme: Option<&SystemContextThemeGeneration>,
    resource_id: u32,
    density_override: i32,
    stack: &mut Vec<u32>,
    target_name: &str,
) -> Result<Vec<VectorAnimatorTrack>, DrawableError> {
    if stack.contains(&resource_id) {
        return Err(DrawableError::Inflate(format!(
            "recursive animator reference #0x{resource_id:08x}"
        )));
    }
    stack.push(resource_id);
    let result = (|| {
        let resolved = resources.resolve_resource(resource_id, density_override as u16, true)?;
        if resolved.data_type() != TYPE_STRING
            || !resolved
                .string_value()
                .map_or(false, |path| path.ends_with(".xml"))
        {
            return Err(DrawableError::Inflate(format!(
                "animated-vector animator #0x{resource_id:08x} is not XML"
            )));
        }
        let mut xml = resolved.open_compiled_xml()?;
        let root = parse_document(&mut xml, theme)?;
        let mut tracks = Vec::new();
        collect_animator_tracks(&root, target_name, 0, &mut tracks)?;
        Ok(tracks)
    })();
    stack.pop();
    result
}

#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
fn collect_animator_tracks(
    node: &XmlNode,
    target_name: &str,
    inherited_delay: u32,
    output: &mut Vec<VectorAnimatorTrack>,
) -> Result<(), DrawableError> {
    if node.name == "set" {
        let delay = inherited_delay.saturating_add(node.int("startOffset", 0).max(0) as u32);
        let sequential = node.int("ordering", 0) == 1;
        let mut child_delay = delay;
        for child in &node.children {
            let first = output.len();
            collect_animator_tracks(child, target_name, child_delay, output)?;
            if sequential {
                child_delay = output[first..]
                    .iter()
                    .map(animator_track_end)
                    .max()
                    .unwrap_or(child_delay);
            }
        }
        return Ok(());
    }
    if node.name != "objectAnimator" && node.name != "animator" {
        return Err(node.error("unsupported animator XML tag for animated-vector"));
    }
    let property_name = node
        .string("propertyName")
        .ok_or_else(|| node.error("objectAnimator requires propertyName"))?
        .to_owned();
    let from = animator_value(
        node.attr("valueFrom")
            .ok_or_else(|| node.error("animator requires valueFrom"))?,
    )?;
    let to = animator_value(
        node.attr("valueTo")
            .ok_or_else(|| node.error("animator requires valueTo"))?,
    )?;
    let duration = node.int("duration", 300);
    let start_delay = node.int("startOffset", 0);
    if duration < 0 || start_delay < 0 {
        return Err(node.error("animator duration/startOffset is negative"));
    }
    output.push(VectorAnimatorTrack {
        target_name: target_name.to_owned(),
        property_name,
        from,
        to,
        start_delay: inherited_delay.saturating_add(start_delay as u32),
        duration: duration as u32,
        repeat_count: node.int("repeatCount", 0),
        repeat_mode: node.int("repeatMode", 1),
    });
    Ok(())
}

#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
fn animator_track_end(track: &VectorAnimatorTrack) -> u32 {
    if track.repeat_count < 0 {
        u32::MAX
    } else {
        track
            .start_delay
            .saturating_add(track.duration.saturating_mul(track.repeat_count as u32 + 1))
    }
}

#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
fn animator_value(value: &Value) -> Result<AnimatorValue, DrawableError> {
    if (TYPE_FIRST_COLOR..=TYPE_LAST_COLOR).contains(&value.data_type) {
        Ok(AnimatorValue::Color(value.data))
    } else if value.data_type == TYPE_STRING {
        value
            .string
            .clone()
            .map(AnimatorValue::Path)
            .ok_or_else(|| DrawableError::Inflate("animator path value is empty".to_owned()))
    } else {
        Ok(AnimatorValue::Float(value.float(0.0, 1.0)))
    }
}

#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
fn adaptive_icon(
    resources: &ResourceAssets,
    theme: Option<&SystemContextThemeGeneration>,
    node: &XmlNode,
    density_override: i32,
    stack: &mut Vec<u32>,
) -> Result<DrawableConstantState, DrawableError> {
    let mut layer = |name: &str| -> Result<Option<Arc<DrawableConstantState>>, DrawableError> {
        node.children
            .iter()
            .find(|child| child.name == name)
            .map(|child| {
                child_drawable(resources, theme, child, density_override, stack).map(Arc::new)
            })
            .transpose()
    };
    let background =
        layer("background")?.ok_or_else(|| node.error("adaptive-icon requires background"))?;
    let foreground =
        layer("foreground")?.ok_or_else(|| node.error("adaptive-icon requires foreground"))?;
    let monochrome = layer("monochrome")?;
    let width =
        (background.intrinsic_width.max(foreground.intrinsic_width) as f32 * (2.0 / 3.0)) as i32;
    let height =
        (background.intrinsic_height.max(foreground.intrinsic_height) as f32 * (2.0 / 3.0)) as i32;
    Ok(simple_constant(
        DrawableKind::AdaptiveIcon {
            background,
            foreground,
            monochrome,
        },
        width,
        height,
    ))
}

#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
fn child_drawable(
    resources: &ResourceAssets,
    theme: Option<&SystemContextThemeGeneration>,
    node: &XmlNode,
    density_override: i32,
    stack: &mut Vec<u32>,
) -> Result<DrawableConstantState, DrawableError> {
    if let Some(resource_id) = node.reference("drawable") {
        return inflate_resource(resources, theme, resource_id, density_override, stack);
    }
    let drawable_children = node
        .children
        .iter()
        .filter(|child| is_drawable_tag(&child.name))
        .collect::<Vec<_>>();
    if drawable_children.len() != 1 {
        return Err(node.error("requires exactly one drawable attribute or child tag"));
    }
    compile_node(
        resources,
        theme,
        drawable_children[0],
        density_override,
        stack,
    )
}

#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
fn color_value(
    resources: &ResourceAssets,
    theme: Option<&SystemContextThemeGeneration>,
    value: Option<&Value>,
    density_override: i32,
    stack: &mut [u32],
) -> Result<Option<ColorStateList>, DrawableError> {
    let Some(value) = value else { return Ok(None) };
    if (TYPE_FIRST_COLOR..=TYPE_LAST_COLOR).contains(&value.data_type) {
        return Ok(Some(single_color(value.data)));
    }
    let Some(resource_id) = value.reference() else { return Ok(direct_color(Some(value))) };
    resolve_color_resource(resources, theme, resource_id, density_override, stack).map(Some)
}

#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
fn resolve_color_resource(
    resources: &ResourceAssets,
    theme: Option<&SystemContextThemeGeneration>,
    resource_id: u32,
    _density_override: i32,
    _stack: &mut [u32],
) -> Result<ColorStateList, DrawableError> {
    if theme.is_some() {
        return Err(DrawableError::Inflate(
            "themed ResourcesImpl complex-color loader is not attached".to_owned(),
        ));
    }
    // Original ResourcesImpl owns value selection, recursive loading, and complex-color caches.
    // SAFETY: The Resources entry returns an owned handle from the original ColorStateList DSO;
    // adopt it immediately, without exposing or copying any Rust object across images.
    Ok(unsafe { ColorStateList::from_native_handle(resources.load_color_handle(resource_id)?) })
}

#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
fn direct_color(value: Option<&Value>) -> Option<ColorStateList> {
    value
        .filter(|value| (TYPE_FIRST_COLOR..=TYPE_LAST_COLOR).contains(&value.data_type))
        .map(|value| single_color(value.data))
}

#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
fn single_color(color: u32) -> ColorStateList {
    ColorStateList::value_of(color)
}

pub(crate) fn simple_constant(
    kind: DrawableKind,
    width: i32,
    height: i32,
) -> DrawableConstantState {
    DrawableConstantState {
        kind,
        intrinsic_width: width,
        intrinsic_height: height,
        changing_configurations: 0,
        density: 0,
        auto_mirrored: false,
        initial_visible: true,
        tint: None,
        tint_mode: 5,
        base_alpha: 1.0,
    }
}

#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
fn max_intrinsic<'a>(items: impl Iterator<Item = &'a DrawableConstantState>) -> (i32, i32) {
    items.fold((-1, -1), |(width, height), item| {
        (
            width.max(item.intrinsic_width),
            height.max(item.intrinsic_height),
        )
    })
}

#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
fn is_drawable_tag(name: &str) -> bool {
    matches!(
        name,
        "selector"
            | "animated-selector"
            | "level-list"
            | "layer-list"
            | "transition"
            | "ripple"
            | "adaptive-icon"
            | "color"
            | "shape"
            | "vector"
            | "animated-vector"
            | "scale"
            | "clip"
            | "rotate"
            | "animated-rotate"
            | "animation-list"
            | "inset"
            | "bitmap"
            | "nine-patch"
            | "animated-image"
    )
}

#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
fn contains_vector_path(nodes: &[VectorNode]) -> bool {
    nodes.iter().any(|node| match node {
        VectorNode::Path { .. } => true,
        VectorNode::Group { children, .. } => contains_vector_path(children),
        VectorNode::ClipPath { .. } => false,
    })
}

#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
fn parse_float(value: &str) -> Option<f32> {
    value
        .strip_suffix('%')
        .and_then(|number| number.parse::<f32>().ok())
        .map(|number| number / 100.0)
        .or_else(|| {
            value
                .strip_suffix("dp")
                .and_then(|number| number.parse::<f32>().ok())
        })
        .or_else(|| {
            value
                .strip_suffix("px")
                .and_then(|number| number.parse::<f32>().ok())
        })
        .or_else(|| value.parse::<f32>().ok())
}

#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
fn complex_to_float(complex: u32) -> f32 {
    native_framework_resources::typed_value::complex_to_float(complex)
}

#[cfg(not(any(feature = "owner_abi", native_framework_libcore)))]
fn dimension_unit_scale(complex: u32, density: f32) -> f32 {
    match complex & 0xf {
        1 => density,
        2 => density,
        _ => 1.0,
    }
}

const FRAMEWORK_ATTRIBUTES: &[(&str, u32)] = &[
    ("visible", 0x01010194),
    ("variablePadding", 0x01010195),
    ("constantSize", 0x01010196),
    ("enterFadeDuration", 0x0101030c),
    ("exitFadeDuration", 0x0101030d),
    ("dither", 0x0101011c),
    ("autoMirrored", 0x010103ea),
    ("drawable", 0x01010199),
    ("color", 0x010101a5),
    ("alpha", 0x0101031f),
    ("width", 0x01010159),
    ("height", 0x01010155),
    ("gravity", 0x010100af),
    ("src", 0x01010119),
    ("antialias", 0x0101011a),
    ("filter", 0x0101011b),
    ("tileMode", 0x01010201),
    ("tileModeX", 0x01010477),
    ("tileModeY", 0x01010478),
    ("mipMap", 0x010103cd),
    ("tint", 0x01010121),
    ("tintMode", 0x010103fb),
    ("oneshot", 0x01010197),
    ("duration", 0x01010198),
    ("minLevel", 0x010101b1),
    ("maxLevel", 0x010101b2),
    ("id", 0x010100d0),
    ("fromId", 0x0101044a),
    ("toId", 0x01010449),
    ("reversible", 0x0101044b),
    ("inset", 0x010104b5),
    ("insetLeft", 0x010101b7),
    ("insetTop", 0x010101b9),
    ("insetRight", 0x010101b8),
    ("insetBottom", 0x010101ba),
    ("clipOrientation", 0x0101020a),
    ("scaleWidth", 0x010101fc),
    ("scaleHeight", 0x010101fd),
    ("scaleGravity", 0x010101fe),
    ("useIntrinsicSizeAsMinimum", 0x01010310),
    ("level", 0x01010500),
    ("pivotX", 0x010101b5),
    ("pivotY", 0x010101b6),
    ("fromDegrees", 0x010101b3),
    ("toDegrees", 0x010101b4),
    ("shape", 0x0101019a),
    ("innerRadius", 0x0101025f),
    ("innerRadiusRatio", 0x0101019b),
    ("thickness", 0x01010260),
    ("thicknessRatio", 0x0101019c),
    ("useLevel", 0x0101019f),
    ("opticalInsetLeft", 0x01010588),
    ("opticalInsetTop", 0x01010589),
    ("opticalInsetRight", 0x0101058a),
    ("opticalInsetBottom", 0x0101058b),
    ("startColor", 0x0101019d),
    ("centerColor", 0x0101020b),
    ("endColor", 0x0101019e),
    ("type", 0x010101a1),
    ("centerX", 0x010101a2),
    ("centerY", 0x010101a3),
    ("gradientRadius", 0x010101a4),
    ("angle", 0x010101a0),
    ("dashWidth", 0x010101a6),
    ("dashGap", 0x010101a7),
    ("radius", 0x010101a8),
    ("topLeftRadius", 0x010101a9),
    ("topRightRadius", 0x010101aa),
    ("bottomLeftRadius", 0x010101ab),
    ("bottomRightRadius", 0x010101ac),
    ("left", 0x010101ad),
    ("top", 0x010101ae),
    ("right", 0x010101af),
    ("bottom", 0x010101b0),
    ("start", 0x010104db),
    ("end", 0x010104dc),
    ("opacity", 0x0101031e),
    ("paddingLeft", 0x010100d6),
    ("paddingTop", 0x010100d7),
    ("paddingRight", 0x010100d8),
    ("paddingBottom", 0x010100d9),
    ("paddingStart", 0x010103b3),
    ("paddingEnd", 0x010103b4),
    ("paddingMode", 0x01010457),
    ("viewportWidth", 0x01010402),
    ("viewportHeight", 0x01010403),
    ("name", 0x01010003),
    ("rotation", 0x01010326),
    ("scaleX", 0x01010324),
    ("scaleY", 0x01010325),
    ("translateX", 0x0101045a),
    ("translateY", 0x0101045b),
    ("pathData", 0x01010405),
    ("fillColor", 0x01010404),
    ("strokeColor", 0x01010406),
    ("fillAlpha", 0x010104cc),
    ("strokeLineCap", 0x0101040b),
    ("strokeLineJoin", 0x0101040c),
    ("strokeMiterLimit", 0x0101040d),
    ("strokeAlpha", 0x010104cb),
    ("strokeWidth", 0x01010407),
    ("trimPathEnd", 0x01010409),
    ("trimPathOffset", 0x0101040a),
    ("trimPathStart", 0x01010408),
    ("fillType", 0x0101051e),
    ("effectColor", 0x01010649),
    ("repeatCount", 0x010101bf),
    ("autoStart", 0x010102b5),
    ("animation", 0x010101cd),
    ("propertyName", 0x010102e1),
    ("valueFrom", 0x010102de),
    ("valueTo", 0x010102df),
    ("startOffset", 0x010101be),
    ("repeatMode", 0x010101c0),
    ("ordering", 0x010102e2),
    ("interpolator", 0x01010141),
    ("valueType", 0x010102e0),
    ("frameDuration", 0x01120058),
    ("framesCount", 0x01120059),
];

fn framework_attribute_name(id: u32) -> Option<&'static str> {
    FRAMEWORK_ATTRIBUTES
        .iter()
        .find(|(_, candidate)| *candidate == id)
        .map(|(name, _)| *name)
}

fn framework_attribute_id(name: &str) -> Option<u32> {
    FRAMEWORK_ATTRIBUTES
        .iter()
        .find(|(candidate, _)| *candidate == name)
        .map(|(_, id)| *id)
}

fn attribute_names_for_tag(tag: &str) -> &'static [&'static str] {
    match tag {
        "selector" | "animated-selector" => &[
            "visible",
            "variablePadding",
            "constantSize",
            "enterFadeDuration",
            "exitFadeDuration",
            "dither",
            "autoMirrored",
        ],
        "item" => &[
            "drawable", "duration", "minLevel", "maxLevel", "id", "color", "alpha", "left", "top",
            "right", "bottom", "start", "end", "width", "height", "gravity",
        ],
        "transition" => &["drawable", "fromId", "toId", "reversible", "visible"],
        "layer-list" | "level-list" | "animation-list" => &[
            "visible",
            "variablePadding",
            "constantSize",
            "enterFadeDuration",
            "exitFadeDuration",
            "dither",
            "autoMirrored",
            "oneshot",
            "opacity",
            "paddingLeft",
            "paddingTop",
            "paddingRight",
            "paddingBottom",
            "paddingStart",
            "paddingEnd",
            "paddingMode",
        ],
        "nine-patch" => &["src", "dither", "autoMirrored", "alpha", "tint", "tintMode"],
        "bitmap" => &[
            "src",
            "antialias",
            "filter",
            "dither",
            "gravity",
            "mipMap",
            "tileMode",
            "tileModeX",
            "tileModeY",
            "autoMirrored",
            "alpha",
            "tint",
            "tintMode",
        ],
        "animated-image" => &["src", "autoMirrored", "repeatCount", "autoStart"],
        "color" => &["color"],
        "shape" => &[
            "visible",
            "shape",
            "dither",
            "innerRadius",
            "innerRadiusRatio",
            "thickness",
            "thicknessRatio",
            "useLevel",
            "tint",
            "tintMode",
            "opticalInsetLeft",
            "opticalInsetTop",
            "opticalInsetRight",
            "opticalInsetBottom",
        ],
        "size" => &["width", "height"],
        "gradient" => &[
            "startColor",
            "centerColor",
            "endColor",
            "type",
            "centerX",
            "centerY",
            "useLevel",
            "angle",
            "gradientRadius",
        ],
        "solid" => &["color"],
        "stroke" => &["width", "color", "dashWidth", "dashGap"],
        "corners" => &[
            "radius",
            "topLeftRadius",
            "topRightRadius",
            "bottomLeftRadius",
            "bottomRightRadius",
        ],
        "padding" => &["left", "top", "right", "bottom"],
        "vector" => &[
            "name",
            "tint",
            "tintMode",
            "autoMirrored",
            "viewportWidth",
            "viewportHeight",
            "width",
            "height",
            "alpha",
            "opticalInsetLeft",
            "opticalInsetTop",
            "opticalInsetRight",
            "opticalInsetBottom",
        ],
        "group" => &[
            "name",
            "rotation",
            "pivotX",
            "pivotY",
            "scaleX",
            "scaleY",
            "translateX",
            "translateY",
        ],
        "path" => &[
            "name",
            "pathData",
            "fillColor",
            "strokeColor",
            "fillAlpha",
            "strokeLineCap",
            "strokeLineJoin",
            "strokeMiterLimit",
            "strokeAlpha",
            "strokeWidth",
            "trimPathEnd",
            "trimPathOffset",
            "trimPathStart",
            "fillType",
        ],
        "clip-path" => &["name", "pathData"],
        "animated-vector" => &["drawable"],
        "target" => &["name", "animation"],
        "set" => &["ordering", "startOffset"],
        "objectAnimator" | "animator" => &[
            "propertyName",
            "valueFrom",
            "valueTo",
            "duration",
            "startOffset",
            "repeatCount",
            "repeatMode",
            "interpolator",
            "valueType",
            "pathData",
        ],
        "ripple" => &[
            "color",
            "effectColor",
            "radius",
            "visible",
            "opacity",
            "autoMirrored",
            "paddingMode",
            "paddingLeft",
            "paddingTop",
            "paddingRight",
            "paddingBottom",
            "paddingStart",
            "paddingEnd",
        ],
        "background" | "foreground" | "monochrome" => &["drawable"],
        "inset" => &[
            "drawable",
            "visible",
            "inset",
            "insetLeft",
            "insetTop",
            "insetRight",
            "insetBottom",
            "autoMirrored",
            "tint",
            "tintMode",
        ],
        "clip" => &[
            "drawable",
            "visible",
            "clipOrientation",
            "gravity",
            "autoMirrored",
            "tint",
            "tintMode",
        ],
        "scale" => &[
            "drawable",
            "visible",
            "scaleWidth",
            "scaleHeight",
            "scaleGravity",
            "useIntrinsicSizeAsMinimum",
            "level",
            "autoMirrored",
            "tint",
            "tintMode",
        ],
        "rotate" | "animated-rotate" => &[
            "drawable",
            "visible",
            "fromDegrees",
            "toDegrees",
            "pivotX",
            "pivotY",
            "frameDuration",
            "framesCount",
            "autoMirrored",
            "tint",
            "tintMode",
        ],
        "adaptive-icon" => &["autoMirrored"],
        _ => &[],
    }
}
