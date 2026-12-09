// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original MultiPropertyFactory's same target, fixed property array and cache.
//! This finite View specialization shares the original algorithm within the
//! Launcher image; it does not create another animation/property runtime.
use native_handler_runtime::CallbackFailure;
use native_view_client::{View,ViewWeak};
use std::{cell::Cell,rc::Weak};

/// Original FloatProperty<T> dispatch for the same non-View target. The factory
/// keeps only its inward target; the actual enclosing field/callback roots it.
pub trait OriginalFloatPropertyTarget{unsafe fn set_original_property(&self,value:f32)->Result<(),CallbackFailure>;}
enum Target{View(ViewWeak),Original(Weak<dyn OriginalFloatPropertyTarget>)}

#[derive(Clone,Copy)]
pub enum Property{Alpha,TranslationX,TranslationY}
#[derive(Clone,Copy)]
pub enum Aggregator{Sum,Product,Max}
impl Aggregator{fn apply(self,left:f32,right:f32)->f32{match self{Self::Sum=>left+right,Self::Product=>left*right,Self::Max=>native_java_math_sdk::max_float(left,right)}}}
struct Entry{index:i32,default:f32,value:Cell<f32>}
pub struct MultiPropertyFactory{
    target:Target,property:Property,aggregator:Aggregator,properties:Vec<Entry>,
    aggregation_of_others:Cell<f32>,last_index_set:Cell<i32>,
}
impl MultiPropertyFactory{
    /// Only original nonnegative fixed array sizes are selected by these
    /// constructors. Default values do not apply a View property in the ctor.
    pub fn new(target:ViewWeak,property:Property,count:usize,aggregator:Aggregator,default:f32)
        ->Result<Self,CallbackFailure>{
        Self::new_target(Target::View(target),property,count,aggregator,default)
    }
    fn new_target(target:Target,property:Property,count:usize,aggregator:Aggregator,default:f32)
        ->Result<Self,CallbackFailure>{
        let mut properties=Vec::new();properties.try_reserve_exact(count)
            .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        for index in 0..count{properties.push(Entry{index:index as i32,default,value:Cell::new(default)});}
        Ok(Self{target,property,aggregator,properties,aggregation_of_others:Cell::new(0.0),last_index_set:Cell::new(-1)})
    }
    pub fn new_original(target:Weak<dyn OriginalFloatPropertyTarget>,count:usize,aggregator:Aggregator,default:f32)
        ->Result<Self,CallbackFailure>{
        Self::new_target(Target::Original(target),Property::Alpha,count,aggregator,default)
    }
    fn entry(&self,index:i32)->Result<&Entry,CallbackFailure>{
        self.properties.get(index as usize).ok_or_else(||native_throwable_sdk::array_index_out_of_bounds_message(None))
    }
    pub fn value(&self,index:i32)->Result<f32,CallbackFailure>{Ok(self.entry(index)?.value.get())}
    /// Original array/cache update before apply, including its failure prefix.
    /// Shared by independent roots and the proven synchronous field-loan path.
    pub(super) fn prepare_value(&self,index:i32,value:f32)->Result<f32,CallbackFailure>{
        let property=self.entry(index)?;
        if self.last_index_set.get()!=property.index{
            self.aggregation_of_others.set(property.default);
            for other in &self.properties{if other.index!=property.index{
                self.aggregation_of_others.set(self.aggregator.apply(self.aggregation_of_others.get(),other.value.get()));
            }}
            self.last_index_set.set(property.index);
        }
        let aggregated=self.aggregator.apply(self.aggregation_of_others.get(),value);
        property.value.set(value);
        Ok(aggregated)
    }
    /// Original get(index).setValue body, using the SAME array element/cache.
    /// # Safety
    /// An active complete enclosing View/source covers this inward factory.
    pub unsafe fn set_value(&self,index:i32,value:f32)->Result<(),CallbackFailure>{
        let aggregated=self.prepare_value(index,value)?;
        let target=match &self.target{
            Target::Original(target)=>return unsafe { target.upgrade()
                .ok_or_else(||crate::boundary("same original MultiPropertyFactory target retired"))?
                .set_original_property(aggregated) },
            Target::View(target)=>target.rooted()?,
        };
        self.apply_to_view(target.view(), aggregated)
    }
    /// Same original FloatProperty dispatch; no aggregation or source lookup.
    fn apply_to_view(&self,view:&View,value:f32)->Result<(),CallbackFailure>{
        match self.property{Property::Alpha=>view.set_alpha(value),
            Property::TranslationX=>view.set_translation_x(value),
            Property::TranslationY=>view.set_translation_y(value)}
    }
    pub fn target(&self)->&ViewWeak{match &self.target{Target::View(target)=>target,Target::Original(_)=>unreachable!("original View-only target getter")}}
}
