// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original MultiScalePropertyFactory and its per-index View scale properties.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use native_view_client::View;
use std::sync::{Arc, Mutex, Weak};

struct Aggregates{minimum:f32,maximum:f32,product:f32,last_index:i32,last_aggregated:f32}
pub struct MultiScalePropertyFactory{
    name:&'static str,properties: Mutex<Vec<(i32, Arc<MultiScaleProperty>)>>,aggregates:Mutex<Aggregates>,
}
pub struct MultiScaleProperty{
    factory:Weak<MultiScalePropertyFactory>,index:i32,
    _name:Vec<u16>,value:Mutex<f32>,
}
impl MultiScalePropertyFactory{
    pub fn new(name:&'static str)->Result<Arc<Self>,CallbackFailure>{
        let properties = Mutex::new(Vec::new());
        Ok(Arc::new(Self{name,properties,aggregates:Mutex::new(Aggregates{
            minimum:0.0,maximum:0.0,product:0.0,last_index:-1,last_aggregated:1.0})}))
    }
    /// This original class-static factory and its exact property's returned
    /// references are used under the SAME Application's outer source. Native
    /// inward Weak is not a weak API result or an independent property root.
    pub fn get(self:&Arc<Self>,index:i32)->Result<Arc<MultiScaleProperty>,CallbackFailure>{
        let mut properties = lock(&self.properties);
        let position = match properties.binary_search_by_key(&index, |(key, _)| *key) {
            Ok(position) => return Ok(properties[position].1.clone()),
            Err(position) => position,
        };
        let spelling = format!("{}_{}", self.name, index).to_utf16_vec();
        let value = Arc::new(MultiScaleProperty {
            factory: Arc::downgrade(self),
            index,
            _name: spelling,
            value: Mutex::new(1.0),
        });
        properties.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        properties.insert(position, (index, value.clone()));
        Ok(value)
    }
}
impl MultiScaleProperty{
    /// Original get reads the real View scale, even if another caller bypassed
    /// this factory and changed it since the last aggregate was computed.
    pub fn get(&self,view:&View)->Result<f32,CallbackFailure>{view.scale_x()}
    pub fn set_value(&self,view:&View,new_value:f32)->Result<(),CallbackFailure>{
        let factory=self.factory.upgrade().ok_or_else(||crate::boundary("MultiScaleProperty lost its class-static factory root"))?;
        let recompute=lock(&factory.aggregates).last_index!=self.index;
        if recompute{
            // Android ArrayMap's Integer keys are ordered by signed hash. Keep
            // multiplication in that order for the same rounding.
            {
                let mut current = lock(&factory.aggregates);
                current.minimum = f32::MAX;
                current.maximum = f32::from_bits(1);
                current.product = 1.0;
            }
            let count = lock(&factory.properties).len();
            for index in 0..count {
                let other = lock(&factory.properties).get(index).map(|(_, value)| value.clone())
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if other.index!=self.index{let value=*lock(&other.value);let mut current=lock(&factory.aggregates);
                    current.minimum=native_java_math_sdk::min_float(current.minimum,value);
                    current.maximum=native_java_math_sdk::max_float(current.maximum,value);current.product*=value;}
            }
            lock(&factory.aggregates).last_index=self.index;
        }
        let aggregated={let mut current=lock(&factory.aggregates);
            let minimum=native_java_math_sdk::min_float(current.minimum,new_value);
            let maximum=native_java_math_sdk::max_float(current.maximum,new_value);
            let product=current.product*new_value;
            current.last_aggregated=native_java_math_sdk::max_float(minimum,native_java_math_sdk::min_float(product,maximum));current.last_aggregated};
        *lock(&self.value)=new_value;
        // Original apply is two ordered real View setters, not a second scale
        // field or an optimization that skips their normal failure prefixes.
        view.set_scale_x(aggregated)?;view.set_scale_y(aggregated)
    }
}
fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
