// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! VectorDrawable root inflation; child construction remains in this original owner.
use super::*;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use super::super::model::vector::{Node, Target, VectorTree};
use native_framework_resources::typed_array as ta;
use native_framework_resources::PackageResourcesError;
use std::sync::Mutex;

fn string(node: &XmlNode, name: &str) -> Result<Option<String>, DrawableError> {
    string_value(node, name, true)
}

fn string_value(
    node: &XmlNode,
    name: &str,
    extract_theme: bool,
) -> Result<Option<String>, DrawableError> {
    let value = if extract_theme {
        gradient_attribute(node, name)
    } else {
        layer::selected(node, name)
    };
    match value.data_type {
        0 => Ok(None),
        3 => Ok(framework_attribute_id(name)
            .and_then(|id| node.styled.get(&id))
            .and_then(|value| value.string.clone())),
        _ => Err(node.error("VectorDrawable TypedArray string coercion is not attached")),
    }
}

pub(super) fn inflate_root(
    authority: &super::super::DrawableResourceAuthority,
    tree: &mut VectorTree,
    xml: &mut CompiledResourceXml,
    name: Option<String>,
    line: u32,
) -> Result<(), DrawableError> {
    tree.begin_inflate()?;
    let resources = &authority.resources;
    let density = resources.density_dpi();
    tree.properties
        .set_density(if density == 0 { 160 } else { density });
    let node = parse_node_header(xml, authority.theme.as_ref(), name, line)?;
    update_root(tree, &node, |node, name| gradient::color(authority, node, name),
        |unit, value| match &authority.color_resources {
            Some(source) => source.apply_dimension(unit, value),
            None => resources.apply_dimension(unit, value),
        })?;
    tree.properties.cache_dirty = true;
    inflate_children(authority, tree, xml)
}

fn update_root(
    tree: &mut VectorTree,
    node: &XmlNode,
    mut color: impl FnMut(&XmlNode, &str) -> Result<Option<ColorStateList>, DrawableError>,
    dimension: impl Fn(u32, f32) -> Result<f32, PackageResourcesError>,
) -> Result<(), DrawableError> {
    let (changes, themes) = gradient_theme_row(node);
    tree.properties.changing_configurations |= changes;
    tree.properties.theme_attrs = themes;
    let attr = |name| gradient_attribute(node, name);
    let mode = ta::get_int(attr("tintMode"), -1)?;
    if mode != -1 {
        tree.properties.blend_mode = Some(match mode {
            3 | 5 | 9 => mode,
            14 => 13,
            15 => 14,
            16 => 12,
            _ => 5,
        });
    }
    // No Vector state lock is held across the original ResourcesImpl color load.
    if let Some(tint) = color(node, "tint")? {
        tree.properties.tint = Some(tint);
    }
    tree.properties.auto_mirrored =
        ta::get_boolean(attr("autoMirrored"), tree.properties.auto_mirrored)?;
    let width = ta::get_float(attr("viewportWidth"), tree.properties.viewport_width)?;
    let height = ta::get_float(attr("viewportHeight"), tree.properties.viewport_height)?;
    tree.set_viewport(width, height)?;
    // Original setter runs before either validation; NaN is not rejected by <=.
    if width <= 0.0 {
        return Err(parser_error(node, "<vector> tag requires viewportWidth > 0"));
    } else if height <= 0.0 {
        return Err(parser_error(node, "<vector> tag requires viewportHeight > 0"));
    }
    tree.properties.width = ta::get_dimension_pixel_size(attr("width"),
        tree.properties.width, &dimension)?;
    tree.properties.height = ta::get_dimension_pixel_size(attr("height"),
        tree.properties.height, &dimension)?;
    if tree.properties.width <= 0 {
        return Err(parser_error(node, "<vector> tag requires width > 0"));
    } else if tree.properties.height <= 0 {
        return Err(parser_error(node, "<vector> tag requires height > 0"));
    }
    let offset = |name, fallback| -> Result<i32, DrawableError> {
        Ok(ta::get_dimension_pixel_offset(
            attr(name),
            fallback,
            &dimension,
        )?)
    };
    let old = tree.properties.optical_insets;
    tree.properties.optical_insets = Insets {
        left: offset("opticalInsetLeft", old.left)?,
        top: offset("opticalInsetTop", old.top)?,
        right: offset("opticalInsetRight", old.right)?,
        bottom: offset("opticalInsetBottom", old.bottom)?,
    };
    tree.set_alpha(ta::get_float(attr("alpha"), tree.alpha()?)?)?;
    if let Some(name) = string(node, "name")? {
        tree.properties.name = Some(name.clone());
        tree.targets.insert(name, Target::Root);
    }
    Ok(())
}

