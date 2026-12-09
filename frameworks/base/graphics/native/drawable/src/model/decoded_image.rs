// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original decoded BitmapDrawable/NinePatchDrawable states and instance fields.
//! Pixel, codec and patch algorithms remain Bitmap/HWUI/NinePatch, not the legacy renderer.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use super::*;
use crate::native_bitmap::Bitmap;
use crate::native_graphics_paint::Paint;
use native_handler_runtime::CallbackFailure;
use crate::native_render_node::canvas::DrawingCanvas;
use crate::native_canvas::BaseCanvas;

#[derive(Clone)]
pub(crate) struct State {
    pub bitmap:Option<Arc<Bitmap>>,
    pub patch:Option<Arc<crate::native_nine_patch::NinePatch>>,
    pub is_patch: bool,
    pub dither: bool,
    pub padding:Option<Insets>,
    pub optical:Insets,
    // BitmapState.mPaint is shared by newDrawable; NinePatchDrawable.mPaint is
    // instead nullable instance state. Do not merge these ownership contracts.
    pub paint:Option<Arc<Mutex<Paint>>>,
    pub tint:Option<ColorStateList>,
    pub blend_mode:Option<i32>,
    pub auto_mirrored:bool,
    pub base_alpha:f32,
    pub configurations:u32,
    pub gravity:i32,
    pub target_density:i32,
    pub theme_attrs:Option<Arc<[u32]>>,
    pub source_density_override:i32,
}
impl fmt::Debug for State {
    fn fmt(&self,out:&mut fmt::Formatter<'_>)->fmt::Result {
        out.debug_struct(if self.is_patch{"NinePatchState"}else{"BitmapState"})
            .field("padding",&self.padding).field("optical",&self.optical)
            .field("configurations",&self.configurations).finish_non_exhaustive()
    }
}
impl State {
    pub(crate) fn new(bitmap:Arc<Bitmap>,padding:Option<[i32;4]>) ->Result<Self,DrawableError> {
        let chunk=bitmap.nine_patch_chunk();
        let patch=match chunk.as_ref().filter(|chunk|
            crate::native_nine_patch::NinePatch::is_nine_patch_chunk(Some(chunk.as_slice()))) {
            Some(chunk)=>Some(Arc::new(crate::native_nine_patch::NinePatch::new(
                Some(bitmap.clone()),Some(chunk.as_slice()),None)?)),
            None=>None,
        };
        let mut state = Self::empty(patch.is_some())?;
        let optical=bitmap.nine_patch_insets().map_or(Insets::default(),|insets|edges(insets.optical));
        state.bitmap = Some(bitmap);
        state.patch = patch;
        state.padding = padding.map(edges);
        state.optical = optical;
        Ok(state)
    }
    // Explicit BitmapDrawable(Bitmap) does not inspect the bitmap's patch chunk.
    pub(crate) fn bitmap(bitmap:Option<Arc<Bitmap>>)->Result<Self,DrawableError>{
        let mut state = Self::empty(false)?;
        state.bitmap = bitmap;
        Ok(state)
    }
    pub(crate) fn empty(is_patch: bool) -> Result<Self, DrawableError> {
        let paint = if is_patch { None } else { Some(Arc::new(Mutex::new(Paint::new(0x02|0x04)?))) };
        Ok(Self{bitmap:None,patch:None,is_patch,dither:false,padding:None,optical:Insets::default(),paint,tint:None,
            blend_mode:Some(5),auto_mirrored:false,base_alpha:1.,configurations:0,gravity:119,target_density:160,theme_attrs:None,source_density_override:0})
    }
    pub(crate) fn set_patch(&mut self, bitmap: Arc<Bitmap>, patch: Arc<crate::native_nine_patch::NinePatch>,
        padding: [i32; 4]) {
        self.optical = bitmap.nine_patch_insets().map_or(Insets::default(), |insets| edges(insets.optical));
        self.padding = Some(edges(padding));
        self.patch = Some(patch);
        self.bitmap = Some(bitmap);
    }
    pub(crate) fn copied(&self)->Result<Self,DrawableError> {
        let mut copy=self.clone();
        if let Some(paint)=&self.paint {
            copy.paint=Some(Arc::new(Mutex::new(Paint::copy_of(&paint.lock().unwrap())?)));
        }
        Ok(copy)
    }
    pub(crate) fn changing_configurations(&self)->u32 {
        self.configurations|self.tint.as_ref().map_or(0,ColorStateList::changing_configurations)
    }
    pub(crate) fn can_apply_theme(&self)->bool {
        self.theme_attrs.is_some() || self.tint.as_ref().map_or(false,ColorStateList::can_apply_theme)
    }
}

