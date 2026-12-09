// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SplineOverScroller transitions; no per-call motion state or new owner.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
fn clock()->i64 { crate::native_animation_utils::current_animation_time_millis() }
fn deceleration(velocity:i32)->f32 { if velocity>0 {-2000.} else {2000.} }
fn table(values:&[f32;101],index:i32)->Result<f32,CallbackFailure> {
    values.get(index as usize).copied().ok_or_else(||native_throwable_sdk::array_index_out_of_bounds(index))
}
impl SplineOverScroller {
    pub(super) fn new(read_density: &mut impl FnMut() -> Result<f32, CallbackFailure>)
        -> Result<Self, CallbackFailure> {
        Lazy::force(&SPLINES);Lazy::force(&DECELERATION_RATE);
        let ppi = read_density()? * 160.0_f32;
        Ok(Self{start:0,current_position:0,final_position:0,velocity:0,current_velocity:0.,
            deceleration:0.,start_time:0,duration:0,spline_duration:0,spline_distance:0,finished:true,
            over:0,friction:0.015,state:0,physical_coefficient:9.80665_f32*39.37_f32*ppi*0.84_f32})
    }
    pub(super) fn start_scroll(&mut self,start:i32,distance:i32,duration:i32) {
        self.finished=false;self.current_position=start;self.start=start;
        self.final_position=start.wrapping_add(distance);self.start_time=clock();self.duration=duration;
        self.deceleration=0.;self.velocity=0;
    }
    pub(super) fn finish(&mut self) { self.current_position=self.final_position;self.finished=true; }
    pub(super) fn set_final_position(&mut self, position: i32) {
        self.final_position = position;
        self.spline_distance = position.wrapping_sub(self.start);
        self.finished = false;
    }
    pub(super) fn extend_duration(&mut self, extension: i32) {
        let elapsed = clock().wrapping_sub(self.start_time) as i32;
        self.duration = elapsed.wrapping_add(extension);
        self.spline_duration = self.duration;
        self.finished = false;
    }
    pub(super) fn springback(&mut self,start:i32,min:i32,max:i32)->bool {
        self.finished=true;self.current_position=start;self.start=start;self.final_position=start;
        self.velocity=0;self.start_time=clock();self.duration=0;
        if start<min {self.start_springback(start,min);} else if start>max {self.start_springback(start,max);}
        !self.finished
    }
    fn start_springback(&mut self,start:i32,end:i32) {
        // Original unused velocity parameter is not an additional state value.
        self.finished=false;self.state=1;self.current_position=start;self.start=start;self.final_position=end;
        let delta=start.wrapping_sub(end);self.deceleration=deceleration(delta);
        self.velocity=delta.wrapping_neg();self.over=delta.wrapping_abs();
        self.duration=(1000.0*math::sqrt(-2.0*delta as f64/self.deceleration as f64))as i32;
    }
    fn spline_deceleration(&self,velocity:i32)->f64 {
        ((0.35_f32*velocity.wrapping_abs()as f32/(self.friction*self.physical_coefficient))as f64).ln()
    }
    pub(super) fn spline_distance_for(&self,velocity:i32)->f64 {
        let logarithm=self.spline_deceleration(velocity);let minus_one=*DECELERATION_RATE as f64-1.;
        (self.friction*self.physical_coefficient)as f64*math::exp(*DECELERATION_RATE as f64/minus_one*logarithm)
    }
    fn spline_duration_for(&self,velocity:i32)->i32 {
        let logarithm=self.spline_deceleration(velocity);let minus_one=*DECELERATION_RATE as f64-1.;
        (1000.*math::exp(logarithm/minus_one))as i32
    }
    fn adjust_duration(&mut self,start:i32,old_final:i32,new_final:i32)->Result<(),CallbackFailure> {
        let old_distance=old_final.wrapping_sub(start);let new_distance=new_final.wrapping_sub(start);
        let x=(new_distance as f32/old_distance as f32).abs();let index=(100.*x)as i32;
        if index<100 {
            let low=index as f32/100.;let high=index.wrapping_add(1)as f32/100.;
            let low_time=table(&SPLINES.time,index)?;let high_time=table(&SPLINES.time,index.wrapping_add(1))?;
            let coefficient=low_time+(x-low)/(high-low)*(high_time-low_time);
            self.duration=(self.duration as f32*coefficient)as i32;
        }Ok(())
    }
    pub(super) fn fling(&mut self,start:i32,velocity:i32,min:i32,max:i32,over:i32)->Result<(),CallbackFailure> {
        self.over=over;self.finished=false;self.velocity=velocity;self.current_velocity=velocity as f32;
        self.duration=0;self.spline_duration=0;self.start_time=clock();self.current_position=start;self.start=start;
        if start>max||start<min {return self.start_after_edge(start,min,max,velocity);}
        self.state=0;let mut distance=0.;
        if velocity!=0 {self.duration=self.spline_duration_for(velocity);self.spline_duration=self.duration;distance=self.spline_distance_for(velocity);}
        self.spline_distance=(distance*java_signum(velocity as f32)as f64)as i32;
        self.final_position=start.wrapping_add(self.spline_distance);
        if self.final_position<min {self.adjust_duration(self.start,self.final_position,min)?;self.final_position=min;}
        if self.final_position>max {self.adjust_duration(self.start,self.final_position,max)?;self.final_position=max;}
        Ok(())
    }
    fn fit_on_bounce_curve(&mut self,start:i32,end:i32,velocity:i32) {
        let apex_duration=velocity.wrapping_neg()as f32/self.deceleration;
        let squared=velocity as f32*velocity as f32;
        let apex_distance=squared/2./self.deceleration.abs();let edge_distance=end.wrapping_sub(start).wrapping_abs()as f32;
        let duration=math::sqrt(2.*(apex_distance+edge_distance)as f64/self.deceleration.abs()as f64)as f32;
        self.start_time=self.start_time.wrapping_sub((1000.0_f32*(duration-apex_duration))as i32 as i64);
        self.current_position=end;self.start=end;self.velocity=(-self.deceleration*duration)as i32;
    }
    fn start_bounce_after_edge(&mut self,start:i32,end:i32,velocity:i32) {
        self.deceleration=deceleration(if velocity==0 {start.wrapping_sub(end)} else {velocity});
        self.fit_on_bounce_curve(start,end,velocity);self.on_edge_reached();
    }
    fn start_after_edge(&mut self,start:i32,min:i32,max:i32,velocity:i32)->Result<(),CallbackFailure> {
        if start>min&&start<max {
            crate::native_log_output::error_nullable(crate::native_log_output::MAIN,Some(&"OverScroller".to_utf16_vec()),
                Some(&"startAfterEdge called from a valid position".to_utf16_vec()))?;
            self.finished=true;return Ok(());
        }
        let positive=start>max;let edge=if positive {max} else {min};let over=start.wrapping_sub(edge);
        if over.wrapping_mul(velocity)>=0 {self.start_bounce_after_edge(start,edge,velocity);}
        else if self.spline_distance_for(velocity)>over.wrapping_abs()as f64 {
            self.fling(start,velocity,if positive {min} else {start},if positive {start} else {max},self.over)?;
        }else {self.start_springback(start,edge);}
        Ok(())
    }
    pub(super) fn notify_edge_reached(&mut self, start: i32, end: i32, over: i32) -> Result<(), CallbackFailure> {
        if self.state == 0 {
            self.over = over;
            self.start_time = clock();
            self.start_after_edge(start, end, end, self.current_velocity as i32)?;
        }
        Ok(())
    }