fn parser_error(node: &XmlNode, message: &str) -> DrawableError {
    let position = if node.themed_row { "<internal>".to_owned() }
        else { format!("Binary XML file line #{}", node.line) };
    super::super::parser_exception(format!("{position}{message}"))
}

fn update_group(child: &mut Node, row: &XmlNode) -> Result<(), DrawableError> {
    let (changes, themes) = gradient_theme_row(row);
    child.changing_configurations |= changes;
    child.theme_attrs = themes;
    let mut values = child.group_properties()?;
    for (index, name) in ["rotation", "pivotX", "pivotY", "scaleX", "scaleY",
        "translateX", "translateY"].iter().enumerate() {
        values[index] = ta::get_float(gradient_attribute(row, name), values[index])?;
    }
    if let Some(name) = string(row, "name")? { child.set_name(name)?; }
    child.update_group(&values);
    Ok(())
}

fn inflate_children(
    authority: &super::super::DrawableResourceAuthority,
    tree: &mut VectorTree,
    xml: &mut CompiledResourceXml,
) -> Result<(), DrawableError> {
    let inner_depth = xml.depth()? + 1;
    let mut groups = vec![tree.root.clone()];
    let mut no_path = true;
    loop {
        let event = xml.next_event()?;
        if event.kind == CompiledXmlEventKind::EndDocument
            || (event.kind == CompiledXmlEventKind::EndTag && xml.depth()? < inner_depth)
        {
            break;
        }
        if event.kind == CompiledXmlEventKind::EndTag && event.name.as_deref() == Some("group") {
            groups
                .pop()
                .ok_or_else(|| DrawableError::Inflate("empty Vector group stack".to_owned()))?;
            continue;
        }
        if event.kind != CompiledXmlEventKind::StartTag {
            continue;
        }
        let parent = groups
            .last()
            .cloned()
            .ok_or_else(|| DrawableError::Inflate("empty Vector group stack".to_owned()))?;
        match event.name.as_deref() {
            Some("group") => {
                // Constructor precedes the typed attribute lookup, as in VGroup.inflate.
                let mut child = Node::root()?;
                let row = parse_node_header(
                    xml,
                    authority.theme.as_ref(),
                    event.name,
                    event.line_number,
                )?;
                update_group(&mut child, &row)?;
                let child = Arc::new(Mutex::new(child));
                parent.lock().unwrap().add_child(child.clone());
                groups.push(child.clone());
                if let Some(name) = &child.lock().unwrap().name {
                    tree.targets
                        .insert(name.clone(), Target::Node(child.clone()));
                }
                tree.properties.changing_configurations |=
                    child.lock().unwrap().changing_configurations;
            }
            Some("clip-path") => {
                let mut child = Node::clip_path()?;
                let row = parse_node_header(
                    xml,
                    authority.theme.as_ref(),
                    event.name,
                    event.line_number,
                )?;
                // VClipPath does not extract or retain theme attributes.
                child.changing_configurations |= gradient_theme_row(&row).0;
                if let Some(name) = string_value(&row, "name", false)? {
                    child.set_name(name)?;
                }
                if let Some(data) = string_value(&row, "pathData", false)? {
                    child.set_path_string(&data)?;
                }
                let child = Arc::new(Mutex::new(child));
                parent.lock().unwrap().add_child(child.clone());
                if let Some(name) = &child.lock().unwrap().name {
                    tree.targets
                        .insert(name.clone(), Target::Node(child.clone()));
                }
                tree.properties.changing_configurations |=
                    child.lock().unwrap().changing_configurations;
            }
            Some("path") => {
                let mut child = Node::full_path()?;
                let row = parse_node_header(
                    xml,
                    authority.theme.as_ref(),
                    event.name,
                    event.line_number,
                )?;
                update_full_path(authority, &mut child, &row)?;
                let child = Arc::new(Mutex::new(child));
                parent.lock().unwrap().add_child(child.clone());
                if let Some(name) = &child.lock().unwrap().name {
                    tree.targets
                        .insert(name.clone(), Target::Node(child.clone()));
                }
                no_path = false;
                tree.properties.changing_configurations |=
                    child.lock().unwrap().changing_configurations;
            }
            _ => {} // AOSP does not skip descendants of unknown elements.
        }
    }
    if no_path {
        return Err(super::super::parser_exception("no path defined".to_owned()));
    }
    tree.finish_inflate();
    Ok(())
}

