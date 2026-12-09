// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ComponentKey's immutable component/user identity. The original
//! ComponentName object remains retained, not reconstructed from a cache key.
use native_component_name_sdk::ComponentName;
use native_handler_runtime::CallbackFailure;
use std::hash::{Hash,Hasher};

#[derive(Clone)]
pub struct ComponentKey {
    pub component_name: ComponentName,
    pub user: i32,
    package: Vec<u16>,
    class: Vec<u16>,
    class_hash:i32,
}
impl ComponentKey {
    pub fn new(component:Option<ComponentName>,user:Option<i32>)->Result<Self,CallbackFailure>{
        let component=component.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let user=user.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // Same immutable ComponentName values for native map equality. These
        // are not another component allocation or a package/manifest lookup.
        // Original Arrays.hashCode(Object[]{componentName,user}), cached once
        // on this actual ComponentKey. UserHandle.hashCode is its identifier.
        let class_hash=31i32.wrapping_add(component.hash_code()?).wrapping_mul(31).wrapping_add(user);
        let package=component.package_name()?;
        let class=component.class_name()?;
        Ok(Self { component_name: component, user, package, class, class_hash })
    }
    pub fn package_name(&self)->&[u16]{&self.package}
}
impl PartialEq for ComponentKey {
    fn eq(&self,other:&Self)->bool{self.package==other.package&&self.class==other.class&&self.user==other.user}
}
impl Eq for ComponentKey {}
impl Hash for ComponentKey {
    fn hash<H:Hasher>(&self,state:&mut H){self.class_hash.hash(state);}
}
