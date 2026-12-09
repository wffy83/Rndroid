// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original nullable getNetworkCapabilities query on this manager's same CS Binder.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;

impl ConnectivityManager{
    fn network_capabilities(&self,network:Option<&Network>)
        ->Result<Option<NetworkCapabilities>,ConnectivityRequestError>{
        // Original evaluates network, same Context op-package, then attribution
        // before entering the service. No Application substitution or cache.
        let package=self.op_package_name().map_err(ConnectivityRequestError::Binder)?;
        let attribution=self.attribution_tag();
        if let Some(local)=&self.local{
            return unsafe{(local.table::<ConnectivityManagerLocal>().get_network_capabilities)(
                local.context(),network,&package,attribution.as_deref())}.map_err(ConnectivityRequestError::Binder);
        }
        let descriptor=DESCRIPTOR.to_utf16_vec();
        let reply=proxy::transact_with_descriptor(&self.service,&descriptor,16,0,true,|mut parcel|{
            parcel.write(&i32::from(network.is_some()))?;
            if let Some(network)=network{network.write_to_parcel(&mut parcel)?;}
            parcel.write(&package)?;parcel.write(&attribution)
        }).map_err(ConnectivityRequestError::Binder)?;
        let reply=reply.parcel.expect("synchronous original getNetworkCapabilities reply");
        let input=reply.borrowed_ref();proxy::read_exception(input).map_err(ConnectivityRequestError::Binder)?;
        let present=input.read::<i32>().map_err(|error|ConnectivityRequestError::Binder(error.into()))?;
        if present==0{Ok(None)}else{NetworkCapabilities::read_from_parcel(input)
            .map(Some).map_err(ConnectivityRequestError::Value)}
    }
}
/// Original nullable ConnectivityManager.getNetworkCapabilities and RemoteException catch.
/// # Safety
/// Manager/network are live references from their actual issuers. The collector
/// synchronously retains an escaping result and never unwinds. Output is unread on CF.
// API: M:android.net.ConnectivityManager#getNetworkCapabilities(android.net.Network)
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_manager_get_network_capabilities(manager:*const c_void,
    network:*const c_void,context:*mut c_void,receive:unsafe extern "C" fn(*mut c_void,*const c_void))->*mut c_void{
    let result=(||{
        let manager=&*manager.cast::<ConnectivityManager>();
        let network=Network::retain_from_borrowed(network);
        let value=manager.network_capabilities(network.as_ref()).map_err(request_failure)?;
        receive(context,value.as_ref().map_or(std::ptr::null(),NetworkCapabilities::as_owner_reference));
        Ok(())
    })();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
