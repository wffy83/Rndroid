// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original pull/glow/spring state. The private DecelerateInterpolator and Paint have no
//! APP callbacks; the known Canvas primitive operations run under the caller's serialization.
//! Canvas restore and recording completion remain normal-return operations, never finally.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use super::*;
use native_core_oj::native_java_math as math;
use crate::native_render_node::canvas::DrawingCanvas;
const IDLE:i32=0;const PULL:i32=1;const ABSORB:i32=2;const RECEDE:i32=3;const PULL_DECAY:i32=4;
fn clock()->i64{crate::native_animation_utils::current_animation_time_millis()}
fn min4(v:[f32;4])->f32{math::min_float(math::min_float(math::min_float(v[0],v[1]),v[2]),v[3])}
fn max4(v:[f32;4])->f32{math::max_float(math::max_float(math::max_float(v[0],v[1]),v[2]),v[3])}
impl EdgeEffect{
    fn behavior(&self)->i32{
        if !crate::native_value_animator::are_animators_enabled(){-1}
        else{self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).edge_effect_type}
    }
    /// Original pull state and glow/stretch values; no invalidation or thread is introduced here.
    pub fn on_pull(&self,delta:f32,displacement:f32){
        let kind=self.behavior();if kind == -1{self.finish();return;}
        let now=clock();let mut f=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        f.target_displacement=displacement;
        if f.state==PULL_DECAY&&(now.wrapping_sub(f.start_time)as f32)<f.duration&&kind==0{return;}
        if f.state!=PULL{if kind==1{f.pull_distance=f.distance;}else{f.glow_scale_y=math::max_float(0.,f.glow_scale_y);}}
        f.state=PULL;f.start_time=now;f.duration=167.;f.pull_distance+=delta;
        if kind==1{f.pull_distance=math::min_float(1.,f.pull_distance);}
        f.distance=math::max_float(0.,f.pull_distance);f.velocity=0.;
        if f.pull_distance==0.{f.glow_scale_y=0.;f.scale_start=0.;f.glow_alpha=0.;f.alpha_start=0.;}
        else{
            f.glow_alpha=math::min_float(0.15,f.glow_alpha+math::abs_float(delta)*0.8);f.alpha_start=f.glow_alpha;
            let height=f.bounds[3].wrapping_sub(f.bounds[1]);
            let scale=(math::max_double(0.,1.-1./math::sqrt((math::abs_float(f.pull_distance)*height as f32)as f64)-0.3)/0.7)as f32;
            f.glow_scale_y=scale;f.scale_start=scale;
        }
        f.alpha_finish=f.glow_alpha;f.scale_finish=f.glow_scale_y;
        if kind==1&&f.distance==0.{f.state=IDLE;}
    }
    /// Original consumption query; disabled animation returns zero without calling finish.
    pub fn on_pull_distance(&self,delta:f32,displacement:f32)->f32{
        let kind=self.behavior();if kind == -1{return 0.;}
        let consumed={let mut f=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let final_distance=math::max_float(0.,delta+f.distance);let consumed=final_distance-f.distance;
            if consumed==0.&&f.distance==0.{return 0.;}
            if f.state!=PULL&&f.state!=PULL_DECAY&&kind==0{f.pull_distance=f.distance;f.state=PULL;}
            consumed};
        // Original onPull re-reads animator enablement. Do not reuse the earlier mode or recurse under the storage lock.
        self.on_pull(consumed,displacement);consumed
    }
    /// Original release begins decay only from pull/pull-decay, after clearing pull distance.
    pub fn on_release(&self){
        let mut f=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);f.pull_distance=0.;
        if f.state!=PULL&&f.state!=PULL_DECAY{return;}
        f.state=RECEDE;f.alpha_start=f.glow_alpha;f.scale_start=f.glow_scale_y;
        f.alpha_finish=0.;f.scale_finish=0.;f.velocity=0.;f.start_time=clock();f.duration=600.;
    }
    /// Original impact absorption, including the distinct stretch and glow velocity formulas.
    pub fn on_absorb(&self,velocity:i32){
        let kind=self.behavior();if kind!=0&&kind!=1{self.finish();return;}
        let mut f=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if kind==1{f.state=RECEDE;f.velocity=velocity as f32*13.;f.start_time=clock();}
        else{
            f.state=ABSORB;f.velocity=0.;let velocity=velocity.wrapping_abs().max(100).min(10000);
            f.start_time=clock();f.duration=0.15+velocity as f32*0.02;f.alpha_start=0.09;
            f.scale_start=math::max_float(f.glow_scale_y,0.);
            f.scale_finish=math::min_float(0.025+(velocity.wrapping_mul(velocity/100)as f32*0.00015)/2.,1.);
            f.alpha_finish=math::max_float(f.alpha_start,math::min_float(velocity.wrapping_mul(6)as f32*0.00001,0.15));
            f.target_displacement=0.5;
        }
    }
    /// Original private Paint color setter.
    pub fn set_color(&self,color:u32){self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).paint.set_color(color);}
    /// Original private Paint color query, including alpha changed by glow draw.
    pub fn color(&self)->u32{self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).paint.color()}
    /// Original nullable BlendMode and its shared enum Xfermode.
    pub fn set_blend_mode(&self,mode:Option<BlendMode>){self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).paint.set_blend_mode(mode);}
    /// Original nullable BlendMode getter on the same Paint.
    pub fn blend_mode(&self)->Option<BlendMode>{self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).paint.blend_mode()}
    /// Original float-to-int height conversion, without glow-bound substitution.
    pub fn max_height(&self)->i32{self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).height as i32}

    /// Original glow/recording-canvas stretch and the final recede frame.
    /// # Safety
    /// Same serialized UI/graphics owner and actual Canvas/Paint/node lifetimes through failure RETURN.
    /// Null is evaluated at its original use: glow updates then throws, disabled/non-recording stretch finishes.
    pub unsafe fn draw(&self,canvas:Option<&DrawingCanvas<'_>>)->Result<bool,CallbackFailure>{
        let kind=self.behavior();let mut guard=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let f=&mut *guard;
        if kind==0{
            f.update(&self.interpolator);
            let canvas=canvas.ok_or_else(native_throwable_sdk::null_pointer_failure)?;let count=canvas.save();
            let center_x=(f.bounds[0].wrapping_add(f.bounds[2])>>1)as f32;
            let center_y=f.bounds[3].wrapping_sub(f.bounds[1])as f32-f.radius;
            canvas.scale_pivot(1.,math::min_float(f.glow_scale_y,1.)*f.base_glow_scale,center_x,0.);
            let displacement=math::max_float(0.,math::min_float(f.displacement,1.))-0.5;
            let translate_x=f.bounds[2].wrapping_sub(f.bounds[0])as f32*displacement/2.;
            canvas.clip_rect(f.bounds[0]as f32,f.bounds[1]as f32,f.bounds[2]as f32,f.bounds[3]as f32);
            canvas.translate(translate_x,0.);f.paint.set_alpha((255.0*f.glow_alpha)as i32)?;
            canvas.draw_circle_with_owner_paint(center_x,center_y,f.radius,f.paint.as_borrowed_native_handle())?;
            canvas.restore_to_count(count)?;
        }else if kind==1&&canvas.map_or(false,|c|matches!(c,DrawingCanvas::Recording(_))){
            if f.state==RECEDE{f.update_spring();}
            if f.distance!=0.{
                let canvas=canvas.expect("recording Canvas branch");
                if f.tmp_matrix.is_none(){f.tmp_matrix=Some(crate::native_graphics_matrix_client::Matrix::new());f.tmp_points=Some(Box::new([[0.;2];6]));}
                let matrix=f.tmp_matrix.as_mut().expect("allocated EdgeEffect matrix");canvas.get_matrix_into(matrix)?;
                let points=f.tmp_points.as_mut().expect("allocated EdgeEffect points");
                **points=[[0.,0.],[f.width,0.],[f.width,f.height],[0.,f.height],
                    [f.width*f.displacement,0.],[f.width*f.displacement,f.height*f.distance]];
                matrix.map_points(points.as_mut());
                let node=canvas.node().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let xs=[points[0][0],points[1][0],points[2][0],points[3][0]];
                let ys=[points[0][1],points[1][1],points[2][1],points[3][1]];
                let left=node.left()as f32+min4(xs);let top=node.top()as f32+min4(ys);
                let right=node.left()as f32+max4(xs);let bottom=node.top()as f32+max4(ys);
                let x=points[5][0]-points[4][0];let width=right-left;
                let vx=damp_stretch(math::max_float(-1.,math::min_float(1.,x/width)));
                let y=points[5][1]-points[4][1];let height=bottom-top;
                let vy=damp_stretch(math::max_float(-1.,math::min_float(1.,y/height)));
                if right>left&&bottom>top&&f.width>0.&&f.height>0.&&vx.is_finite()&&vy.is_finite(){node.stretch(vx,vy,f.width,f.height);}
            }
        }else{f.state=IDLE;f.distance=0.;f.velocity=0.;}
        let last=f.state==RECEDE&&f.distance==0.&&f.velocity==0.;if last{f.state=IDLE;}
        Ok(f.state!=IDLE||last)
    }
}
impl Fields{
    fn update(&mut self,interpolator:&crate::native_interpolator_owner::SharedInterpolator){
        let time=clock();let t=math::min_float(time.wrapping_sub(self.start_time)as f32/self.duration,1.);
        let value=interpolator.get_interpolation(t);
        self.glow_alpha=self.alpha_start+(self.alpha_finish-self.alpha_start)*value;
        self.glow_scale_y=self.scale_start+(self.scale_finish-self.scale_start)*value;
        if self.state!=PULL{self.distance=self.distance_from_glow(self.glow_scale_y,self.glow_alpha);}
        self.displacement=(self.displacement+self.target_displacement)/2.;
        if t>=1.-0.001{
            match self.state{
                ABSORB|PULL=>{let pull=self.state==PULL;self.state=if pull{PULL_DECAY}else{RECEDE};
                    self.start_time=clock();self.duration=if pull{2000.}else{600.};
                    self.alpha_start=self.glow_alpha;self.scale_start=self.glow_scale_y;self.alpha_finish=0.;self.scale_finish=0.;},
                PULL_DECAY=>self.state=RECEDE,RECEDE=>self.state=IDLE,_=>{},
            }
        }
    }
    fn update_spring(&mut self){
        let time=clock();let dt=time.wrapping_sub(self.start_time)as f32/1000.;if dt<0.001{return;}self.start_time=time;
        if math::abs_float(self.velocity)<=200.&&(math::abs_float(self.distance*self.height)as f64)<8.
            &&math::signum_float(self.velocity)==-math::signum_float(self.distance){
            self.velocity=math::signum_float(self.velocity)*200.;let target=self.distance+self.velocity*dt/self.height;
            if math::signum_float(target)!=math::signum_float(self.distance){self.distance=0.;self.velocity=0.;}else{self.distance=target;}
            return;
        }
        const FREQUENCY:f64=24.657;const DAMPING:f64=0.98;
        let damped=FREQUENCY*math::sqrt(1.-DAMPING*DAMPING);
        let cos_coeff=(self.distance*self.height)as f64;
        let sin_coeff=(1./damped)*(DAMPING*FREQUENCY*self.distance as f64*self.height as f64+self.velocity as f64);
        let distance=math::pow(std::f64::consts::E,-DAMPING*FREQUENCY*dt as f64)
            *(cos_coeff*math::native_java_math_cos(damped*dt as f64)+sin_coeff*math::native_java_math_sin(damped*dt as f64));
        let velocity=distance*(-FREQUENCY)*DAMPING+math::pow(std::f64::consts::E,-DAMPING*FREQUENCY*dt as f64)
            *(-damped*cos_coeff*math::native_java_math_sin(damped*dt as f64)+damped*sin_coeff*math::native_java_math_cos(damped*dt as f64));
        self.distance=distance as f32/self.height;self.velocity=velocity as f32;
        if self.distance>1.{self.distance=1.;self.velocity=0.;}
        let displacement=(self.distance*self.height)as f64;let velocity=self.velocity as f64;
        if displacement<0.||(math::native_java_math_abs_double(velocity)<0.01&&displacement<0.001){self.distance=0.;self.velocity=0.;}
    }
    fn distance_from_glow(&self,scale:f32,alpha:f32)->f32{
        if scale>=1.{return 1.;}
        if scale>0.{let v=1./0.7/(self.glow_scale_y-1.);return v*v/self.bounds[3].wrapping_sub(self.bounds[1])as f32;}
        alpha/0.8
    }
}
fn damp_stretch(value:f32)->f32{
    let sign=if value>0.{1.}else{-1.};let overscroll=math::abs_float(value);
    let linear=0.016_f32*overscroll;let scalar=std::f64::consts::E/0.33_f32 as f64;
    let exponential=0.016_f32 as f64*(1.-math::exp((-overscroll)as f64*scalar));
    sign*(linear as f64+exponential)as f32
}
