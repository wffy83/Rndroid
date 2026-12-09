// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/graphics/java/android/graphics/drawable/TransitionDrawable.java
//   Copyright (C) 2008 The Android Open Source Project

//! LayerDrawable's original direct-item XML consumer.
use super::*;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use super::super::model::layer::{ChildDrawable, LayerState};
use native_framework_resources::typed_array::{self as ta, AttributeValue};
use std::sync::Mutex;

pub(crate) const ROOT: &[&str] = &[
    "opacity",
    "paddingLeft",
    "paddingTop",
    "paddingRight",
    "paddingBottom",
    "paddingStart",
    "paddingEnd",
    "autoMirrored",
    "paddingMode",
];
pub(crate) const ITEM: &[&str] = &[
    "left", "top", "right", "bottom", "start", "end", "width", "height", "gravity", "id",
    "drawable",
];

pub(super) fn selected(node: &XmlNode, name: &str) -> AttributeValue {
    framework_attribute_id(name)
        .and_then(|id| node.styled.get(&id))
        .map_or_else(AttributeValue::default, |value| AttributeValue {
            data_type: u32::from(value.data_type),
            data: value.data,
            native_configurations: value.changing_configurations,
        })
}

pub(super) fn row(node: &XmlNode, names: &[&str]) -> (u32, Option<Arc<[u32]>>) {
    let mut ids = names
        .iter()
        .filter_map(|name| framework_attribute_id(name))
        .collect::<Vec<_>>();
    ids.sort_unstable();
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
    let configurations = ta::changing_configurations(&values);
    (
        configurations,
        ta::extract_theme_attrs(&mut values).map(Arc::from),
    )
}

pub(super) fn inflate(
    authority: &Arc<super::super::DrawableResourceAuthority>,
    xml: &mut CompiledResourceXml,
    name: Option<String>,
    line: u32,
    density_override: i32,
    stack: &mut Vec<u32>,
    uptime: u64,
) -> Result<super::super::DrawableInstance, DrawableError> {
    let mut state = LayerState::new();
    state.transition = name.as_deref() == Some("transition");
    let transition = state.transition;
    let mut instance = super::super::DrawableInstance::uninflated_wrapper(
        Arc::new(simple_constant(
            DrawableKind::Layer(Arc::new(Mutex::new(state))),
            -1,
            -1,
        )),
        authority.clone(),
        uptime,
    )?;
    instance.source_density_override = density_override;
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    if let Some(animation) = instance.transition.as_mut() {
        animation.inflated_layers = true;
    }
    let styleable = transition.then(|| attribute_names_for_tag("layer-list"));
    let node = parse_node_header_with_styleable(xml, authority.theme.as_ref(), name, line, styleable)?;
    inflate_existing(authority, &mut instance, xml, &node, stack, uptime)?;
    Ok(instance)
}

