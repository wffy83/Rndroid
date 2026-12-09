// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AdaptiveIconDrawable.inflate and DrawableInflater's selected
//! declaring child. Live declaring objects are never moved out of their Arc.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use super::*;
use native_framework_resources::typed_array::{self,AttributeValue};

fn numeric(value:Option<&Value>)->AttributeValue{
    value.map_or_else(AttributeValue::default,|value|AttributeValue{
        data_type:u32::from(value.data_type),data:value.data,native_configurations:value.changing_configurations})
}
fn selected<'a>(node:&'a XmlNode,name:&str)->Option<&'a Value>{
    framework_attribute_id(name).and_then(|id|node.styled.get(&id))
}
pub(super) fn inflate(authority:&Arc<super::super::DrawableResourceAuthority>,xml:&mut CompiledResourceXml,
    name:Option<String>,line:u32,density:i32,stack:&mut Vec<u32>,uptime:u64)
    ->Result<super::super::DrawableInstance,DrawableError>{
    // Original no-arg ctor uses null Resources, including mask/currentApplication.
    let mut instance=super::super::DrawableInstance::new_adaptive()?;
    instance.authority=Some(authority.clone());instance.source_density_override=density;
    let header=parse_node_header_with_styleable(xml,authority.theme.as_ref(),name,line,Some(&["visible"]))?;
    instance.visible=typed_array::get_boolean(numeric(selected(&header,"visible")),true)?;
    let state=instance.adaptive_state();
    let current_density=match authority.color_resources.as_ref(){
        Some(resources)=>resources.density_metrics()?[0],None=>authority.resources.density_dpi(),
    };
    let current_density=if current_density==0{160}else{current_density};
    {
        let mut state=state.lock().unwrap();state.density=current_density;
        state.source_density_override=density;state.source_drawable_id=xml.source_resource_id();
        for child in &mut state.children{child.density=current_density;}
    }
    let inner_depth=xml.depth()?.wrapping_add(1);
    loop{
        let event=xml.next_event()?;let depth=xml.depth()?;
        if event.kind==CompiledXmlEventKind::EndDocument||
            (event.kind==CompiledXmlEventKind::EndTag&&depth<inner_depth){break;}
        if event.kind!=CompiledXmlEventKind::StartTag||depth>inner_depth{continue;}
        let index=match event.name.as_deref(){Some("background")=>0,Some("foreground")=>1,
            Some("monochrome")=>2,_=>continue};
        let row=parse_node_header_with_styleable(xml,authority.theme.as_ref(),event.name,
            event.line_number,Some(&["drawable"]))?;
        let drawable_value=selected(&row,"drawable");
        let mut values=[numeric(drawable_value)];
        state.lock().unwrap().children_configurations|=typed_array::changing_configurations(&values);
        let theme_attrs=typed_array::extract_theme_attrs(&mut values).map(Arc::from);
        let mut drawable=if values[0].data_type==0{None}else{
            let value=drawable_value.and_then(|value|value.source.as_ref()).ok_or_else(||
                row.error("Adaptive layer drawable has no original TypedArray value"))?;
            let resolved=value.as_resolved_value();
            let handle = if let Some(resources) = &authority.color_resources {
                resources.load_drawable(&resolved, density, uptime)?
            } else {
                super::load_system_drawable(&resolved, density as u16, uptime)?
            };
            // Retain the same allocation, including declaring state and callback identity.
            handle.map(super::super::owner_abi::into_shared_instance)
        };
        if drawable.is_none()&&theme_attrs.is_none(){
            let event=loop{let event=xml.next_event()?;
                if event.kind!=CompiledXmlEventKind::Text{break event;}};
            if event.kind!=CompiledXmlEventKind::StartTag{
                let position=xml.position_description().unwrap_or_else(||"null".to_utf16_vec());
                return Err(super::super::parser_exception(format!(
                    "{}: <foreground> or <background> tag requires a 'drawable'attribute or child tag defining a drawable",
                    String::from_utf16_lossy(&position))));
            }
            drawable=Some(inflate_live_child(authority,xml,event.name,event.line_number,density,stack,uptime)?);
        }
        instance.adaptive_attach_inflated(index,drawable,theme_attrs)?;
    }
    Ok(instance)
}
