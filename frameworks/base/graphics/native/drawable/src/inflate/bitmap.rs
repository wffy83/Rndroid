// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original BitmapDrawable and NinePatchDrawable XML and theme updates.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use super::*;
use super::super::model::decoded_image::{Local, State};
use native_framework_resources::typed_array::{self, AttributeValue};
use native_handler_runtime::CallbackFailure;
use std::sync::Mutex;

#[derive(Clone, Copy)]
enum Access<'a> {
    Resources(&'a super::super::DrawableResources),
    Theme(super::super::DrawableThemeRef<'a>),
}
impl Access<'_> {
    fn metrics_density(self) -> Result<i32, DrawableError> {
        Ok(match self {
            Self::Resources(resources)=>resources.density_metrics()?[0],
            Self::Theme(theme)=>theme.resources_density_dpi()?,
        })
    }
    fn density(self) -> Result<i32, DrawableError> {
        // Drawable.resolveDensity normalizes only its target/local-state read.
        // The preceding TypedValue density adjustment uses the raw metrics int.
        let density=self.metrics_density()?;
        Ok(if density==0 {160} else {density})
    }
    fn value(self,id:u32,density:i32)->Result<native_framework_resources::ResolvedResourceValue,DrawableError>{
        match self {Self::Resources(resources)=>resources.bitmap_value(id,density),
            Self::Theme(theme)=>theme.bitmap_value(id,density)}.map_err(DrawableError::Original)
    }
    fn decode(self,id:u32,density:Option<i32>,padding:Option<&mut [i32;4]>)
        ->Result<Arc<crate::native_bitmap::Bitmap>,CallbackFailure>{
        match self {Self::Resources(resources)=>resources.decode_bitmap(id,density,padding),
            Self::Theme(theme)=>theme.decode_bitmap(id,density,padding)}
    }
    fn color(self,value:&native_framework_resources::ResolvedResourceValue)->Result<ColorStateList,DrawableError>{
        match self {Self::Resources(resources)=>resources.load_color(value),
            Self::Theme(theme)=>theme.load_color(value)}.map_err(DrawableError::Resource)
    }
}

struct Row<'a> { node:&'a XmlNode, ids:Vec<u32>, values:Vec<AttributeValue> }
impl<'a> Row<'a> {
    fn new(node:&'a XmlNode)->Self {
        let mut ids=attribute_names_for_tag(&node.name).iter()
            .filter_map(|name|framework_attribute_id(name)).collect::<Vec<_>>();
        ids.sort_unstable();ids.dedup();
        let values=ids.iter().map(|id|node.styled.get(id).map_or_else(AttributeValue::default,|value|
            AttributeValue {data_type:u32::from(value.data_type),data:value.data,
                native_configurations:value.changing_configurations})).collect();
        Self{node,ids,values}
    }
    fn index(&self,name:&str)->usize {
        let id=framework_attribute_id(name).expect("original image drawable styleable");
        self.ids.binary_search(&id).expect("same original styleable row")
    }
    fn value(&self,name:&str)->AttributeValue {self.values[self.index(name)]}
    fn source(&self,name:&str)->Option<&Value>{self.node.styled.get(&self.ids[self.index(name)])}
    fn resource_id(&self, name: &str) -> u32 {
        // getResourceId uses the resource ID slot, including after extractThemeAttrs.
        if self.value(name).data_type == 0 { 0 }
        else { self.source(name).map_or(0, |value| value.resource_id) }
    }
    fn boolean(&self,name:&str,default:bool)->Result<bool,DrawableError>{
        Ok(typed_array::get_boolean(self.value(name),default)?)
    }
    fn int(&self,name:&str,default:i32)->Result<i32,DrawableError>{
        Ok(typed_array::get_int(self.value(name),default)?)
    }
}
fn parser_position(xml:&CompiledResourceXml)->Result<Vec<u16>,DrawableError>{
    // This concrete XmlBlock's None is ERROR_NULL_DOCUMENT, not a nullable
    // String result. Preserve XmlBlock.Parser.getLineNumber's actual NPE.
    xml.position_description().ok_or_else(||DrawableError::Original(
        native_throwable_sdk::null_pointer_message(Some(&"Null document".to_utf16_vec()))))
}
fn invalid_source(position:&mut dyn FnMut()->Result<Vec<u16>,DrawableError>, reason: &str)
    -> Result<(), DrawableError> {
    let mut message=position()?;
    message.extend(reason.encode_utf16());
    let original=wrappers::xml_exception(&message)?;
    Err(DrawableError::Parser(original.into_callback_failure()))
}
const BAD_BITMAP_SOURCE: &str = ": <bitmap> requires a valid 'src' attribute";
fn paint_flags(paint:&Arc<Mutex<crate::native_graphics_paint::Paint>>)->u32{
    let paint=paint.lock().unwrap();
    // Same serialized resident Paint; no new client ABI or copied flags state.
    unsafe{crate::native_graphics_paint::flags(paint.as_borrowed_native_handle())}
}

