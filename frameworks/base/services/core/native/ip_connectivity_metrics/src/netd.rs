// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0


//! Original NetdEventListenerService monitor, transport callback and DNS/connect/TCP state.
#[cfg(native_services_image)]
use native_framework::native_system_clock_client;
#[cfg(native_services_image)]
use native_framework::native_system_time;
#[cfg(not(native_services_image))]
use native_system_time_client as native_system_time;
#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_framework::native_log_output;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{lock,Result};
use native_application_abi::Reference;
use native_framework::{native_context_impl::NativeApplicationContext,
    native_ring_buffer::RingBuffer,native_sparse_array::{SparseArray,SparseValue},native_array_map::ArrayMap,
    native_net_metrics::{NetworkMetrics,summary_reference,netd_callback::{Callback,Event},
        netd_listener::{self,DnsEventArgs,WakeupEventArgs},
        wakeup::{WakeupEvent,WakeupStats}},
    native_context_impl::NativeContextConnectivityManager};
use native_connectivity_manager_client::{NetworkCallback,NetworkCallbackHandle};
use native_network_client::Network;
use native_framework::native_token_bucket;
use native_network_request_client::{NetworkCapabilities,NetworkRequestBuilder};
use native_core_oj::native_array_list::{ArrayList,Element};
use native_monitor_client::Monitor;
use std::{ffi::c_void,sync::{Arc,Mutex,Weak}};