pub(super) fn inflate_existing(
    authority: &Arc<super::super::DrawableResourceAuthority>,
    instance: &mut super::super::DrawableInstance,
    xml: &mut CompiledResourceXml,
    node: &XmlNode,
    stack: &mut Vec<u32>,
    uptime: u64,
) -> Result<(), DrawableError> {
    let resources = &authority.resources;
    instance.visible = ta::get_boolean(selected(node, "visible"), true)?;
    let state = instance.layer_state();
    let density = resources.density_dpi();
    let density = if density == 0 { 160 } else { density };
    state.lock().unwrap().set_density(density);
    update_root(&state,node,&mut |unit,value|resources.apply_dimension(unit,value))?;
    let inner_depth = xml.depth()? + 1;
    loop {
        let event = xml.next_event()?;
        if event.kind == CompiledXmlEventKind::EndDocument {
            break;
        }
        let depth = xml.depth()?;
        if event.kind == CompiledXmlEventKind::EndTag && depth < inner_depth {
            break;
        }
        if event.kind != CompiledXmlEventKind::StartTag
            || depth != inner_depth
            || event.name.as_deref() != Some("item")
        {
            continue;
        }
        let mut child = ChildDrawable::new(density);
        let item = parse_node_header(xml, authority.theme.as_ref(), event.name, event.line_number)?;
        let (changes, themes) = row(&item, ITEM);
        state.lock().unwrap().children_configurations |= changes;
        child.theme_attrs = themes;
        for (index, name) in ["left", "top", "right", "bottom", "start", "end"]
            .iter()
            .enumerate()
        {
            child.insets[index] = ta::get_dimension_pixel_offset(
                gradient_attribute(&item, name),
                child.insets[index],
                |unit, value| resources.apply_dimension(unit, value),
            )?;
        }
        child.width = gradient_dimension_pixel_size(resources, &item, "width", child.width)?;
        child.height = gradient_dimension_pixel_size(resources, &item, "height", child.height)?;
        child.gravity = ta::get_int(gradient_attribute(&item, "gravity"), child.gravity)?;
        if gradient_attribute(&item, "id").data_type != 0 {
            if let Some(value) = framework_attribute_id("id").and_then(|id| item.styled.get(&id)) {
                if value.resource_id != 0 {
                    child.id = value.resource_id as i32;
                }
            }
        }
        let drawable = selected(&item, "drawable");
        let unresolved = drawable.data_type == 2 && drawable.data != 0;
        if drawable.data_type != 0 && drawable.data_type != 2 {
            let source = framework_attribute_id("drawable")
                .and_then(|id| item.styled.get(&id))
                .and_then(|value| value.source.as_ref())
                .ok_or_else(|| item.error("layer drawable has no original TypedArray value"))?;
            let instance_child =
                inflate_live_resolved(authority, source.as_resolved_value(), 0, stack, uptime)?;
            if let Some(mut instance_child)=instance_child{
                instance.layer_attach(&mut instance_child);
                let configurations = instance_child.changing_configurations()?;
                state.lock().unwrap().children_configurations |= configurations;
                child.drawable = Some(super::super::model::share_instance(instance_child));
            }
        }
        if child.drawable.is_none() && !unresolved {
            let event = loop {
                let event = xml.next_event()?;
                if event.kind != CompiledXmlEventKind::Text {
                    break event;
                }
            };
            if event.kind != CompiledXmlEventKind::StartTag {
                return Err(item.error(
                    "<item> tag requires a 'drawable' attribute or child tag defining a drawable",
                ));
            }
            let instance_child = inflate_live_child(
                authority,
                xml,
                event.name,
                event.line_number,
                0,
                stack,
                uptime,
            )?;
            let configurations = {
                let mut instance_child = instance_child.lock().unwrap();
                instance.layer_attach(&mut instance_child);
                instance_child.changing_configurations()?
            };
            state.lock().unwrap().children_configurations |= configurations;
            child.drawable = Some(instance_child);
        }
        let mut state = state.lock().unwrap();
        state.children.push(child);
        state.cache.invalidate();
    }
    instance.layer_refresh_padding()?;
    Ok(())
}