fn update(shared:&Arc<Mutex<State>>,node:&XmlNode,access:Access<'_>,density:i32,
    current:&dyn Fn()->Arc<Mutex<State>>,invalidate:&mut dyn FnMut()->Result<(),CallbackFailure>,
    position:&mut dyn FnMut()->Result<Vec<u16>,DrawableError>)->Result<(),DrawableError>{
    let mut row=Row::new(node);
    shared.lock().unwrap().configurations|=typed_array::changing_configurations(&row.values);
    let attrs=typed_array::extract_theme_attrs(&mut row.values).map(Arc::from);
    let retired=std::mem::replace(&mut shared.lock().unwrap().theme_attrs,attrs);drop(retired);
    shared.lock().unwrap().source_density_override=density;
    shared.lock().unwrap().target_density=access.density()?;
    let source_id = row.resource_id("src");
    if source_id!=0 {
        let value=access.value(source_id,density)?;
        let mut source_density=i32::from(value.density());
        if density>0&&source_density>0&&source_density!=0xffff {
            source_density=if source_density==density {access.metrics_density()?}
                else {source_density.wrapping_mul(access.metrics_density()?)/density};
        }
        let image_density=if source_density==0 {160}
            else if source_density==0xffff {0}else{source_density};
        let bitmap=match access.decode(source_id,Some(image_density),None){
            Ok(bitmap)=>Some(bitmap),
            Err(original) if native_throwable_sdk::is_exception(&original)=>None,
            Err(original)=>return Err(DrawableError::Original(original)),
        };
        let Some(bitmap)=bitmap else{return invalid_source(position, BAD_BITMAP_SOURCE);};
        let retired=std::mem::replace(&mut shared.lock().unwrap().bitmap,Some(bitmap));drop(retired);
    }
    let bitmap=shared.lock().unwrap().bitmap.clone();
    let default_mipmap=match bitmap{Some(bitmap)=>bitmap.has_mipmap()?,None=>false};
    let mipmap=row.boolean("mipMap",default_mipmap)?;
    // setMipMap is a receiver setter: callbacks may replace its state. Fetch the
    // current state at this setter's original point; retain the captured update state above.
    let bitmap=current().lock().unwrap().bitmap.clone();
    if let Some(bitmap)=bitmap{bitmap.set_has_mipmap(mipmap)?;invalidate()?;}
    let mirrored=shared.lock().unwrap().auto_mirrored;
    let mirrored=row.boolean("autoMirrored",mirrored)?;
    shared.lock().unwrap().auto_mirrored=mirrored;
    let alpha=shared.lock().unwrap().base_alpha;
    let alpha=typed_array::get_float(row.value("alpha"),alpha)?;
    shared.lock().unwrap().base_alpha=alpha;
    let mode=row.int("tintMode",-1)?;
    if mode!=-1{shared.lock().unwrap().blend_mode=super::super::parse_blend_mode(mode,Some(5));}
    if row.value("tint").data_type!=0 {
        let value=row.source("tint").and_then(|value|value.source.as_ref())
            .ok_or_else(||node.error("BitmapDrawable tint has no original TypedArray value"))?;
        let color=access.color(&value.as_resolved_value())?;
        let retired=std::mem::replace(&mut shared.lock().unwrap().tint,Some(color));drop(retired);
    }
    // Original final Paint reads the receiver field after setMipMap's callback;
    // the earlier captured BitmapState remains authoritative only for its own fields.
    let paint=current().lock().unwrap().paint.clone().expect("original BitmapState Paint");
    let antialias=row.boolean("antialias",paint_flags(&paint)&1!=0)?;
    paint.lock().unwrap().set_anti_alias(antialias);
    let filter=row.boolean("filter",paint_flags(&paint)&2!=0)?;
    paint.lock().unwrap().set_filter_bitmap(filter);
    let dither=row.boolean("dither",paint_flags(&paint)&4!=0)?;
    paint.lock().unwrap().set_dither(dither);
    let gravity=shared.lock().unwrap().gravity;
    let gravity=row.int("gravity",gravity)?;
    let state=current();
    let changed={let mut state=state.lock().unwrap();let changed=state.gravity!=gravity;
        if changed{state.gravity=gravity;}changed};
    if changed{invalidate()?;}
    // The selected default icon has no tiled shader. Keep genuinely unpaired
    // positive tile modes explicit after the completed original setter prefix.
    for name in ["tileMode","tileModeX","tileModeY"]{
        let mode=row.int(name,-2)?;
        if (0..=2).contains(&mode){return Err(DrawableError::Invalid(
            "BitmapDrawable tiled BitmapShader draw is not paired".to_owned()));}
    }
    Ok(())
}