struct Fields{
    networks:SparseArray<Arc<Mutex<NetworkMetrics>>>,
    snapshots:RingBuffer<Arc<Snapshot>>,
    last_snapshot:i64,
    wakeup_stats:ArrayMap<Vec<u16>,Arc<Mutex<WakeupStats>>>,
    wakeup_events:RingBuffer<Arc<WakeupEvent>>,
    callbacks:[Option<Callback>;3],
}
struct Snapshot{_time_ms:i64,stats:Arc<ArrayList>}
struct TransportFields{monitor:Monitor,capabilities:Mutex<SparseArray<NetworkCapabilities>>}
struct TransportCallback{
    // Original implicit enclosing object, represented inward until the real CM
    // registration acquires it. Neither this metadata nor its owned callback
    // handle stores an outward self root.
    owner:Mutex<Weak<NetdEventListenerService>>,
    transports:Arc<TransportFields>,
}
impl NetworkCallback for TransportCallback{
    fn acquire_source(&self)->Result<Option<Reference>>{
        let owner=lock(&self.owner).upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(Some(reference(owner)))
    }
    fn on_available(&self,_network:Network)->Result<()>{Ok(())}
    fn on_capabilities_changed(&self,network:Network,capabilities:NetworkCapabilities)->Result<()>{
        let _monitor=self.transports.monitor.enter();
        let retired=lock(&self.transports.capabilities).put(network.net_id(),capabilities)?;
        drop(retired);Ok(())
    }
    fn on_lost(&self,network:Network)->Result<()>{
        let _monitor=self.transports.monitor.enter();
        let retired=lock(&self.transports.capabilities).delete(network.net_id());
        drop(retired);Ok(())
    }
}
/// Original service allocation. The CM registration, two published authorities
/// and LocalService preserve their own real strong edges, not a new service table.
pub struct NetdEventListenerService{
    stub:netd_listener::Stub,
    monitor:Monitor,
    fields:Mutex<Fields>,
    cm:Option<NativeContextConnectivityManager>,
    connect_bucket:Arc<Mutex<native_token_bucket::TokenBucket>>,
    callback:NetworkCallbackHandle,
    transports:Arc<TransportFields>,
}
impl NetdEventListenerService{
    pub(super) fn new(context:&NativeApplicationContext)->Result<Arc<Self>>{
        // Delegating constructor arguments are evaluated before its field
        // initializers: the actual cached CM lookup is first, not deferred.
        let cm=context.connectivity_manager()?;
        // The actual generated base Stub is initialized before subclass fields.
        let body=Arc::new(NetdBinder{owner:Mutex::new(Weak::new())});
        let stub=netd_listener::Stub::new(body.clone());
        let networks=SparseArray::new();let snapshots=RingBuffer::new(48)?;
        let wakeup_stats=ArrayMap::new();let wakeup_events=RingBuffer::new(1024)?;
        let connect_bucket=Arc::new(Mutex::new(native_token_bucket::TokenBucket::full(15000,5000)?));
        let transports=Arc::new(TransportFields{monitor:Monitor::new(),capabilities:Mutex::new(SparseArray::new())});
        let inner=Arc::new(TransportCallback{owner:Mutex::new(Weak::new()),transports:transports.clone()});
        let callback=NetworkCallbackHandle::new(inner.clone());
        let owner=Arc::new(Self{stub,monitor:Monitor::new(),fields:Mutex::new(Fields{
            networks,snapshots,last_snapshot:0,wakeup_stats,wakeup_events,callbacks:[None,None,None]}),
            cm,
            connect_bucket,callback,transports});
        *lock(&inner.owner)=Arc::downgrade(&owner);
        *lock(&body.owner)=Arc::downgrade(&owner);
        let mut builder=NetworkRequestBuilder::new();builder.clear_capabilities();let request=builder.build();
        // No rollback/unregister is added to a later constructor/publication
        // failure. Accepted registration owns its actual enclosing service.
        owner.cm.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .register_network_callback(&request,&owner.callback)?;
        Ok(owner)
    }
    /// Same original INetdEventListener Stub/weak-native-peer publication.
    pub fn as_binder(&self)->Result<binder::SpIBinder>{self.stub.as_binder()}
    /// Original synchronized packet-wakeup prefix and event aggregation.
    /// Unpaired CM/BatteryStats/StatsLog reads remain explicit at their original
    /// points, not successful empty events or permission to discard packets.
    pub fn wakeup(&self,event:WakeupEventArgs<'_>)->Result<()>{
        let WakeupEventArgs{prefix,uid,ethertype,next,mac,src,dst,src_port,dst_port,time_ns}=event;
        let _monitor=self.monitor.enter();
        let prefix=prefix.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let parts=native_core_oj::native_java_lang_string::split_zero(prefix,&[58])?;
        if parts.len()!=2{
            let mut message="Prefix ".to_utf16_vec();message.extend_from_slice(prefix);
            message.extend(" required in format <nethandle>:<interface>".encode_utf16());
            return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
        }
        let handle=native_core_oj::native_long_sdk_owner::parse_long(Some(&parts[0]))?;
        let network=Network::from_network_handle(handle)?;
        let defaults=WakeupEvent::default();
        let mut event=WakeupEvent{iface:Some(parts[1].clone()),uid,ethertype,..defaults};
        event.dst_hw_addr=if mac.map_or(true,|value|value.is_empty()){
            let cm=self.cm.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let capabilities=cm.as_manager().get_network_capabilities(Some(&network))?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if capabilities.transport_bits()&(1<<1)!=0{
                native_log_output::error_record(native_log_output::MAIN,"NetdEventListenerService",
                    &format!("Empty mac address on WiFi transport, network: {}",network.net_id()));
            }
            None
        } else {
            let address = native_framework::native_mac_address::MacAddress::from_bytes(mac)?;
            Some(unsafe { native_framework::native_application_abi::SharedReference::from_owned(address.reference()) })
        };
        event.src_ip=src.map(<[u16]>::to_vec);event.dst_ip=dst.map(<[u16]>::to_vec);
        event.ip_next_header=next;event.src_port=src_port;event.dst_port=dst_port;
        event.timestamp_ms=if time_ns>0{time_ns/1000000}else{native_system_time::current_time_millis()};
        let event=Arc::new(event);
        let retired=lock(&self.fields).wakeup_events.append(Some(event.clone()));drop(retired);
        let iface=event.iface.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let found=lock(&self.fields).wakeup_stats.get(iface).cloned();
        let stats=match found{Some(stats)=>stats,None=>{
            let stats=Arc::new(Mutex::new(WakeupStats::new(Some(iface.clone()))?));
            let retired=lock(&self.fields).wakeup_stats.try_insert(iface.clone(),stats.clone())
                .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
            drop(retired);stats
        }};
        lock(&stats).count_event(&event,&|reference|{
            native_framework::native_mac_address::MacAddress::from_borrowed_reference(reference)
                .map(|address|address.address_type()).ok_or_else(||native_handler_runtime::CallbackFailure::new(
                    std::io::Error::new(std::io::ErrorKind::InvalidData,"WakeupEvent MacAddress issuer mismatch")))
        })?;
        let battery=native_framework::native_local_services::LocalService::get("android.os.BatteryStatsInternal");
        if let Some(_battery)=battery{
            let _elapsed=native_system_clock_client::elapsed_realtime().wrapping_add(event.timestamp_ms)
                .wrapping_sub(native_system_time::current_time_millis());
            let _network=network;
            return Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,"Original BatteryStatsInternal.noteCpuWakingNetworkPacket is not paired")));
        }
        let mac_text=match event.dst_hw_addr.as_ref(){
            Some(reference)=>native_framework::native_mac_address::MacAddress::from_borrowed_reference(reference.as_reference())
                .ok_or_else(||native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,"WakeupEvent MacAddress issuer mismatch")))?.object_text(),
            None=>"null".to_utf16_vec(),
        };
        native_framework::native_framework_stats_log_packet_client::packet_wakeup_occurred(
            &native_framework::native_framework_stats_log_packet_client::PacketWakeupOccurred{
                uid,interface:event.iface.as_deref(),ethertype,destination_hardware_address:&mac_text,
                source_ip:src,destination_ip:dst,ip_next_header:next,source_port:src_port,destination_port:dst_port,
            })
    }
    /// Original valid caller slots include replacement/null, never append a second listener.
    pub fn add_callback(&self,caller:i32,value:Option<Callback>)->bool{
        let _monitor=self.monitor.enter();
        if !(0..3).contains(&caller){native_log_output::error_record(native_log_output::MAIN,
            "NetdEventListenerService",&format!("Invalid caller type: {caller}"));return false;}
        let retired=std::mem::replace(&mut lock(&self.fields).callbacks[caller as usize],value);
        drop(retired);true
    }
    /// Original remove writes null in the same three-slot array under the same monitor.
    pub fn remove_callback(&self,caller:i32)->bool{self.add_callback(caller,None)}
    fn capabilities(&self,net_id:i32)->Option<NetworkCapabilities>{
        let _monitor=self.transports.monitor.enter();lock(&self.transports.capabilities).get(net_id)
    }
    fn collect_snapshot(&self,time_ms:i64,force:bool)->Result<()>{
        let old=lock(&self.fields).last_snapshot;
        if !force&&time_ms.wrapping_sub(old).wrapping_abs()<=300000{return Ok(());}
        let projected=(time_ms/300000).wrapping_mul(300000);
        lock(&self.fields).last_snapshot=projected;
        // The original snapshot's ArrayList constructor is after the timestamp
        // commit; each pending object is removed/merged before its original add.
        let snapshot=Arc::new(Snapshot{_time_ms:projected,stats:ArrayList::new()});
        let mut index=0;
        loop{
            let slot={let mut fields=lock(&self.fields);
                if index>=fields.networks.api_size(){break;}
                fields.networks.value_at_compacted(index)?};
            let metric=match slot{SparseValue::Null=>return Err(native_throwable_sdk::null_pointer_failure()),
                SparseValue::Value(metric)=>metric,SparseValue::Deleted=>return Err(native_throwable_sdk::class_cast_message(Some(
                    &"java.lang.Object cannot be cast to android.net.metrics.NetworkMetrics".to_utf16_vec()))) };
            let pending=lock(&metric).take_pending();
            if let Some(pending)=pending{
                let value=summary_reference(&pending);
                snapshot.stats.add(Some(unsafe{Element::new_with_original_identity(value,Arc::as_ptr(&pending)as usize as u64)}))?;
            }
            index+=1;
        }
        if snapshot.stats.size()==0{return Ok(());}
        let retired=lock(&self.fields).snapshots.append(Some(snapshot));drop(retired);Ok(())
    }
    fn metrics(&self,time_ms:i64,net_id:i32)->Result<Arc<Mutex<NetworkMetrics>>>{
        let current=lock(&self.fields).networks.get(net_id);
        let capabilities=self.capabilities(net_id);
        let transports=capabilities.as_ref().map_or(0,|value|value.transport_bits() as i64);
        let force=match (&current,&capabilities){(Some(current),Some(_))=>lock(current).transports()!=transports,_=>false};
        self.collect_snapshot(time_ms,force)?;
        match current{
            Some(current) if !force=>Ok(current),
            _=>{
                let created=Arc::new(Mutex::new(NetworkMetrics::new(net_id,transports,self.connect_bucket.clone())?));
                let retired=lock(&self.fields).networks.put(net_id,created.clone())?;drop(retired);Ok(created)
            },
        }
    }
    fn notify<'a>(&self,mut event:impl FnMut()->Event<'a>)->Result<()>{
        // Java's enhanced loop reads each LIVE callback slot under this reentrant
        // service monitor. A local callback can replace a later slot synchronously.
        for index in 0..3{let callback=lock(&self.fields).callbacks[index].clone();
            if let Some(callback)=callback{callback.dispatch(event())?;}}
        Ok(())
    }
    /// Same onDnsEvent order: wall clock, metric update, then the original live callback array.
    pub fn dns(&self,event:DnsEventArgs<'_>)->Result<()>{
        let DnsEventArgs{net_id,event_type,return_code,latency,hostname,addresses,address_count,uid}=event;
        let _monitor=self.monitor.enter();let time=native_system_time::current_time_millis();
        lock(self.metrics(time,net_id)?.as_ref()).add_dns(event_type,return_code,latency)?;
        self.notify(||Event::Dns{net_id,event_type,return_code,hostname,addresses,address_count,timestamp:time,uid})
    }
    /// Same connect counters/latency token consumption precede the original callback loop.
    pub fn connect(&self,net_id:i32,error:i32,latency:i32,address:Option<&[u16]>,port:i32,uid:i32)->Result<()>{
        let _monitor=self.monitor.enter();let time=native_system_time::current_time_millis();
        lock(self.metrics(time,net_id)?.as_ref()).add_connect(error,latency,address)?;
        self.notify(||Event::Connect{address,port,timestamp:time,uid})
    }
    /// The original NAT64 notification changes no DNS/connect statistics.
    pub fn nat64(&self,net_id:i32,added:bool,prefix:Option<&[u16]>,length:i32)->Result<()>{
        let _monitor=self.monitor.enter();self.notify(||Event::Nat64{net_id,added,prefix,length})
    }
    /// The original private-DNS notification changes no statistics before its callback loop.
    pub fn private_dns(&self,net_id:i32,address:Option<&[u16]>,hostname:Option<&[u16]>,validated:bool)->Result<()>{
        let _monitor=self.monitor.enter();self.notify(||Event::PrivateDns{net_id,address,hostname,validated})
    }
    /// Original malformed-array log/return is before the clock or per-network mutations.
    pub fn tcp(&self,network_ids:Option<&[i32]>,sent:Option<&[i32]>,lost:Option<&[i32]>,rtt:Option<&[i32]>,ack:Option<&[i32]>)->Result<()>{
        let _monitor=self.monitor.enter();
        let ids=network_ids.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let sent=sent.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if ids.len()!=sent.len(){return self.mismatched_tcp();}
        let lost=lost.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if ids.len()!=lost.len(){return self.mismatched_tcp();}
        let rtt=rtt.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if ids.len()!=rtt.len(){return self.mismatched_tcp();}
        let ack=ack.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if ids.len()!=ack.len(){return self.mismatched_tcp();}
        let time=native_system_time::current_time_millis();
        for index in 0..ids.len(){lock(self.metrics(time,ids[index])?.as_ref()).add_tcp(sent[index],lost[index],rtt[index],ack[index]);}Ok(())
    }
    fn mismatched_tcp(&self)->Result<()>{native_log_output::error_record(native_log_output::MAIN,
        "NetdEventListenerService","Mismatched lengths of TCP socket stats data arrays");Ok(())}
}
struct NetdBinder{owner:Mutex<Weak<NetdEventListenerService>>}
impl NetdBinder{
    fn owner(&self)->Result<Arc<NetdEventListenerService>>{
        lock(&self.owner).upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
}
impl netd_listener::Handler for NetdBinder{
    fn root(&self)->Result<Reference>{self.owner().map(reference)}
    fn dns(&self,event:DnsEventArgs<'_>)->Result<()>{
        self.owner()?.dns(event)
    }
    fn private_dns(&self,id:i32,address:Option<&[u16]>,hostname:Option<&[u16]>,validated:bool)->Result<()>{
        self.owner()?.private_dns(id,address,hostname,validated)
    }
    fn connect(&self,id:i32,error:i32,latency:i32,address:Option<&[u16]>,port:i32,uid:i32)->Result<()>{
        self.owner()?.connect(id,error,latency,address,port,uid)
    }
    fn wakeup(&self,event:WakeupEventArgs<'_>)->Result<()>{
        self.owner()?.wakeup(event)
    }
    fn tcp(&self,ids:Option<&[i32]>,sent:Option<&[i32]>,lost:Option<&[i32]>,rtt:Option<&[i32]>,ack:Option<&[i32]>)->Result<()>{
        self.owner()?.tcp(ids,sent,lost,rtt,ack)
    }
    fn nat64(&self,id:i32,added:bool,prefix:Option<&[u16]>,length:i32)->Result<()>{self.owner()?.nat64(id,added,prefix,length)}
}
fn reference(owner:Arc<NetdEventListenerService>)->Reference{
    unsafe { Reference::from_raw_parts(Arc::into_raw(owner).cast(),retain_owner,release_owner) }
}
// API: C:android.net.ConnectivityManager.NetworkCallback#<init>()
unsafe extern "C" fn retain_owner(data:*const c_void){Arc::increment_strong_count(data.cast::<NetdEventListenerService>());}
// API: C:android.net.ConnectivityManager.NetworkCallback#<init>()
unsafe extern "C" fn release_owner(data:*const c_void){drop(Arc::from_raw(data.cast::<NetdEventListenerService>()));}
