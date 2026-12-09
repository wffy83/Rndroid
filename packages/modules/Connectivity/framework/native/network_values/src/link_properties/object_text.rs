// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LinkProperties.toString, reached by Parcel's actual post-read WTF.
//! Iteration/joining remain in Core and the shared TextUtils owner; no snapshot
//! or Framework-side replacement collection is used for their algorithms.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use native_array_list_client::ResidentIterator;
use crate::{StringJoiner,JoinText};
use crate::native_text_utils::{self,JoinIterator};

fn literal(value:&'static str)->Option<JoinText>{Some(JoinText::Literal(value))}
fn string(value:Arc<Vec<u16>>)->Option<JoinText>{Some(JoinText::String(value))}
fn own(value:Vec<u16>)->Option<JoinText>{string(Arc::new(value))}
fn joiner(delimiter:&'static str,prefix:&'static str,suffix:&'static str)->StringJoiner{
    StringJoiner::new(JoinText::Literal(delimiter),JoinText::Literal(prefix),JoinText::Literal(suffix))
}
struct ListIterator{iterator:ResidentIterator,render:fn(&Reference)->Result<Vec<u16>>}
impl JoinIterator for ListIterator{
    fn has_next(&mut self)->Result<bool>{self.iterator.has_next()}
    fn next_text(&mut self)->Result<Option<Vec<u16>>>{
        let loan=unsafe{self.iterator.next_resident()?};
        loan.map(|loan|(self.render)(loan.as_reference())).transpose()
    }
}
fn list_text(list:&ResidentArrayList,render:fn(&Reference)->Result<Vec<u16>>)->Result<Arc<Vec<u16>>>{
    native_text_utils::join_iterable(Some(&[44]),||Ok(ListIterator{iterator:list.iterator()?,render}))
}
fn address(value:&Reference)->Result<Vec<u16>>{
    InetAddress::from_borrowed_reference(value).ok_or_else(invalid_member)?.object_text()
}
fn link(value:&Reference)->Result<Vec<u16>>{
    LinkAddress::from_borrowed_reference(value).ok_or_else(invalid_member)?.object_text()
}
fn route(value:&Reference)->Result<Vec<u16>>{
    RouteInfo::from_borrowed_reference(value).ok_or_else(invalid_member)?.object_text()
}
impl LinkProperties{
    /// Original same-value formatter, with real iterator/CME/formatter failures.
    /// No network state, route management or sensitive-field filtering occurs.
    pub fn object_text(&self)->Result<Arc<Vec<u16>>>{
        let mut result=joiner(" ","{","}");
        if let Some(iface)=self.interface_name(){result.add(literal("InterfaceName:"))?;result.add(Some(JoinText::String(iface)))?;}
        result.add(literal("LinkAddresses: ["))?;
        if self.link_addresses.size()?!=0{result.add(string(list_text(&self.link_addresses,link)?))?;}
        result.add(literal("]"))?;
        result.add(literal("DnsAddresses: ["))?;
        if self.dnses.size()?!=0{result.add(string(list_text(&self.dnses,address)?))?;}
        result.add(literal("]"))?;
        let use_private_dns=self.fields().use_private_dns;
        if use_private_dns{result.add(literal("UsePrivateDns: true"))?;}
        let name=self.fields().private_dns_name.clone();
        if let Some(name)=name{result.add(literal("PrivateDnsServerName:"))?;result.add(Some(JoinText::String(name)))?;}
        if self.pcscfs.size()?!=0{
            result.add(literal("PcscfAddresses: ["))?;result.add(string(list_text(&self.pcscfs,address)?))?;result.add(literal("]"))?;
        }
        if self.validated_dnses.size()?!=0{
            let mut validated=joiner(",","ValidatedPrivateDnsAddresses: [","]");let iterator=self.validated_dnses.iterator()?;
            while iterator.has_next()?{
                let loan=unsafe{iterator.next_resident()?}.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let address=InetAddress::from_borrowed_reference(loan.as_reference()).ok_or_else(invalid_member)?;
                validated.add(own(address.host_address()?))?;
            }
            result.add(string(validated.text()?))?;
        }
        result.add(literal("Domains:"))?;let domains=self.fields().domains.clone();result.add(domains.map(JoinText::String))?;
        result.add(literal("MTU:"))?;let mtu=self.fields().mtu;result.add(own(mtu.to_string().to_utf16_vec()))?;
        let wake_on_lan=self.fields().wake_on_lan;
        if wake_on_lan{result.add(literal("WakeOnLanSupported: true"))?;}
        let dhcp=self.fields().dhcp.clone();if let Some(dhcp)=dhcp{result.add(literal("ServerAddress:"))?;result.add(own(dhcp.object_text()?))?;}
        let uri=self.fields().captive_portal_url.clone();if let Some(uri)=uri{
            let mut text="CaptivePortalApiUrl: ".to_utf16_vec();text.extend(uri.spelling());result.add(own(text))?;
        }
        let captive=self.fields().captive_portal_data.clone();if let Some(captive)=captive{
            let mut text="CaptivePortalData: ".to_utf16_vec();text.extend(captive.object_text());result.add(own(text))?;
        }
        let tcp=self.fields().tcp_buffer_sizes.clone();if let Some(tcp)=tcp{result.add(literal("TcpBufferSizes:"))?;result.add(Some(JoinText::String(tcp)))?;}
        result.add(literal("Routes: ["))?;let routes=self.fields().routes.clone();
        if routes.size()?!=0{result.add(string(list_text(&routes,route)?))?;}result.add(literal("]"))?;
        let proxy=self.fields().http_proxy.clone();if let Some(proxy)=proxy{result.add(literal("HttpProxy:"))?;result.add(own(proxy.object_text()))?;}
        let nat64=self.fields().nat64.clone();if let Some(nat64)=nat64{result.add(literal("Nat64Prefix:"))?;result.add(own(nat64.object_text()?))?;}
        if !self.stacked_links.values_is_empty(){
            let mut stacked=joiner(",","Stacked: [","]");let mut iterator=self.stacked_links.values_iterator();
            while iterator.has_next(){
                let loan=iterator.next_value()?;let child=Self::from_borrowed_reference(&loan).ok_or_else(invalid_member)?;
                let mut text="[ ".to_utf16_vec();text.extend_from_slice(&child.object_text()?);text.extend(" ]".encode_utf16());
                stacked.add(own(text))?;
            }
            result.add(string(stacked.text()?))?;
        }
        result.text()
    }
}