fn update_nine_patch(shared: &Arc<Mutex<State>>, node: &XmlNode, access: Access<'_>,
    position: &mut dyn FnMut() -> Result<Vec<u16>, DrawableError>) -> Result<(), DrawableError> {
    let mut row = Row::new(node);
    let configurations = typed_array::changing_configurations(&row.values);
    let attrs = typed_array::extract_theme_attrs(&mut row.values).map(Arc::from);
    {
        let mut state = shared.lock().unwrap();
        state.configurations |= configurations;
        state.theme_attrs = attrs;
        state.dither = row.boolean("dither", state.dither)?;
    }
    let source_id = row.resource_id("src");
    if source_id != 0 {
        let mut padding = [0; 4];
        let bitmap = match access.decode(source_id, None, Some(&mut padding)) {
            Ok(bitmap) => bitmap,
            Err(failure) if native_throwable_sdk::has_catch_membership(&failure,
                native_throwable_text_abi::CatchMembership::IOException) => {
                return invalid_source(position, ": <nine-patch> requires a valid src attribute");
            }
            Err(failure) => return Err(DrawableError::Original(failure)),
        };
        let Some(chunk) = bitmap.nine_patch_chunk() else {
            return invalid_source(position, ": <nine-patch> requires a valid 9-patch source image");
        };
        let patch = Arc::new(crate::native_nine_patch::NinePatch::new(
            Some(bitmap.clone()), Some(chunk.as_slice()), None)?);
        shared.lock().unwrap().set_patch(bitmap, patch, padding);
    }
    {
        let mut state = shared.lock().unwrap();
        state.auto_mirrored = row.boolean("autoMirrored", state.auto_mirrored)?;
        state.base_alpha = typed_array::get_float(row.value("alpha"), state.base_alpha)?;
        let mode = row.int("tintMode", -1)?;
        if mode != -1 { state.blend_mode = super::super::parse_blend_mode(mode, Some(5)); }
    }
    if row.value("tint").data_type != 0 {
        let value = row.source("tint").and_then(|value| value.source.as_ref())
            .ok_or_else(|| node.error("NinePatchDrawable tint has no original TypedArray value"))?;
        let tint = access.color(&value.as_resolved_value())?;
        let retired = shared.lock().unwrap().tint.replace(tint);
        drop(retired);
    }
    Ok(())
}

pub(super) fn inflate(authority:&Arc<super::super::DrawableResourceAuthority>,xml:&mut CompiledResourceXml,
    name:Option<String>,line:u32,density:i32,_uptime:u64)->Result<super::super::DrawableInstance,DrawableError>{
    let is_patch = name.as_deref() == Some("nine-patch");
    let shared=Arc::new(Mutex::new(State::empty(is_patch)?));
    let constant=Arc::new(simple_constant(DrawableKind::NativeImage(shared.clone()),-1,-1));
    // The default drawable constructor precedes the XML superclass and subclass attributes.
    let mut instance=super::super::DrawableInstance::from_constant_state_without_resources(constant)?;
    // BitmapDrawable keeps its Bitmap/state, not a new strong Resources field.
    // The original Resources stays borrowed through this complete inflate call.
    instance.source_density_override=density;
    let header=parse_node_header_with_styleable(xml,authority.theme.as_ref(),name.clone(),line,Some(&["visible"]))?;
    let visible=header.styled.get(&framework_attribute_id("visible").unwrap())
        .map_or_else(AttributeValue::default,|value|AttributeValue{data_type:u32::from(value.data_type),
            data:value.data,native_configurations:value.changing_configurations});
    instance.visible=typed_array::get_boolean(visible,true)?;
    let attributes = attribute_names_for_tag(name.as_deref().unwrap_or_default());
    let node=parse_node_header_with_styleable(xml,authority.theme.as_ref(),name,line,Some(attributes))?;
    let resources=authority.color_resources.as_ref().ok_or_else(||node.error(
        "Image drawable has no original Resources wrapper"))?;
    let access=Access::Resources(resources);
    if is_patch {
        update_nine_patch(&shared, &node, access, &mut || parser_position(xml))?;
        instance.image_local = Some(Local::new(&shared, Some(access.density()?))?);
        return Ok(instance);
    }
    let current=||shared.clone();
    // This newly constructed, unpublished drawable has no callback. applyTheme
    // below uses the actual allocated receiver's failable synchronous callback.
    update(&shared,&node,access,density,&current,&mut||Ok(()),
        &mut||parser_position(xml))?;
    let row=shared.lock().unwrap().theme_attrs.clone();
    let ids=Row::new(&node).ids;
    let src=ids.binary_search(&framework_attribute_id("src").unwrap()).unwrap();
    if shared.lock().unwrap().bitmap.is_none()&&row.as_ref().map_or(true,|row|row[src]==0){
        invalid_source(&mut||parser_position(xml), BAD_BITMAP_SOURCE)?;
    }
    // Original normal suffix follows verification and the obtain/recycle interval.
    instance.image_local=Some(Local::new(&shared,Some(access.density()?))?);
    Ok(instance)
}