fn inline_complex_color(
    authority: &super::super::DrawableResourceAuthority,
    node: &XmlNode,
    name: &str,
) -> Result<Option<ColorStateList>, DrawableError> {
    if gradient_attribute(node, name).data_type == 0 {
        return Ok(None);
    }
    if authority.theme.is_some() {
        return Err(node.error("themed ResourcesImpl ComplexColor load is not attached"));
    }
    let value = framework_attribute_id(name)
        .and_then(|id| node.styled.get(&id))
        .and_then(|value| value.source.as_ref())
        .ok_or_else(|| node.error("ComplexColor has no originating TypedArray value"))?;
    if let Some(resources) = &authority.color_resources {
        return resources.load_color(&value.as_resolved_value()).map(Some)
            .map_err(DrawableError::Resource);
    }
    // Even inline colors go through getColorStateListFromInt and its original preload cache.
    #[cfg(native_framework_libcore)]
    return Ok(Some(value.as_resolved_value().load_inline_complex_color()?));
    #[cfg(not(native_framework_libcore))]
    // SAFETY: This standalone reader adopts the retained original ColorStateList.
    Ok(Some(unsafe {
        ColorStateList::from_native_handle(
            value
                .as_resolved_value()
                .load_inline_complex_color_handle()?,
        )
    }))
}

fn update_full_path(
    authority: &super::super::DrawableResourceAuthority,
    child: &mut Node,
    row: &XmlNode,
) -> Result<(), DrawableError> {
    update_path(child, row, |row, name| inline_complex_color(authority, row, name))
}

fn update_path(
    child: &mut Node,
    row: &XmlNode,
    mut color: impl FnMut(&XmlNode, &str) -> Result<Option<ColorStateList>, DrawableError>,
) -> Result<(), DrawableError> {
    let mut values = child.full_path_properties()?;
    let (changes, themes) = gradient_theme_row(row);
    child.changing_configurations |= changes;
    child.theme_attrs = themes;
    if let Some(name) = string(row, "name")? {
        child.set_name(name)?;
    }
    if let Some(data) = string(row, "pathData")? {
        child.set_path_string(&data)?;
    }
    if let Some(color) = color(row, "fillColor")? {
        values[3] = color.default_color();
        child.fill_colors = if color.is_stateful()? || color.can_apply_theme() {
            Some(color)
        } else {
            None
        };
    }
    if let Some(color) = color(row, "strokeColor")? {
        values[1] = color.default_color();
        child.stroke_colors = if color.is_stateful()? || color.can_apply_theme() {
            Some(color)
        } else {
            None
        };
    }
    child.clear_gradients();
    // Preserve TypedArray getter order, including errors before the final native bulk update.
    for (name, index, integer) in [
        ("fillAlpha", 4, false),
        ("strokeLineCap", 8, true),
        ("strokeLineJoin", 9, true),
        ("strokeMiterLimit", 10, false),
        ("strokeAlpha", 2, false),
        ("strokeWidth", 0, false),
        ("trimPathEnd", 6, false),
        ("trimPathOffset", 7, false),
        ("trimPathStart", 5, false),
        ("fillType", 11, true),
    ] {
        let value = gradient_attribute(row, name);
        values[index] = if integer {
            ta::get_int(value, values[index] as i32)? as u32
        } else {
            ta::get_float(value, f32::from_bits(values[index]))?.to_bits()
        };
    }
    child.update_full_path(&values);
    Ok(())
}

