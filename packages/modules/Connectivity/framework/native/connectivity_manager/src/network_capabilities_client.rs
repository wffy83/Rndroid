// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Handle-only original getNetworkCapabilities API; policy stays in CS.
use super::*;
impl ConnectivityManager{
    /// Original nullable query on this Context cache's same manager and Binder.
    pub fn get_network_capabilities(&self,network:Option<&Network>)
        ->Result<Option<NetworkCapabilities>,CallbackFailure>{
        extern "C"{fn native_connectivity_manager_get_network_capabilities(manager:*const c_void,
            network:*const c_void,context:*mut c_void,
            receive:unsafe extern "C" fn(*mut c_void,*const c_void))->*mut c_void;}
        // API: M:android.net.ConnectivityManager#getNetworkCapabilities(android.net.Network)
        unsafe extern "C" fn receive(context:*mut c_void,value:*const c_void){
            *context.cast::<Option<Option<NetworkCapabilities>>>()=Some(NetworkCapabilities::retain_from_borrowed(value));
        }
        let mut output=None;
        let failure=unsafe{native_connectivity_manager_get_network_capabilities(self.0.as_ptr(),
            network.map_or(std::ptr::null(),Network::as_owner_reference),
            (&mut output as *mut Option<Option<NetworkCapabilities>>).cast(),receive)};
        if failure.is_null(){Ok(output.expect("synchronous original capabilities result"))}
        else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
    }
}
