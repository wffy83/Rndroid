// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/IntProperty.java
//   Copyright (C) 2011 The Android Open Source Project

//! frameworks/base/core/java/android/util/IntProperty.java.
use super::property::{Property, PropertyAccess, PropertyType, Name, Result};
use std::sync::Arc;
/// Actual original IntProperty subclass operations, with independent metadata overrides.
pub trait IntPropertyAccess<T: ?Sized> {
    /// Calls the original boxed getter; null remains a legal result.
    fn get(&self, object: Option<&T>) -> Result<Option<i32>>;
    /// Calls the required primitive setter directly, without boxing.
    fn set_value(&self, object: Option<&T>, value: i32) -> Result<()>;
    /// Returns the original nullable virtual name; default uses base metadata.
    fn get_name(&self, default: Option<Name>) -> Result<Option<Name>> { Ok(default) }
    /// Returns the virtual Native type declaration; default is the original boxed type.
    fn get_type(&self, default: Option<PropertyType<Option<i32>>>) -> Result<Option<PropertyType<Option<i32>>>> { Ok(default) }
    /// Calls the independent virtual read-only query; default is false.
    fn is_read_only(&self) -> Result<bool> { Ok(false) }
}
/// operations / member / same primitive-specialized override / last property.
pub struct Access<A: ?Sized>(Arc<A>);
impl<T: ?Sized, A: ?Sized + IntPropertyAccess<T>> PropertyAccess<T, Option<i32>> for Access<A> {
    /// Calls the original boxed getter; null remains a legal result.
    fn get(&self, object: Option<&T>) -> Result<Option<i32>> { self.0.get(object) }
    fn set(&self, object: Option<&T>, value: Option<i32>, _name: &dyn Fn() -> Result<Option<Name>>) -> Result<()> {
        self.0.set_value(object, value.ok_or_else(native_throwable_sdk::null_pointer_failure)?)
    }
    /// Returns the original nullable virtual name; default uses base metadata.
    fn get_name(&self, default: Option<Name>) -> Result<Option<Name>> { self.0.get_name(default) }
    /// Returns the virtual Native type declaration; default is the original boxed type.
    fn get_type(&self, default: Option<PropertyType<Option<i32>>>) -> Result<Option<PropertyType<Option<i32>>>> { self.0.get_type(default) }
    /// Calls the independent virtual read-only query; default is false.
    fn is_read_only(&self) -> Result<bool> { self.0.is_read_only() }
}
/// property / member / base metadata and same override / last property.
pub struct IntProperty<T: ?Sized, A: ?Sized = dyn IntPropertyAccess<T>> {
    property: Property<T, Option<i32>, Access<A>>,
}
impl<T: ?Sized, A: ?Sized + IntPropertyAccess<T>> IntProperty<T, A> {
    /// Constructs the original primitive Property and retains its same subclass operations.
    pub fn new(name: Option<&[u16]>, operations: Arc<A>) -> Result<Self> {
        Ok(Self { property: Property::new(Some(PropertyType::new("class java.lang.Integer")?), name,
            Arc::new(Access(operations)))? })
    }
    /// Borrows this same Property base, preserving final unboxing dispatch.
    pub fn as_property(&self) -> &Property<T, Option<i32>, Access<A>> { &self.property }
    /// Calls the original boxed getter; null remains a legal result.
    pub fn get(&self, object: Option<&T>) -> Result<Option<i32>> { self.property.get(object) }
    /// Final boxed setter: null fails while unboxing before setValue is called.
    pub fn set(&self, object: Option<&T>, value: Option<i32>) -> Result<()> { self.property.set(object, value) }
    /// Calls the required primitive setter directly, without boxing.
    pub fn set_value(&self, object: Option<&T>, value: i32) -> Result<()> { self.property.access().0.set_value(object, value) }
}
