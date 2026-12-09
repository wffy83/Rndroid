// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! androidx.arch.core.internal.SafeIterableMap's linked entries and live iterators.
//! The finite Native keys below are original observer allocation identities. No
//! Android observer object, callback list or state is mirrored outside this map.
use std::{any::TypeId, sync::{Arc, Mutex, Weak}};

#[repr(C)]
pub struct Entry<T> {
    // The private map index checks this header after authenticating the issuer.
    type_id: TypeId,
    pub key: usize,
    pub value: T,
    links: Mutex<Links<T>>,
}
struct Links<T>{previous:Weak<Entry<T>>,next:Option<Arc<Entry<T>>>}
enum Cursor<T>{
    Additions{before_start:bool,current:Option<Arc<Entry<T>>>},
    Descending{next:Option<Arc<Entry<T>>>,end:Option<Arc<Entry<T>>>},
}
pub struct Iter<T>(Arc<Mutex<Cursor<T>>>);
pub struct SafeIterableMap<T>{
    first:Option<Arc<Entry<T>>>,last:Option<Arc<Entry<T>>>,size:usize,
    iterators:Vec<Weak<Mutex<Cursor<T>>>>,
}
fn same<T>(left:&Option<Arc<Entry<T>>>,right:&Arc<Entry<T>>)->bool{
    left.as_ref().map_or(false,|left|Arc::ptr_eq(left,right))
}
impl<T> SafeIterableMap<T>{
    pub fn new()->Self{Self{first:None,last:None,size:0,iterators:Vec::new()}}
    pub fn len(&self)->usize{self.size}
    pub fn eldest(&self)->Option<Arc<Entry<T>>>{self.first.clone()}
    pub fn newest(&self)->Option<Arc<Entry<T>>>{self.last.clone()}
    pub fn get(&self,key:usize)->Option<Arc<Entry<T>>>{
        let mut entry=self.first.clone();
        while let Some(current)=entry{
            if current.key==key{return Some(current);}
            entry=current.links.lock().unwrap().next.clone();
        }None
    }
    pub fn previous(&self,key:usize)->Option<Arc<Entry<T>>>{
        self.get(key)?.links.lock().unwrap().previous.upgrade()
    }
    /// Subclass get may select an indexed entry different from an older
    /// same-key linked orphan. Read THIS entry, not a second key lookup.
    pub fn previous_entry(&self,entry:&Arc<Entry<T>>)->Option<Arc<Entry<T>>>{
        entry.links.lock().unwrap().previous.upgrade()
    }
    pub fn put_if_absent(&mut self,key:usize,value:T)->Result<Arc<Entry<T>>,T> where T: 'static {
        if self.get(key).is_some(){return Err(value);}
        Ok(self.put(key,value))
    }
    /// Original protected put always appends. FastSafeIterableMap performs
    /// its own indexed get before calling this, including after index failure.
    pub fn put(&mut self,key:usize,value:T)->Arc<Entry<T>> where T: 'static {
        let entry=Arc::new(Entry{type_id: TypeId::of::<T>(),key,value,links:Mutex::new(Links{
            previous:self.last.as_ref().map_or_else(Weak::new,Arc::downgrade),next:None})});
        match self.last.as_ref(){Some(last)=>last.links.lock().unwrap().next=Some(entry.clone()),
            None=>self.first=Some(entry.clone())}
        self.last=Some(entry.clone());self.size+=1;entry
    }
    /// Notify every still-live original iterator BEFORE unlinking the entry.
    /// Returned targets are retired by the caller outside its field/map loan.
    pub fn remove(&mut self,key:usize)->Option<Arc<Entry<T>>>{
        let removed=self.get(key)?;
        Some(self.remove_entry(&removed))
    }
    /// The original virtual get already chose this exact node. Index/linked
    /// failure prefixes may contain equal keys; never reselect by key here.
    pub fn remove_entry(&mut self,removed:&Arc<Entry<T>>)->Arc<Entry<T>>{
        let (previous,next)={let links=removed.links.lock().unwrap();
            (links.previous.upgrade(),links.next.clone())};
        self.iterators.retain(|weak|{
            let Some(cursor)=weak.upgrade()else{return false;};
            let mut cursor=cursor.lock().unwrap();
            match &mut *cursor{
                Cursor::Additions{before_start,current}=>{
                    if same(current,&removed){*current=previous.clone();*before_start=current.is_none();}
                }
                Cursor::Descending{next:pending,end}=>{
                    if same(pending,&removed)&&same(end,&removed){*pending=None;*end=None;}
                    else{
                        if same(end,&removed){*end=next.clone();}
                        if same(pending,&removed){*pending=if same(end,&removed){None}else{previous.clone()};}
                    }
                }
            }true
        });
        if let Some(previous)=previous.as_ref(){previous.links.lock().unwrap().next=next.clone();}
        else{self.first=next.clone();}
        if let Some(next)=next.as_ref(){next.links.lock().unwrap().previous=
            previous.as_ref().map_or_else(Weak::new,Arc::downgrade);}
        else{self.last=previous;}
        {let mut links=removed.links.lock().unwrap();links.next=None;links.previous=Weak::new();}
        self.size-=1;removed.clone()
    }
    pub fn iterator_with_additions(&mut self)->Iter<T>{
        let cursor=Arc::new(Mutex::new(Cursor::Additions{before_start:true,current:None}));
        self.iterators.push(Arc::downgrade(&cursor));Iter(cursor)
    }
    pub fn descending_iterator(&mut self)->Iter<T>{
        let cursor=Arc::new(Mutex::new(Cursor::Descending{next:self.last.clone(),end:self.first.clone()}));
        self.iterators.push(Arc::downgrade(&cursor));Iter(cursor)
    }
    /// The previous cursor entry retires OUTSIDE the caller's map field loan.
    pub fn next(&self,iterator:&Iter<T>)->(Option<Arc<Entry<T>>>,Option<Arc<Entry<T>>>){
        let mut cursor=iterator.0.lock().unwrap();
        match &mut *cursor{
            Cursor::Additions{before_start,current}=>{
                let next=if *before_start{self.first.clone()}else{
                    current.as_ref().and_then(|current|current.links.lock().unwrap().next.clone())};
                let retired=if next.is_some(){*before_start=false;
                    std::mem::replace(current,next.clone())}else{None};(next,retired)
            }
            Cursor::Descending{next,end}=>{
                let Some(output)=next.clone()else{return (None,None);};
                *next=if same(end,&output){None}else{output.links.lock().unwrap().previous.upgrade()};
                (Some(output),None)
            }
        }
    }
    pub fn entries(&self)->Vec<Arc<Entry<T>>>{
        let mut output=Vec::new();let mut next=self.first.clone();
        while let Some(entry)=next{next=entry.links.lock().unwrap().next.clone();output.push(entry);}
        output
    }
}