    fn on_edge_reached(&mut self) {
        let squared=self.velocity as f32*self.velocity as f32;
        let mut distance=squared/(2.*self.deceleration.abs());let sign=java_signum(self.velocity as f32);
        if distance>self.over as f32 {self.deceleration=-sign*squared/(2.*self.over as f32);distance=self.over as f32;}
        self.over=distance as i32;self.state=2;
        self.final_position=self.start.wrapping_add((if self.velocity>0 {distance} else {-distance})as i32);
        self.duration=((1000.0_f32*self.velocity as f32/self.deceleration)as i32).wrapping_neg();
    }
    pub(super) fn continue_when_finished(&mut self)->Result<bool,CallbackFailure> {
        match self.state {
            0=>{if self.duration>=self.spline_duration {return Ok(false);}
                self.current_position=self.final_position;self.start=self.final_position;
                self.velocity=self.current_velocity as i32;self.deceleration=deceleration(self.velocity);
                self.start_time=self.start_time.wrapping_add(self.duration as i64);self.on_edge_reached();},
            2=>{self.start_time=self.start_time.wrapping_add(self.duration as i64);self.start_springback(self.final_position,self.start);},
            1=>return Ok(false),_=>{},
        }
        self.update()?;Ok(true)
    }
    pub(super) fn update(&mut self)->Result<bool,CallbackFailure> {
        let elapsed=clock().wrapping_sub(self.start_time);
        if elapsed==0 {return Ok(self.duration>0);}
        if elapsed>self.duration as i64 {return Ok(false);}
        let distance=match self.state {
            0=>{
                let t=elapsed as f32/self.spline_duration as f32;let index=(100.*t)as i32;
                let mut distance=1.;let mut velocity=0.;
                if index<100 {
                    let low=index as f32/100.;let high=index.wrapping_add(1)as f32/100.;
                    let low_distance=table(&SPLINES.position,index)?;let high_distance=table(&SPLINES.position,index.wrapping_add(1))?;
                    velocity=(high_distance-low_distance)/(high-low);distance=low_distance+(t-low)*velocity;
                }
                self.current_velocity=velocity*self.spline_distance as f32/self.spline_duration as f32*1000.;
                (distance*self.spline_distance as f32)as f64
            },
            2=>{let t=elapsed as f32/1000.;self.current_velocity=self.velocity as f32+self.deceleration*t;
                (self.velocity as f32*t+self.deceleration*t*t/2.)as f64},
            1=>{let t=elapsed as f32/self.duration as f32;let t2=t*t;let sign=java_signum(self.velocity as f32);
                self.current_velocity=sign*self.over as f32*6.*(-t+t2);
                (sign*self.over as f32*(3.*t2-2.*t*t2))as f64},
            _=>0.,
        };
        self.current_position=self.start.wrapping_add(math::round_double(distance)as i32);Ok(true)
    }
}
