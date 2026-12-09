// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same original NetworkRequest's canonical key and complete virtual hash.
use super::*;
use native_application_abi::Reference;

/// Constructor-issued declaring metadata for an original Core HashMap operation.
pub struct OriginalRequestKey{
    /// Same complete NetworkRequest allocation, not a request-ID proxy.
    pub object:Reference,
    /// This operation's virtual hash, before Core HashMap spreading.
    pub hash_code:i32,
    /// Actual NetworkRequest.equals, checking the stored operand's issuer first.
    pub equals:unsafe extern "C" fn(*const c_void,*const Reference,*mut bool)->*mut c_void,
}
fn java_string(value:&str)->i32{
    value.encode_utf16().fold(0i32,|hash,unit|hash.wrapping_mul(31).wrapping_add(i32::from(unit)))
}
fn list_hash(values:impl Iterator<Item=i32>)->i32{
    values.fold(1i32,|hash,value|hash.wrapping_mul(31).wrapping_add(value))
}
pub(super) fn capabilities_equal(a:&Capabilities,b:&Capabilities)->bool{
    let same_uids=||match (&a.uids,&b.uids){(None,None)=>true,
        (Some(a),Some(b))=>a.len()==b.len()&&a.iter().all(|uid|b.contains(uid)),_=>false};
    a.capabilities==b.capabilities&&a.forbidden==b.forbidden&&a.transports==b.transports
        &&a.up==b.up&&a.down==b.down&&a.signal==b.signal&&same_uids()
        &&a.allowed==b.allowed&&a.ssid==b.ssid&&a.owner==b.owner
        &&a.private_dns_broken==b.private_dns_broken&&a.requestor==b.requestor&&a.package==b.package
        &&a.administrators==b.administrators&&a.subscriptions==b.subscriptions
        &&a.underlying==b.underlying&&a.enterprise==b.enterprise
}
fn capabilities_hash(caps:&Capabilities)->i32{
    let pair_hash=|bits:u64,lo:i32,hi:i32|(bits as i32).wrapping_mul(lo)
        .wrapping_add(((bits>>32)as i32).wrapping_mul(hi));
    let uid_hash=caps.uids.as_ref().map_or(0,|uids|uids.iter().fold(0i32,|hash,uid|hash.wrapping_add(
        uid.map_or(0,|(start,stop)|17i32.wrapping_mul(31).wrapping_add(start).wrapping_mul(31).wrapping_add(stop)))));
    let allowed=caps.allowed.iter().fold(0i32,|hash,value|hash.wrapping_add(*value));
    let subscriptions=caps.subscriptions.iter().fold(0i32,|hash,value|hash.wrapping_add(*value));
    // Specifier/TransportInfo are genuinely null in this owner's admitted
    // payloads; their CREATOR rejects non-null unsupported issuers, not hash0.
    let terms=[pair_hash(caps.capabilities,1,3),pair_hash(caps.forbidden,5,7),
        pair_hash(caps.transports,11,13),caps.up.wrapping_mul(17),caps.down.wrapping_mul(19),
        caps.signal.wrapping_mul(29),caps.owner.wrapping_mul(31),uid_hash.wrapping_mul(37),
        allowed.wrapping_mul(41),caps.ssid.as_deref().map_or(0,java_string).wrapping_mul(43),
        (if caps.private_dns_broken{1231i32}else{1237i32}).wrapping_mul(53),
        caps.requestor.wrapping_mul(59),caps.package.as_deref().map_or(0,java_string).wrapping_mul(61),
        list_hash(caps.administrators.iter().copied()).wrapping_mul(67),subscriptions.wrapping_mul(71),
        caps.underlying.as_ref().map_or(0,|networks|list_hash(networks.iter()
            .map(|network|network.map_or(0,|id|id.wrapping_mul(11))))).wrapping_mul(73),
        caps.enterprise.wrapping_mul(79)];
    terms.into_iter().fold(0i32,i32::wrapping_add)
}
/// Same original owner metadata for Core's non-Comparable resident-key path.
/// # Safety
/// Request is a live pointer issued by this original NetworkRequest SDK/CREATOR;
/// the caller keeps its input lease through metadata acquisition and the call.
pub unsafe fn original_request_key(request:*const c_void)->OriginalRequestKey{
    let actual=&*request.cast::<Request>();
    let caps=actual.caps.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let hash_code=list_hash([actual.id,actual.legacy,capabilities_hash(&caps),actual.kind.identity_hash].into_iter());
    drop(caps);
    native_network_request_retain(request);
    OriginalRequestKey{object:unsafe { Reference::from_class_parts(request,native_network_request_retain,native_network_request_release, native_application_abi::ReferenceClass::CONNECTIVITY_NETWORK_REQUEST) },
        hash_code,equals:request_equals}
}
// API: M:java.lang.Object#equals(Object)
unsafe extern "C" fn request_equals(data:*const c_void,other:*const Reference,out:*mut bool)->*mut c_void{
    let equal=other.as_ref().filter(|other|!other.as_ptr().is_null()
        &&other.has_class(native_application_abi::ReferenceClass::CONNECTIVITY_NETWORK_REQUEST))
        .map_or(false,|other|native_network_request_equals(data,other.as_ptr()));
    out.write(equal);std::ptr::null_mut()
}
