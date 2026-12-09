// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original BaseDepthController state; Surface/Wallpaper policy stays in its
//! Framework owners. The derived controller supplies the original virtual hooks.
use crate::{launcher::Launcher,util::multi_property_factory::{Aggregator,MultiPropertyFactory,OriginalFloatPropertyTarget}};
use native_handler_runtime::CallbackFailure;
use native_surface_control_sdk::{SurfaceControl,Transaction};
use native_wallpaper_manager_client::WallpaperManagerBinding;
use std::{cell::{Cell,RefCell},rc::{Rc,Weak}};
type Result<T>=std::result::Result<T,CallbackFailure>;

pub struct BaseDepthController{
    launcher:Weak<Launcher>,max_blur_radius:i32,wallpaper:Option<WallpaperManagerBinding>,
    pub(super) properties:once_cell::unsync::OnceCell<MultiPropertyFactory>,
    depth:Cell<f32>,surface:RefCell<Option<SurfaceControl>>,
    has_content_behind:Cell<bool>,cross_window_blurs_enabled:Cell<bool>,pause_blurs:Cell<bool>,
    current_blur:Cell<i32>,in_early_wake_up:Cell<bool>,waiting_on_surface_validity:Cell<bool>,
}
impl BaseDepthController{
    pub fn new(launcher:&Rc<Launcher>)->Result<Self>{
        let max_blur_radius=launcher.resources()?.integer(crate::r::MAX_DEPTH_BLUR_RADIUS)
            .map_err(|error|error.into_callback_failure())?;
        // This is the actual incoming Launcher Context's cached service, not
        // Application/currentApplication or another WallpaperManager instance.
        let wallpaper=launcher.base.constructor_context()?.wallpaper_manager()?
            .map(|value|value.into_inward_binding());
        Ok(Self{launcher:Rc::downgrade(launcher),max_blur_radius,wallpaper,properties:once_cell::unsync::OnceCell::new(),
            depth:Cell::new(0.0),surface:RefCell::new(None),has_content_behind:Cell::new(false),
            cross_window_blurs_enabled:Cell::new(false),pause_blurs:Cell::new(false),current_blur:Cell::new(0),
            in_early_wake_up:Cell::new(false),waiting_on_surface_validity:Cell::new(false)})
    }
    pub fn initialize_properties(&self,target:Weak<dyn OriginalFloatPropertyTarget>)->Result<()>{
        let properties=MultiPropertyFactory::new_original(target,2,Aggregator::Max,0.0)?;
        self.properties.set(properties).map_err(|_|crate::boundary("same final Depth MultiPropertyFactory already initialized"))
    }
    pub fn launcher(&self)->Result<Rc<Launcher>>{self.launcher.upgrade()
        .ok_or_else(||crate::boundary("DepthController escaped its same Activity source"))}
    pub fn properties(&self)->Result<&MultiPropertyFactory>{self.properties.get().ok_or_else(native_throwable_sdk::null_pointer_failure)}
    /// Returns whether the original virtual applyDepthAndBlur must execute.
    pub fn assign_depth(&self,depth:f32)->bool{
        // Utilities.boundToRange is Math.max(min,Math.min(max,value)), including
        // Java NaN and signed-zero behavior; the original cast follows it.
        let bounded=native_java_math_sdk::max_float(0.0,native_java_math_sdk::min_float(1.0,depth));
        let quantized=(bounded*256.0)as i32 as f32/256.0;
        if native_java_float_sdk::compare(self.depth.get(),quantized)==0{return false;}
        self.depth.set(quantized);true
    }
    pub fn assign_surface(&self,surface:Option<SurfaceControl>)->bool{
        let equal=match(&*self.surface.borrow(),&surface){(None,None)=>true,
            (Some(old),Some(new))=>old.same_object(new),_=>false};
        if equal&&!self.waiting_on_surface_validity.get(){return false;}
        let old=self.surface.replace(surface);drop(old);true
    }
    pub fn set_cross_window_blurs_enabled(&self,value:bool){self.cross_window_blurs_enabled.set(value);}
    pub fn assign_has_content_behind(&self,value:bool)->bool{let old=self.has_content_behind.replace(value);old!=value}
    pub fn assign_pause_blurs(&self,value:bool)->bool{let old=self.pause_blurs.replace(value);old!=value}
    /// `false` means the original derived onInvalidSurface hook is required.
    pub fn apply(&self)->Result<bool>{
        let launcher=self.launcher()?;let depth=self.depth.get();
        let token=launcher.root_view()?.rooted()?.view().window_token()?;
        if let Some(token)=token{
            let manager=self.wallpaper.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            manager.rooted()?.set_wallpaper_zoom_out(Some(&token),depth/3.0)?;
        }
        if !super::blur_utils::supports_blurs_on_windows()?{return Ok(true);}
        let Some(surface)=self.surface.borrow().clone()else{return Ok(true);};
        if !surface.is_valid()?{self.waiting_on_surface_validity.set(true);return Ok(false);}
        self.waiting_on_surface_validity.set(false);
        let opaque = {
            let scrim = launcher.scrim_view()?.acquire_on_owner()?;
            scrim.fields().is_fully_opaque(scrim.view())?
        };
        let surface_opaque=!self.has_content_behind.get()&&opaque&&!self.pause_blurs.get();
        let blur=if !self.cross_window_blurs_enabled.get()||opaque||self.pause_blurs.get(){0}
            else{(depth*self.max_blur_radius as f32)as i32};
        self.current_blur.set(blur);
        let transaction=Transaction::new()?;
        transaction.set_background_blur_radius(Some(&surface),blur)?;
        transaction.set_opaque(Some(&surface),surface_opaque)?;
        let early=depth>0.0&&depth<1.0;
        if early&&!self.in_early_wake_up.get(){transaction.set_early_wakeup_start()?;self.in_early_wake_up.set(true);}
        else if !early&&self.in_early_wake_up.get(){transaction.set_early_wakeup_end()?;self.in_early_wake_up.set(false);}
        if let Some(root)=launcher.root_view()?.rooted()?.view().root_surface_control()?{
            unsafe { root.apply_transaction_on_draw(&transaction) }?;
        }
        Ok(true)
    }
}
