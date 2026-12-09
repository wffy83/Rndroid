// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original NetworkStackConstants address fields reached by RouteInfo.
//! One original owner initializes ALL, ANY4, ANY6 in order. A failed suffix
//! retains its completed fields and the same first CF; access never retries.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{InetAddress,AddressFailure};
use native_handler_runtime::CallbackFailure;
use once_cell::sync::Lazy;
use std::sync::Arc;
type Result<T>=std::result::Result<T,CallbackFailure>;

// The successful representation needs no unchecked Option extraction. Failure
// fields retain the exact original initialization prefix, even though no getter
// may publish it after another address field failed. This finite holder does
// not model Java loader/EIIE/NCDFE state or change other owners' lazy policies.
enum AddressStatics {
    Ready { _ipv4_all:Arc<InetAddress>, ipv4_any:Arc<InetAddress>, ipv6_any:Arc<InetAddress> },
    Failed { _ipv4_all:Option<Arc<InetAddress>>, _ipv4_any:Option<Arc<InetAddress>>,
        _ipv6_any:Option<Arc<InetAddress>>, failure:CallbackFailure },
}
fn make_address(bytes:&[u8],message:&str)->Result<Arc<InetAddress>> {
    match InetAddress::get_by_address(Some(bytes)) {
        Ok(address)=>Ok(address),
        Err(AddressFailure::UnknownHost(_caught))=>Err(native_throwable_sdk::illegal_argument_message(
            Some(&message.to_utf16_vec()))),
        Err(AddressFailure::Original(original))=>Err(original),
    }
}
static ADDRESSES:Lazy<AddressStatics>=Lazy::new(|| {
    let all=match make_address(&[0xff;4],"addr must be 4 bytes: this should never happen") {
        Ok(address)=>address,Err(failure)=>return AddressStatics::Failed {
            _ipv4_all:None,_ipv4_any:None,_ipv6_any:None,failure },
    };
    let any4=match make_address(&[0;4],"addr must be 4 bytes: this should never happen") {
        Ok(address)=>address,Err(failure)=>return AddressStatics::Failed {
            _ipv4_all:Some(all),_ipv4_any:None,_ipv6_any:None,failure },
    };
    let any6=match make_address(&[0;16],"addr must be 16 bytes: this should never happen") {
        Ok(address)=>address,Err(failure)=>return AddressStatics::Failed {
            _ipv4_all:Some(all),_ipv4_any:Some(any4),_ipv6_any:None,failure },
    };
    AddressStatics::Ready { _ipv4_all:all,ipv4_any:any4,ipv6_any:any6 }
});
/// Same original NetworkStackConstants.IPV4_ADDR_ANY object, after the complete
/// shared initialization. A failure returns the same CF and never a partial field.
pub fn ipv4_addr_any()->Result<Arc<InetAddress>> {
    match &*ADDRESSES { AddressStatics::Ready { ipv4_any,.. }=>Ok(ipv4_any.clone()),
        AddressStatics::Failed { failure,.. }=>Err(failure.clone()) }
}
/// Same original NetworkStackConstants.IPV6_ADDR_ANY object and initialization.
pub fn ipv6_addr_any()->Result<Arc<InetAddress>> {
    match &*ADDRESSES { AddressStatics::Ready { ipv6_any,.. }=>Ok(ipv6_any.clone()),
        AddressStatics::Failed { failure,.. }=>Err(failure.clone()) }
}