fn theme_failure(error:DrawableError)->DrawableError{
    let DrawableError::Parser(failure)=error else{return error;};
    let original=failure.uncaught().expect("same original XmlPullParserException");
    let cause=native_throwable_print_abi::Cause{context:original.error.payload,
        release:original.error.destroy,describe:original.error.describe,
        print_stack:original.print_stack,readout:original.readout};
    let outer=match native_throwable_sdk::runtime_exception_cause_checked(cause){
        Ok(outer)=>outer,Err(original)=>return DrawableError::Original(original)};
    // This is the fresh Core error above; no readout has escaped its owner.
    let outer=match unsafe{super::super::suppress_native_diagnostic_trace(outer)}{
        Ok(outer)=>outer,Err(original)=>return original};
    DrawableError::Original(outer.into_callback_failure())
}

pub(crate) fn apply_theme(parent:&Mutex<super::super::DrawableInstance>,theme:super::super::DrawableThemeRef<'_>)
    ->Result<(),DrawableError>{
    // The caller retains the exact original owner throughout this synchronous call.
    let receiver=unsafe{super::super::owner_abi::borrow_instance((parent as *const Mutex<super::super::DrawableInstance>).cast())};
    let current=||{
        let instance=parent.lock().unwrap();
        let DrawableKind::NativeImage(shared)=&instance.constant.kind else{unreachable!()};shared.clone()
    };
    let shared=current();
    let (is_patch, attrs) = {
        let state = shared.lock().unwrap();
        (state.is_patch, state.theme_attrs.clone())
    };
    let access = Access::Theme(theme);
    if let Some(attrs)=attrs{
        let name = if is_patch { "nine-patch" } else { "bitmap" };
        let node=resolve_theme_row(name,&attrs,theme)?;
        let mut position = || Ok("<internal>".to_utf16_vec());
        if is_patch {
            update_nine_patch(&shared, &node, access, &mut position).map_err(theme_failure)?;
        } else {
            let density=shared.lock().unwrap().source_density_override;
            update(&shared,&node,access,density,&current,
                &mut||receiver.invalidate_self(),&mut position).map_err(theme_failure)?;
        }
    }
    // Same captured BitmapState, followed by the original contained tint callback.
    let tint=shared.lock().unwrap().tint.clone();
    if let Some(tint)=tint{
        if tint.can_apply_theme(){
            let tint=theme.obtain_color(&tint)?;
            let retired=std::mem::replace(&mut shared.lock().unwrap().tint,Some(tint));drop(retired);
        }
    }
    // updateLocalState reads the receiver's current field after all prior callbacks.
    if is_patch {
        let dither = shared.lock().unwrap().dither;
        if dither {
            receiver.set_dither(true).map_err(DrawableError::Original)?;
        }
        let target = access.density()?;
        let current = current();
        let state = current.lock().unwrap().clone();
        let mut instance = parent.lock().unwrap();
        let states = instance.state_values();
        return instance.image_local.as_mut().expect("NinePatchDrawable local state")
            .update(&current, &state, Some(target), states.as_deref());
    }
    let local=Local::new(&current(),Some(access.density()?))?;
    let retired=parent.lock().unwrap().image_local.replace(local);drop(retired);
    Ok(())
}
