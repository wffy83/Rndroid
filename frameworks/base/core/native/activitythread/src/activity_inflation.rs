// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same typed Activity inflation payload. Result objects own their data; code
//! residency is provided by the APP loader, not a Factory-return envelope.
use super::*;
use native_handler_runtime::CallbackFailure;
pub(super) struct ImageActivityInflation {
    pub(super) operations:crate::native_activity::inflation_abi::Inflation,
}
impl ImageActivityInflation {
    fn result(&self,present:bool,output:std::mem::MaybeUninit<native_application_abi::Reference>,
        failure:*mut c_void)->Result<Option<native_application_abi::Reference>,CallbackFailure>{
        let value=if present{Some(unsafe{output.assume_init()})}else{None};
        if !failure.is_null(){
            drop(value);
            let failure=unsafe{CallbackFailure::from_owned_handle(failure)};
            return Err(failure);
        }
        Ok(value)
    }

}
impl crate::native_activity::ActivityInflationCallbacks for ImageActivityInflation {
    fn inherited_resources(&self)->bool{self.operations.inherited_resources}
    fn inherited_theme(&self)->bool{self.operations.inherited_theme}
    fn inherited_apply_theme(&self)->bool{self.operations.inherited_apply_theme}
    fn inherited_legacy(&self)->bool{self.operations.inherited_legacy}
    unsafe fn on_create_view(&self,parent:Option<&crate::native_view::object_abi::View<'_>>,name:Option<&[u16]>,
        context:Option<&crate::native_view::object_abi::ConstructorContext>,
        attributes:Option<&native_system_resources_client::XmlParserSdkView>)
        ->Result<Option<crate::native_layout_inflater::InflatedViewReference>,CallbackFailure>{
        let mut present=false;let mut output=std::mem::MaybeUninit::uninit();
        let failure=(self.operations.factory)(self.operations.instance.as_ptr(),
            parent.map_or(std::ptr::null(),|value|value),
            name.map_or(std::ptr::null(),|name|name.as_ptr()),name.map_or(0,<[u16]>::len),
            context.map_or(std::ptr::null(),|context|(context as *const crate::native_view::object_abi::ConstructorContext).cast()),
            attributes.map_or(std::ptr::null(),|value|value),&mut present,output.as_mut_ptr());
        self.result(present,output,failure).and_then(|value|value.map(|value|
            crate::native_layout_inflater::InflatedViewReference::new(value)).transpose())
    }
    unsafe fn create_declared_view(&self, name: &[u16], context: &crate::native_view::object_abi::ConstructorContext,
        attributes: &native_system_resources_client::XmlParserSdkView)
        ->Result<Option<Option<crate::native_view::DeclaredViewResult>>,CallbackFailure>{
        let mut matched=false;let mut present=false;let mut output=std::mem::MaybeUninit::uninit();
        let failure=(self.operations.declared)(self.operations.instance.as_ptr(),name.as_ptr(),name.len(),
            std::ptr::from_ref(context).cast(),
            attributes,&mut matched,&mut present,output.as_mut_ptr());
        let result=self.result(present,output,failure)?;
        if !matched{
            if result.is_some(){return Err(ActivityThreadStartupError::from("unmatched resident declaration returned an object").into_callback_failure());}
            return Ok(None);
        }
        Ok(Some(result.map(|object|crate::native_view::DeclaredViewResult{object})))
    }
}
