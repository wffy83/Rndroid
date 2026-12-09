// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Collections.sort's finite resident pure-comparator lowering.
//! The actual list stays with its caller. Only original index ordering and
//! temporary sort storage live in CoreOj; no Search/PM object is defined here.
//! This subset has no effectful, throwing or inconsistent comparator entry.
use native_handler_runtime::CallbackFailure;

/// Stable order for the actual caller's immutable elements. The comparator
/// must be pure and define the same total preorder throughout this invocation.
/// No callback, foreign retain/release or Android field store occurs here.
pub fn stable_destination_permutation(length:usize,compare:&mut dyn FnMut(usize,usize)->i32)
    ->Result<Vec<usize>,CallbackFailure>{
    let mut order=Vec::new();
    order.try_reserve_exact(length).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
    order.extend(0..length);
    if length<2{return Ok(order);}
    let mut work=Vec::new();
    work.try_reserve_exact(length).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
    work.resize(length,0);
    let mut sort=Sort{order,work,compare,runs:Vec::new()};
    // Original TimSort run stack has a bounded, preallocated maximum. Growth
    // cannot introduce another failure after an already sorted run prefix.
    sort.runs.try_reserve_exact(49).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
    let min_run=min_run_length(length);
    let mut low=0;
    while low<length{
        let mut count=sort.count_run(low,length);
        let forced=min_run.min(length-low);
        if count<forced{sort.binary_sort(low,low+forced,low+count);count=forced;}
        sort.runs.push((low,count));
        sort.collapse();
        low+=count;
    }
    sort.force_collapse();
    for destination in 0..length{sort.work[sort.order[destination]]=destination;}
    Ok(sort.work)
}
/// Apply that order to the same actual list, through its original element swap.
/// Both callbacks are pure language storage operations, never foreign calls.
pub fn apply_destination_permutation(mut order:Vec<usize>,swap:&mut dyn FnMut(usize,usize)){
    for index in 0..order.len(){
        while order[index]!=index{
            let destination=order[index];swap(index,destination);order.swap(index,destination);
        }
    }
}
fn min_run_length(mut value:usize)->usize{
    let mut remainder=0;
    while value>=32{remainder|=value&1;value>>=1;}
    value+remainder
}
struct Sort<'a>{
    order:Vec<usize>,work:Vec<usize>,compare:&'a mut dyn FnMut(usize,usize)->i32,
    runs:Vec<(usize,usize)>,
}
impl Sort<'_>{
    fn count_run(&mut self,low:usize,high:usize)->usize{
        let mut end=low+1;
        if end==high{return 1;}
        if (self.compare)(self.order[end],self.order[low])<0{
            end+=1;
            while end<high&&(self.compare)(self.order[end],self.order[end-1])<0{end+=1;}
            // Strict descending runs only: reversing never changes equal order.
            self.order[low..end].reverse();
        }else{
            end+=1;
            while end<high&&(self.compare)(self.order[end],self.order[end-1])>=0{end+=1;}
        }
        end-low
    }
    fn binary_sort(&mut self,low:usize,high:usize,mut start:usize){
        if start==low{start+=1;}
        while start<high{
            let pivot=self.order[start];let mut left=low;let mut right=start;
            while left<right{
                let middle=(left+right)>>1;
                if (self.compare)(pivot,self.order[middle])<0{right=middle;}else{left=middle+1;}
            }
            self.order.copy_within(left..start,left+1);
            self.order[left]=pivot;start+=1;
        }
    }
    fn collapse(&mut self){
        while self.runs.len()>1{
            let mut n=self.runs.len()-2;
            if (n>0&&self.runs[n-1].1<=self.runs[n].1+self.runs[n+1].1)
                ||(n>1&&self.runs[n-2].1<=self.runs[n-1].1+self.runs[n].1){
                if self.runs[n-1].1<self.runs[n+1].1{n-=1;}
            }else if self.runs[n].1>self.runs[n+1].1{break;}
            self.merge(n);
        }
    }
    fn force_collapse(&mut self){
        while self.runs.len()>1{
            let mut n=self.runs.len()-2;
            if n>0&&self.runs[n-1].1<self.runs[n+1].1{n-=1;}
            self.merge(n);
        }
    }
    fn merge(&mut self,index:usize){
        let (base,left_length)=self.runs[index];
        let (middle,right_length)=self.runs[index+1];
        debug_assert_eq!(base+left_length,middle);
        self.runs[index]=(base,left_length+right_length);
        self.runs.remove(index+1);
        let high=middle+right_length;
        self.work[base..high].copy_from_slice(&self.order[base..high]);
        let mut left=base;let mut right=middle;let mut destination=base;
        while left<middle&&right<high{
            if (self.compare)(self.work[right],self.work[left])<0{
                self.order[destination]=self.work[right];right+=1;
            }else{
                self.order[destination]=self.work[left];left+=1;
            }
            destination+=1;
        }
        if left<middle{self.order[destination..destination+middle-left].copy_from_slice(&self.work[left..middle]);}
        else if right<high{self.order[destination..destination+high-right].copy_from_slice(&self.work[right..high]);}
    }
}