pub(crate) struct Local {
    pub density:i32,
    pub width:i32,
    pub height:i32,
    pub padding:Option<Insets>,
    pub optical:Insets,
    pub outline:Option<Rect>,
    pub outline_radius:f32,
    pub paint:Option<Arc<Mutex<Paint>>>,
    pub blend_filter:Option<crate::native_graphics_color_filter::BlendModeColorFilter>,
}
fn edges(v:[i32;4])->Insets {Insets{left:v[0],top:v[1],right:v[2],bottom:v[3]}}
fn scale(pixel:i32,source:i32,target:i32)->i32 {
    if pixel==0||source==target{return pixel;}
    let value=pixel.wrapping_mul(target) as f32/source as f32;
    // Drawable.scaleFromDensity(size,isSize=true) forces a nonzero size to retain
    // its sign when a normal rounded scale would collapse it to zero.
    let rounded=native_core_oj::native_java_math::round_float(value);
    if rounded!=0 {rounded}else if pixel>0 {1}else{-1}
}
impl Local {
    pub(crate) fn new(shared:&Arc<Mutex<State>>,target:Option<i32>)->Result<Self,DrawableError> {
        let state=shared.lock().unwrap().clone();
        let mut local=Self {density:160,width:-1,height:-1,padding:None,
            optical:Insets::default(),outline:None,outline_radius:0.,
            paint:state.paint.clone(),blend_filter:None};
        if state.is_patch && state.dither { local.set_dither(true)?; }
        local.update(shared, &state, target, Some(&[]))?;
        Ok(local)
    }
    pub(crate) fn update(&mut self, shared: &Arc<Mutex<State>>, state: &State, target: Option<i32>,
        states: Option<&[u32]>) -> Result<(), DrawableError> {
        let source=state.bitmap.as_ref().map_or(0,|bitmap|bitmap.density());
        let density=match target {
            Some(0)=>160,Some(density)=>density,
            None if state.patch.is_some()=>source,None=>state.target_density,
        };
        let source=if source==0{density}else{source};
        // updateLocalState resolves density, then creates the original tint
        // filter, and only then reads/scales the bitmap's dimensions and insets.
        self.density = density;
        self.update_filter(state, states)?;
        let Some(bitmap)=state.bitmap.as_ref() else{
            if !state.is_patch {
                self.width = -1;
                self.height = -1;
                if target.is_some(){shared.lock().unwrap().target_density=density;}
            }
            return Ok(());
        };
        let scalep=|value|scale(value,source,density);
        let optical=state.optical;
        if let Some(patch) = &state.patch {
            self.optical=edges([scalep(optical.left),scalep(optical.top),scalep(optical.right),scalep(optical.bottom)]);
            self.padding=state.padding.map(|padding|edges([scalep(padding.left),scalep(padding.top),
                scalep(padding.right),scalep(padding.bottom)]));
            self.height=scalep(patch.height()?);
            self.width=scalep(patch.width()?);
            let insets=bitmap.nine_patch_insets();
            self.outline=insets.as_ref().map(|insets|crate::native_nine_patch::InsetStruct::scale_insets(
                insets.outline,density as f32/source as f32));
            self.outline_radius=insets.map_or(0.,|insets|insets.radius*density as f32/source as f32);
        }else{
            self.width=bitmap.scaled_width(density)?;
            self.height=bitmap.scaled_height(density)?;
            if target.is_some(){shared.lock().unwrap().target_density=density;}
        }
        Ok(())
    }
    fn paint(&mut self)->Result<Arc<Mutex<Paint>>,DrawableError> {
        if self.paint.is_none(){
            self.paint=Some(Arc::new(Mutex::new(Paint::new(0x01)?)));
            self.paint.as_ref().unwrap().lock().unwrap().set_dither(false);
        }
        Ok(self.paint.as_ref().unwrap().clone())
    }
    pub(crate) fn alpha(&self)->u8 {
        self.paint.as_ref().map_or(255,|paint|paint.lock().unwrap().alpha() as u8)
    }
    pub(crate) fn set_alpha(&mut self,alpha:i32,patch:bool)->Result<bool,DrawableError> {
        if self.paint.is_none()&&alpha==255{return Ok(false);}
        if !patch&&self.alpha() as i32==alpha{return Ok(false);}
        self.paint()?.lock().unwrap().set_alpha(alpha)?;
        Ok(true)
    }
    pub(crate) fn set_dither(&mut self,dither:bool)->Result<bool,DrawableError> {
        if self.paint.is_none()&&!dither{return Ok(false);}
        self.paint()?.lock().unwrap().set_dither(dither);
        Ok(true)
    }
    pub(crate) fn update_filter(&mut self,state:&State,state_set:Option<&[u32]>)
        ->Result<bool,DrawableError> {
        let Some((tint,mode))=state.tint.as_ref().zip(state.blend_mode)else{
            return Ok(self.blend_filter.take().is_some());
        };
        let color=tint.get_color_for_state(state_set,0)?;
        let changed=self.blend_filter.as_ref().map_or(true,|filter|filter.color()!=color||filter.mode()!=mode);
        if changed{self.blend_filter=Some(crate::native_graphics_color_filter::BlendModeColorFilter::new(color,mode));}
        Ok(changed)
    }
    pub(crate) fn prepare(&mut self,shared:&Arc<Mutex<State>>,bounds:Rect,rtl:bool)
        ->Result<Draw,DrawableError> {
        let state=shared.lock().unwrap().clone();
        // NinePatch applies filter before base-alpha; Bitmap does the inverse.
        let is_patch=state.is_patch;
        if !is_patch&&state.bitmap.is_none(){
            return Ok(Draw{state,bounds,mirror:false,density:self.density,
                paint:self.paint.clone(),clear_filter:false,restore_alpha:None});
        }
        let filter=self.blend_filter.clone();
        let mut clear_filter=false;
        let mut restore_alpha=None;
        if is_patch&&filter.is_some(){
            let paint=self.paint()?;
            let mut paint=paint.lock().unwrap();
            if unsafe{crate::native_graphics_paint::color_filter(paint.as_borrowed_native_handle())}.is_none(){
                unsafe{crate::native_graphics_paint::set_color_filter(paint.as_native_handle(),
                    filter.clone().map(crate::native_graphics_color_filter::ColorFilter::Blend));}
                clear_filter=true;
            }
        }
        if state.base_alpha!=1. {
            let paint=self.paint()?;
            let mut paint=paint.lock().unwrap();
            let alpha=paint.alpha();
            paint.set_alpha((alpha as f32*state.base_alpha+0.5) as i32)?;
            restore_alpha=Some(alpha);
        }
        if !is_patch&&filter.is_some(){
            let paint=self.paint()?;
            let mut paint=paint.lock().unwrap();
            if unsafe{crate::native_graphics_paint::color_filter(paint.as_borrowed_native_handle())}.is_none(){
                unsafe{crate::native_graphics_paint::set_color_filter(paint.as_native_handle(),
                    filter.map(crate::native_graphics_color_filter::ColorFilter::Blend));}
                clear_filter=true;
            }
        }
        let bounds=if is_patch{bounds}else{
            let [left,top,right,bottom]=crate::native_view_gravity::apply(state.gravity,self.width,self.height,
                [bounds.left,bounds.top,bounds.right,bounds.bottom],rtl);
            Rect{left,top,right,bottom}
        };
        Ok(Draw {state,bounds,mirror:shared.lock().unwrap().auto_mirrored&&rtl,density:self.density,
            paint:self.paint.clone(),clear_filter,restore_alpha})
    }
}
pub(crate) struct Draw {
    state:State,bounds:Rect,mirror:bool,density:i32,
    paint:Option<Arc<Mutex<Paint>>>,clear_filter:bool,restore_alpha:Option<i32>,
}
impl Draw {
    pub(crate) unsafe fn draw(self,canvas:&DrawingCanvas<'_>)->Result<(),CallbackFailure> {
        let Some(bitmap)=self.state.bitmap.as_ref() else {
            return if self.state.is_patch { Err(native_throwable_sdk::null_pointer_failure()) } else { Ok(()) };
        };
        let paint=self.paint.as_ref().map_or(std::ptr::null(),|paint|
            paint.lock().unwrap().as_borrowed_native_handle());
        let mut bounds=self.bounds;
        let mut restore=None;
        if let Some(patch)=&self.state.patch {
            let source=bitmap.density();
            if canvas.canvas_density()==0&&source!=0 {
                restore=Some(canvas.save());
                let scale=self.density as f32/source as f32;
                canvas.translate(bounds.left as f32,bounds.top as f32);
                canvas.scale(scale,scale);
                canvas.translate(-(bounds.left as f32),-(bounds.top as f32));
                bounds.right=bounds.left.wrapping_add(native_core_oj::native_java_math::round_float(
                    self.bounds.width() as f32/scale));
                bounds.bottom=bounds.top.wrapping_add(native_core_oj::native_java_math::round_float(
                    self.bounds.height() as f32/scale));
            }
            if self.mirror {
                if restore.is_none(){restore=Some(canvas.save());}
                let cx=bounds.left.wrapping_add(bounds.right)as f32/2.;
                let cy=bounds.top.wrapping_add(bounds.bottom)as f32/2.;
                canvas.translate(cx,cy);canvas.scale(-1.,1.);canvas.translate(-cx,-cy);
            }
            canvas.draw_patch_with_owner_paint(Some(patch.as_ref()),Some([
                bounds.left as f32,bounds.top as f32,bounds.right as f32,bounds.bottom as f32]),paint)?;
        }else{
            if self.mirror {
                restore=Some(canvas.save());
                canvas.translate(bounds.width() as f32,0.);canvas.scale(-1.,1.);
            }
            #[cfg(not(native_framework_libcore))]
            let bitmap = &(bitmap.clone() as crate::native_canvas::CanvasBitmap);
            canvas.draw_bitmap_rect_with_owner_paint(Some(bitmap),None,Some([
                bounds.left as f32,bounds.top as f32,bounds.right as f32,bounds.bottom as f32]),paint)?;
        }
        // These are original normal-only suffixes, not a new finally which would
        // hide the original draw failure or undo the committed Paint prefix.
        if let Some(count)=restore{
            if self.state.patch.is_some(){canvas.restore_to_count(count)?;}
            else{canvas.restore()?;}
        }
        if self.clear_filter {
            let mut paint=self.paint.as_ref().unwrap().lock().unwrap();
            crate::native_graphics_paint::set_color_filter(paint.as_native_handle(),None);
        }
        if let Some(alpha)=self.restore_alpha{self.paint.as_ref().unwrap().lock().unwrap().set_alpha(alpha)?;}
        Ok(())
    }
}
