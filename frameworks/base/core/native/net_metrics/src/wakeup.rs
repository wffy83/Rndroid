// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original WakeupEvent and WakeupStats fields. MacAddress remains its actual owner object.
#[cfg(native_framework_libcore)]
use crate::native_system_clock_client;
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use crate::native_sparse_int_array::SparseIntArray;
/// Original per-packet record, not a surrogate MacAddress/network authority.
#[derive(Default)]
pub struct WakeupEvent{
    /// Original nullable interface String.
    pub iface:Option<Vec<u16>>,
    /// Original Linux uid, zero before assignment.
    pub uid:i32,
    /// Original Ethernet protocol field.
    pub ethertype:i32,
    /// Same canonical nullable MacAddress object; never a byte-array fake object.
    pub dst_hw_addr:Option<SharedReference>,
    /// Original nullable source IP text.
    pub src_ip:Option<Vec<u16>>,
    /// Original nullable destination IP text.
    pub dst_ip:Option<Vec<u16>>,
    /// Original next-header field.
    pub ip_next_header:i32,
    /// Original source port.
    pub src_port:i32,
    /// Original destination port.
    pub dst_port:i32,
    /// Original wall-clock milliseconds.
    pub timestamp_ms:i64,
}
/// One original per-interface aggregation object, stored in Netd's same ArrayMap.
pub struct WakeupStats{
    /// Original elapsedRealtime field initializer.
    pub creation_time_ms:i64,
    /// Same original interface String value.
    pub iface:Option<Vec<u16>>,
    /// Original all-packet counter.
    pub total_wakeups:i64,
    /// Original root uid counter.
    pub root_wakeups:i64,
    /// Original system uid counter.
    pub system_wakeups:i64,
    /// Original non-application uid counter.
    pub non_application_wakeups:i64,
    /// Original application uid counter.
    pub application_wakeups:i64,
    /// Original uid=-1 counter.
    pub no_uid_wakeups:i64,
    /// Original durationSec, zero until updateDuration.
    pub duration_sec:i64,
    /// Original L2 unicast counter.
    pub l2_unicast:i64,
    /// Original L2 multicast counter.
    pub l2_multicast:i64,
    /// Original L2 broadcast counter.
    pub l2_broadcast:i64,
    /// Same original Ethernet SparseIntArray.
    pub ethertypes:SparseIntArray,
    /// Same original next-header SparseIntArray.
    pub next_headers:SparseIntArray,
}
impl WakeupStats{
    /// Original clock and two default-capacity arrays precede the ctor's iface assignment.
    pub fn new(iface:Option<Vec<u16>>)->Result<Self,CallbackFailure>{
        let creation_time_ms=native_system_clock_client::elapsed_realtime();
        let ethertypes=SparseIntArray::try_new()?;
        let next_headers=SparseIntArray::try_new()?;
        Ok(Self{creation_time_ms,iface,total_wakeups:0,root_wakeups:0,system_wakeups:0,
            non_application_wakeups:0,application_wakeups:0,no_uid_wakeups:0,duration_sec:0,
            l2_unicast:0,l2_multicast:0,l2_broadcast:0,ethertypes,next_headers})
    }
    /// Original duration update uses the same field, not a cached wall clock.
    pub fn update_duration(&mut self){self.duration_sec=native_system_clock_client::elapsed_realtime()
        .wrapping_sub(self.creation_time_ms)/1000;}
    /// Original counters and SparseIntArray updates. The same canonical MAC
    /// receiver is read by its real owner's getAddressType operation.
    pub fn count_event(&mut self,event:&WakeupEvent,
        get_address_type:&dyn Fn(&Reference)->Result<i32,CallbackFailure>)->Result<(),CallbackFailure>{
        self.total_wakeups=self.total_wakeups.wrapping_add(1);
        let counter=match event.uid{0=>&mut self.root_wakeups,1000=>&mut self.system_wakeups,
            -1=>&mut self.no_uid_wakeups,value if value>=10000=>&mut self.application_wakeups,
            _=>&mut self.non_application_wakeups};
        *counter=counter.wrapping_add(1);
        if let Some(mac)=&event.dst_hw_addr{let counter=match get_address_type(mac.as_reference())?{
            1=>Some(&mut self.l2_unicast),2=>Some(&mut self.l2_multicast),3=>Some(&mut self.l2_broadcast),_=>None};
            if let Some(counter)=counter{*counter=counter.wrapping_add(1);}}
        let count=self.ethertypes.get(event.ethertype,0).wrapping_add(1);
        self.ethertypes.put(event.ethertype,count)?;
        if event.ip_next_header>=0{let count=self.next_headers.get(event.ip_next_header,0).wrapping_add(1);
            self.next_headers.put(event.ip_next_header,count)?;}
        Ok(())
    }
}