fn themed_color(theme: super::super::DrawableThemeRef<'_>, row: &XmlNode, name: &str)
    -> Result<Option<ColorStateList>, DrawableError> {
    if gradient_attribute(row, name).data_type == 0 { return Ok(None); }
    let value = framework_attribute_id(name).and_then(|id| row.styled.get(&id))
        .and_then(|value| value.source.as_ref())
        .ok_or_else(|| row.error("ComplexColor has no originating TypedArray value"))?;
    theme.load_color(&value.as_resolved_value()).map(Some).map_err(DrawableError::Resource)
}

pub(crate) fn apply_theme_node(child: &mut Node, theme: super::super::DrawableThemeRef<'_>)
    -> Result<(), DrawableError> {
    if let Some(values) = &child.theme_attrs {
        let name = if child.kind() == 0 { "group" } else { "path" };
        let row = resolve_theme_row(name, values, theme)?;
        if child.kind() == 0 { update_group(child, &row)?; }
        else { update_path(child, &row, |row, name| themed_color(theme, row, name))?; }
    }
    if child.kind() == 0 {
        for node in child.children() {
            let mut node = node.lock().unwrap();
            if node.can_apply_theme() {
                apply_theme_node(&mut node, theme)?;
                child.include_stateful(node.stateful());
            }
        }
    } else if child.kind() == 1 {
        // Compute both predicates before applying either color, as VFullPath.applyTheme does.
        let fill = child.fill_colors.as_ref().map_or(false, ColorStateList::can_apply_theme);
        let stroke = child.stroke_colors.as_ref().map_or(false, ColorStateList::can_apply_theme);
        if fill {
            let color = theme.obtain_color(child.fill_colors.as_ref().unwrap())?;
            let value = color.default_color();
            child.fill_colors = Some(color);
            child.set_path_color(false, value);
        }
        if stroke {
            let color = theme.obtain_color(child.stroke_colors.as_ref().unwrap())?;
            let value = color.default_color();
            child.stroke_colors = Some(color);
            child.set_path_color(true, value);
        }
    }
    Ok(())
}

pub(crate) fn apply_theme(tree: &mut VectorTree, local: &mut super::super::model::vector::Local,
    state: Option<&[u32]>, theme: super::super::DrawableThemeRef<'_>) -> Result<(), DrawableError> {
    let resources = theme.resources();
    let density = resources.density_dpi();
    let density = if density == 0 { 160 } else { density };
    if tree.properties.density != density {
        tree.properties.set_density(density);
        local.mark_dirty();
    }
    if let Some(values) = &tree.properties.theme_attrs {
        let row = resolve_theme_row("vector", values, theme)?;
        tree.properties.cache_dirty = true;
        update_root(tree, &row, |row, name| themed_color(theme, row, name),
            |unit, value| theme.apply_dimension(unit, value))
            .map_err(super::super::vector_theme_failure)?;
        local.mark_dirty();
    }
    if let Some(color) = &tree.properties.tint {
        if color.can_apply_theme() { tree.properties.tint = Some(theme.obtain_color(color)?); }
    }
    if tree.can_apply_theme() {
        apply_theme_node(&mut tree.root.lock().unwrap(), theme)?;
    }
    local.update(&tree.properties, Some(density), state, false)?;
    Ok(())
}
