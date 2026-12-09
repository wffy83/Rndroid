// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original CS getNetworkCapabilities permission and same-live-agent lookup prefix.
use super::*;
use native_network_client::Network;
impl State{
    pub(super) fn network_capabilities(&self,network:Option<&Network>,package:&str,_attribution:Option<&str>)
        ->binder::Result<Option<NetworkCapabilities>>{
        self.app_ops.as_deref().ok_or_else(||missing("mAppOpsManager was null"))?
            .check_package(binder::ThreadState::get_calling_uid() as i32,package)
            .map_err(native_context_sdk::Error::into_status)?;
        self.context.enforce_calling_or_self_permission(ACCESS_NETWORK_STATE,Some("ConnectivityService"))
            .map_err(native_context_sdk::Error::into_status)?;
        // Original null/absent NAI returns null before any capability copy or
        // redaction permission check. This is the actual CS membership query,
        // never a synthetic no-network result based on the metrics cache.
        if network.map_or(false,|network|self.networks.has_net_id(network.net_id())){
            return Err(native_binder_failure_sdk::callback_failure_to_status(CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "Live NetworkAgentInfo capabilities/permission-redacted copy are not paired"))));
        }
        Ok(None)
    }
}
pub(super) unsafe fn local_network_capabilities(context:*mut c_void,network:Option<&Network>,
    package:&str,attribution:Option<&str>)->binder::Result<Option<NetworkCapabilities>>{
    let owner=(*context.cast::<LocalContext>()).owner.upgrade()
        .ok_or_else(||Status::from(StatusCode::DEAD_OBJECT))?;
    owner.network_capabilities(network,package,attribution)
}