// Same original styleable row for inflation and Theme.resolveAttributes. The
// materialized row owns only TypedArray values, never a retained Theme/Resources cache.
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
pub(crate) fn resolve_row(name:&str,names:&[&str],values:&[u32],theme:super::super::DrawableThemeRef<'_>)
    ->Result<XmlNode,DrawableError>{
    let mut attributes=names.iter().filter_map(|name|framework_attribute_id(name)).collect::<Vec<_>>();
    attributes.sort_unstable();attributes.dedup();
    let values=theme.resolve_attributes(values,&attributes)?;
    Ok(XmlNode{name:name.to_owned(),attrs:BTreeMap::new(),styled:values.iter().map(|v|
        (v.attribute_id(),Value::from_styled(v))).collect(),children:Vec::new(),raw_attrs:Vec::new(),
        line:0,themed_row:true})
}
pub(crate) fn update_root(shared:&Arc<Mutex<LayerState>>,node:&XmlNode,
    dimension:&mut dyn FnMut(u32,f32)->Result<f32,native_framework_resources::PackageResourcesError>)->Result<(),DrawableError>{
    let(changes,themes)=row(node,ROOT);
    let old={let mut state=shared.lock().unwrap();state.changing_configurations|=changes;
        std::mem::replace(&mut state.theme_attrs,themes)};drop(old);
    let mut names=ROOT.iter().filter_map(|name|framework_attribute_id(name).map(|id|(id,*name)))
        .collect::<Vec<_>>();names.sort_unstable_by_key(|v|v.0);
    for(_,name)in names{let value=gradient_attribute(node,name);if value.data_type==0{continue;}
        match name{
            "opacity"=>{let old=shared.lock().unwrap().opacity_override;let v=ta::get_int(value,old)?;
                shared.lock().unwrap().opacity_override=v;},
            "autoMirrored"=>{let old=shared.lock().unwrap().auto_mirrored;let v=ta::get_boolean(value,old)?;
                shared.lock().unwrap().auto_mirrored=v;},
            "paddingMode"=>{let old=shared.lock().unwrap().padding_mode;let v=ta::get_int(value,old)?;
                shared.lock().unwrap().padding_mode=v;},
            _=>{let index=match name{"paddingLeft"=>0,"paddingTop"=>1,"paddingRight"=>2,
                "paddingBottom"=>3,"paddingStart"=>4,_=>5};
                let old=shared.lock().unwrap().padding[index];
                let v=ta::get_dimension_pixel_offset(value,old,&mut *dimension)?;
                shared.lock().unwrap().padding[index]=v;}
        }
    }Ok(())
}
#[cfg(any(feature = "owner_abi", native_framework_libcore))]
pub(crate) fn update_item(shared:&Arc<Mutex<LayerState>>,index:usize,node:&XmlNode,
    theme:super::super::DrawableThemeRef<'_>)->Result<Option<native_framework_resources::ResolvedResourceValue>,DrawableError>{
    let(changes,themes)=row(node,ITEM);
    let old={let mut state=shared.lock().unwrap();state.children_configurations|=changes;
        std::mem::replace(&mut state.children[index].theme_attrs,themes)};drop(old);
    let mut names=ITEM.iter().filter_map(|name|framework_attribute_id(name).map(|id|(id,*name)))
        .collect::<Vec<_>>();names.sort_unstable_by_key(|v|v.0);
    for(_,name)in names{if name=="drawable"{continue;}let value=gradient_attribute(node,name);
        if value.data_type==0{continue;}
        if let Some(slot)=["left","top","right","bottom","start","end"].iter().position(|v|*v==name){
            let old=shared.lock().unwrap().children[index].insets[slot];
            let v=ta::get_dimension_pixel_offset(value,old,|u,v|theme.apply_dimension(u,v))?;
            shared.lock().unwrap().children[index].insets[slot]=v;
        }else{match name{
            "width"|"height"=>{let old={let state=shared.lock().unwrap();let row=&state.children[index];
                if name=="width"{row.width}else{row.height}};
                let v=ta::get_dimension_pixel_size(value,old,|u,v|theme.apply_dimension(u,v))?;
                let mut state=shared.lock().unwrap();if name=="width"{state.children[index].width=v;}
                    else{state.children[index].height=v;}},
            "gravity"=>{let old=shared.lock().unwrap().children[index].gravity;
                let v=ta::get_int(value,old)?;shared.lock().unwrap().children[index].gravity=v;},
            "id"=>{if let Some(v)=framework_attribute_id(name).and_then(|id|node.styled.get(&id)){
                if v.resource_id!=0{shared.lock().unwrap().children[index].id=v.resource_id as i32;}}},
            _=>unreachable!(),
        }}
    }
    if gradient_attribute(node,"drawable").data_type==0{return Ok(None);}
    Ok(framework_attribute_id("drawable").and_then(|id|node.styled.get(&id))
        .and_then(|value|value.source.as_ref()).map(|value|value.as_resolved_value()))
}
