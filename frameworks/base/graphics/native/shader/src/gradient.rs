// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use crate::native_color_space::HeaderColor;
/// Original three gradient constructor state families. This is only their
/// immutable parameter shape; their actual algorithms are SkGradientShader.
pub enum GradientGeometry {
    /// LinearGradient x0/y0/x1/y1.
    Linear([f32;4]),
    /// RadialGradient focal x/y/radius followed by end x/y/radius.
    Radial([f32;6]),
    /// SweepGradient center x/y.
    Sweep([f32;2]),
}
struct Gradient { geometry:GradientGeometry, colors:Vec<u64>, positions:Option<Vec<f32>>,
    tile:Option<i32>, space:HeaderColor }
impl Shader {
    /// Original LinearGradient's int-array overload: convertColors checks before
    /// allocation, then the same shared sRGB super constructor precedes positions.
    pub fn linear_colors(bounds:[f32;4],colors:Option<&[u32]>,positions:Option<&[f32]>,tile:Option<i32>)
        ->Result<Arc<Self>,CallbackFailure> {
        Self::int_gradient(GradientGeometry::Linear(bounds), colors, positions, tile)
    }

    /// Original RadialGradient(float,float,float,int[],float[],TileMode).
    pub fn radial_colors(center: [f32; 2], radius: f32, colors: Option<&[u32]>,
        positions: Option<&[f32]>, tile: Option<i32>) -> Result<Arc<Self>, CallbackFailure> {
        let [x, y] = center;
        Self::int_gradient(GradientGeometry::Radial([x, y, 0.0, x, y, radius]),
            colors, positions, tile)
    }

    fn int_gradient(geometry: GradientGeometry, colors: Option<&[u32]>, positions: Option<&[f32]>,
        tile: Option<i32>) -> Result<Arc<Self>, CallbackFailure> {
        let colors=colors.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if colors.len()<2 { return Err(iae("needs >= 2 number of colors")); }
        let mut copied=Vec::new();
        copied.try_reserve_exact(colors.len()).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        copied.extend(colors.iter().map(|&color|u64::from(color)<<32));
        let space=crate::native_color_space::color_space_for_id(0)?;
        space.native_instance()?;
        validate_radius(&geometry)?;
        if positions.map_or(false,|positions|positions.len()!=colors.len()) {
            return Err(iae("color and position arrays must be of equal length"));
        }
        let positions=positions.map(|positions| {
            let mut copied=Vec::new();
            copied.try_reserve_exact(positions.len()).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
            copied.extend_from_slice(positions);
            Ok::<_,CallbackFailure>(copied)
        }).transpose()?;
        Ok(Self::from_factory(Arc::new(Gradient { geometry,
            colors:copied,positions,tile,space })))
    }
    /// Original packed-color gradient constructor evaluation: array clone,
    /// detect shared ColorSpace, Shader's eager native RGB validation, radius
    /// and position-length guards, then independent position-array clone.
    pub fn gradient(geometry:GradientGeometry,colors:Option<&[u64]>,positions:Option<&[f32]>,tile:Option<i32>)
        -> Result<Arc<Self>,CallbackFailure> {
        let colors=colors.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut copied=Vec::new();
        copied.try_reserve_exact(colors.len()).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        copied.extend_from_slice(colors);
        if colors.len()<2 { return Err(iae("needs >= 2 number of colors")); }
        let space=crate::native_color_space::color_space_for_id((colors[0]&63) as i32)?;
        for &color in &colors[1..] {
            let other=crate::native_color_space::color_space_for_id((color&63) as i32)?;
            if other.id()!=space.id() { return Err(iae("All colors must be in the same ColorSpace!")); }
        }
        space.native_instance()?; // original super(ColorSpace) BEFORE radius/positions
        validate_radius(&geometry)?;
        if positions.map_or(false,|positions|positions.len()!=colors.len()) {
            return Err(iae("color and position arrays must be of equal length")); }
        let positions=positions.map(|positions| {
            let mut copied=Vec::new();
            copied.try_reserve_exact(positions.len()).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
            copied.extend_from_slice(positions);
            Ok::<_,CallbackFailure>(copied)
        }).transpose()?;
        Ok(Self::from_factory(Arc::new(Gradient { geometry,colors:copied,positions,tile,space })))
    }
}
impl ShaderFactory for Gradient {
    fn color_space(&self)->Option<&HeaderColor>{Some(&self.space)}
    unsafe fn create(&self,matrix:usize,_filter:bool,_bitmaps:&mut ShaderBitmaps)->Result<*mut c_void,CallbackFailure> {
        let tile=if matches!(&self.geometry,GradientGeometry::Sweep(_)) { 0 }
            else { self.tile.ok_or_else(native_throwable_sdk::null_pointer_failure)? };
        let native_space=self.space.native_instance()?;
        let positions=self.positions.as_ref().map_or(std::ptr::null(),|value|value.as_ptr());
        // Original convertColorLongs allocation/conversion belongs to lazy
        // native creation, not to the Java immutable-field constructor prefix.
        let mut components=Vec::new();
        components.try_reserve_exact(self.colors.len()).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        for &color in &self.colors { components.push(crate::native_color_space::components_for_long(color)); }
        let colors=components.as_ptr().cast::<f32>();
        let mut result=std::ptr::null_mut();
        let valid=match &self.geometry {
            GradientGeometry::Linear(bounds)=>native_hwui_shader_linear(matrix,bounds.as_ptr(),colors,
                self.colors.len(),positions,tile,native_space,&mut result),
            GradientGeometry::Radial(bounds)=>native_hwui_shader_radial(matrix,bounds.as_ptr(),colors,
                self.colors.len(),positions,tile,native_space,&mut result),
            GradientGeometry::Sweep(center)=>native_hwui_shader_sweep(matrix,center.as_ptr(),colors,
                self.colors.len(),positions,native_space,&mut result),
        };
        if !valid { return Err(native_throwable_sdk::illegal_argument_message(None)); }
        Ok(result)
    }
}
fn validate_radius(geometry: &GradientGeometry) -> Result<(), CallbackFailure> {
    if let GradientGeometry::Radial(bounds) = geometry {
        if bounds[2] < 0.0 { return Err(iae("starting/focal radius must be >= 0")); }
        if bounds[5] <= 0.0 { return Err(iae("ending radius must be > 0")); }
    }
    Ok(())
}

fn iae(message:&str)->CallbackFailure {
    native_throwable_sdk::illegal_argument_message(Some(&message.to_utf16_vec()))
}
extern "C" {
    // ABI-INTEROP: LinearGradient_create
    fn native_hwui_shader_linear(matrix:usize,bounds:*const f32,colors:*const f32,count:usize,positions:*const f32,
        tile:i32,space:*mut c_void,output:*mut *mut c_void)->bool;
    // ABI-INTEROP: RadialGradient_create
    fn native_hwui_shader_radial(matrix:usize,bounds:*const f32,colors:*const f32,count:usize,positions:*const f32,
        tile:i32,space:*mut c_void,output:*mut *mut c_void)->bool;
    // ABI-INTEROP: SweepGradient_create
    fn native_hwui_shader_sweep(matrix:usize,center:*const f32,colors:*const f32,count:usize,positions:*const f32,
        space:*mut c_void,output:*mut *mut c_void)->bool;
}

