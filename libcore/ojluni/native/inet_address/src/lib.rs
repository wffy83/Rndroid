// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! InetAddress's original raw-address constructors, reached by LinkProperties CREATOR.
//! These constructors never resolve a host, create a DNS cache or select a network.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::{c_void,CStr},sync::Arc};

enum Bytes{V4([u8;4]),V6{address:[u8;16],scope:i32}}
/// The original immutable Inet4Address/Inet6Address allocation with no hostname.
/// This finite constructor path does not implement DNS or interface-name constructors.
pub struct InetAddress{bytes:Bytes}
/// The actual checked constructor exception is distinct from a failure while
/// constructing it. CREATOR catches only UnknownHostException, never its OOME.
pub enum AddressFailure{
    /// Successfully constructed original UnknownHostException(String).
    UnknownHost(native_throwable_sdk::Throwable),
    /// An escaping original failure, including Throwable construction failure.
    Original(CallbackFailure),
}
impl AddressFailure{
    fn illegal_length()->Self{
        match native_throwable_sdk::exception_message(
            Some(&"addr is of illegal length".to_utf16_vec()),
            Some("java.net.UnknownHostException")){
            Ok(original)=>Self::UnknownHost(original),Err(original)=>Self::Original(original),
        }
    }
    /// Preserves the actual original Throwable when this caller does not catch it.
    pub fn into_callback_failure(self)->CallbackFailure{match self{
        Self::UnknownHost(original)=>original.into_callback_failure(),Self::Original(original)=>original,
    }}
}
impl InetAddress{
    /// Original InetAddress.getByAddress(byte[]): four bytes create Inet4Address;
    /// mapped IPv6 creates Inet4Address, other sixteen-byte values create Inet6Address.
    pub fn get_by_address(bytes:Option<&[u8]>)->Result<Arc<Self>,AddressFailure>{
        let Some(bytes)=bytes else{return Err(AddressFailure::illegal_length());};
        let bytes=match bytes.len(){
            4=>Bytes::V4(bytes.try_into().expect("checked four-byte address")),
            16=>{
                if bytes[..10].iter().all(|value|*value==0)&&bytes[10..12]==[255,255]{
                    Bytes::V4(bytes[12..].try_into().expect("four mapped bytes"))
                }else{Bytes::V6{address:bytes.try_into().expect("checked sixteen-byte address"),scope:0}}
            },
            _=>return Err(AddressFailure::illegal_length()),
        };
        Ok(Arc::new(Self{bytes}))
    }
    /// Original Inet6Address.getByAddress(null,byte[],scope): unlike the base
    /// overload this declares Inet6Address even for an IPv4-mapped spelling.
    pub fn ipv6_by_address(bytes:Option<&[u8]>,scope:i32)->Result<Arc<Self>,AddressFailure>{
        let Some(bytes)=bytes.filter(|value|value.len()==16) else{return Err(AddressFailure::illegal_length());};
        Ok(Arc::new(Self{bytes:Bytes::V6{address:bytes.try_into().expect("checked sixteen-byte address"),scope:scope.max(0)}}))
    }
    /// Original address-family fact, not a parse of a formatted string.
    pub fn is_ipv4(&self)->bool{matches!(&self.bytes,Bytes::V4(_))}
    /// Original byte value. The owner is immutable and stays borrowed throughout use.
    pub fn address(&self)->&[u8]{match &self.bytes{Bytes::V4(bytes)=>bytes,Bytes::V6{address,..}=>address}}
    /// Original Inet6Address numeric scope; zero for a nonpositive/unset scope.
    pub fn scope_id(&self)->i32{match &self.bytes{Bytes::V4(_)=>0,Bytes::V6{scope,..}=>*scope}}
    /// InetAddress.equals ignores hostname and IPv6 scope, comparing the concrete family/bytes.
    pub fn equals(&self,other:&Self)->bool{self.address()==other.address()}
    /// Original IPv4 multicast / IPv6 ff00::/8 classification.
    pub fn is_multicast(&self)->bool{match &self.bytes{
        Bytes::V4(bytes)=>(bytes[0]&0xf0)==0xe0,Bytes::V6{address,..}=>address[0]==0xff,
    }}
    /// Original LinkAddress.isIpv6ULA checks fc00::/7 on an Inet6Address.
    pub fn is_ipv6_ula(&self)->bool{matches!(&self.bytes,Bytes::V6{address,..}if(address[0]&0xfe)==0xfc)}
    /// Original Inet4Address.numericToTextFormat: unsigned decimal octets and dots.
    /// Inet6Address keeps the platform NI_NUMERICHOST conversion and scope spelling.
    pub fn host_address(&self)->Result<Vec<u16>,CallbackFailure>{
        let (bytes,scope)=match &self.bytes{
            Bytes::V4(bytes)=>return Ok(format!("{}.{}.{}.{}",bytes[0],bytes[1],bytes[2],bytes[3])
                .to_utf16_vec()),
            Bytes::V6{address,scope}=>(address,scope),
        };
        let mut host=[0 as libc::c_char;libc::NI_MAXHOST];
        let mut address:libc::sockaddr_in6=unsafe{std::mem::zeroed()};
        address.sin6_family=libc::AF_INET6 as libc::sa_family_t;
        address.sin6_addr.s6_addr = *bytes;address.sin6_scope_id = *scope as u32;
        let status=unsafe{libc::getnameinfo((&address as *const libc::sockaddr_in6).cast(),
            std::mem::size_of::<libc::sockaddr_in6>() as libc::socklen_t,
            host.as_mut_ptr(),host.len(),std::ptr::null_mut(),0,libc::NI_NUMERICHOST)};
        if status!=0{return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
            format!("NativeBoundary: original numeric getnameinfo failure {status} requires GaiException pairing"))));}
        native_core_libart::native_string_factory_owner::from_platform_c_str(
            unsafe{CStr::from_ptr(host.as_ptr())})
    }
    /// Original InetAddress.toString on the no-hostname constructor path.
    pub fn object_text(&self)->Result<Vec<u16>,CallbackFailure>{
        let mut result=vec![47];result.extend(self.host_address()?);Ok(result)
    }
    /// Same original allocation, issued only by these permanent Core constructors.
    pub fn reference(self:&Arc<Self>)->Reference{
        unsafe { Reference::from_class_parts(Arc::into_raw(self.clone()).cast(),retain,release, REFERENCE_CLASS.identity()) }
    }
    /// True typed issuer check followed by a loan of the same allocation.
    pub fn from_borrowed_reference(value:&Reference)->Option<Arc<Self>>{
        if !value.has_class(REFERENCE_CLASS.identity()){return None;}
        unsafe{retain(value.as_ptr());Some(Arc::from_raw(value.as_ptr().cast()))}
    }
}
// API: M:java.net.InetAddress#getByAddress(byte[])
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<InetAddress>());}
// API: M:java.net.InetAddress#getByAddress(byte[])
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<InetAddress>()));}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
