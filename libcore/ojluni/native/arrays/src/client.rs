// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless MAIN Arrays.asList facade. All array/list state stays CoreOj.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, marker::PhantomData, mem::{ManuallyDrop, MaybeUninit}, rc::Rc};
/// Synchronous original Stream.sorted buffer sort. The original element/code
/// roots remain with the caller; Core owns the complete TimSort algorithm.
pub fn sort_stream_indices(values:&mut[usize],compare:&mut dyn FnMut(usize,usize)->Result<i32,CallbackFailure>)
    ->Result<(),CallbackFailure>{
    struct Call<'a>{compare:&'a mut dyn FnMut(usize,usize)->Result<i32,CallbackFailure>}
    // API: M:java.util.stream.Stream#sorted(java.util.Comparator<?superT>)
    unsafe extern "C" fn invoke(data:*mut c_void,left:usize,right:usize,out:*mut i32)->*mut c_void{
        match ((*data.cast::<Call<'_>>()).compare)(left,right){
            Ok(value)=>{out.write(value);std::ptr::null_mut()},Err(error)=>error.into_owned_handle()}
    }
    extern "C"{fn native_arrays_sdk_sort_stream_indices(values:*mut usize,length:usize,context:*mut c_void,
        compare:unsafe extern "C" fn(*mut c_void,usize,usize,*mut i32)->*mut c_void,
        exchange:Option<unsafe extern "C" fn(*mut c_void,usize,usize)>)->*mut c_void;}
    let mut call=Call{compare};
    unsafe{check(native_arrays_sdk_sort_stream_indices(values.as_mut_ptr(),values.len(),
        (&mut call as *mut Call<'_>).cast(),invoke,None))}
}
/// Actual array's synchronous storage loan for Arrays.sort. Exchange only
/// swaps two existing reference slots, without callbacks or final releases.
pub trait SortBuffer{
    /// Compares the same two current original element slots and propagates its failure.
    fn compare(&mut self,left:usize,right:usize)->Result<i32,CallbackFailure>;
    /// Swaps original slots without callbacks or final foreign release.
    fn exchange(&mut self,left:usize,right:usize);
}
/// Sorts the same original reference buffer through Core's algorithm and caller's slot loan.
pub fn sort_buffer(values:&mut[usize],buffer:&mut dyn SortBuffer)->Result<(),CallbackFailure>{
    struct Call<'a>{buffer:&'a mut dyn SortBuffer}
    // API: M:java.util.Arrays#sort(T[],java.util.Comparator<?superT>)
    unsafe extern "C" fn compare(data:*mut c_void,left:usize,right:usize,out:*mut i32)->*mut c_void{
        match (*data.cast::<Call<'_>>()).buffer.compare(left,right){
            Ok(value)=>{out.write(value);std::ptr::null_mut()},Err(error)=>error.into_owned_handle()}}
    // API: M:java.util.Arrays#sort(T[],java.util.Comparator<?superT>)
    unsafe extern "C" fn exchange(data:*mut c_void,left:usize,right:usize){
        (*data.cast::<Call<'_>>()).buffer.exchange(left,right);}
    extern "C"{fn native_arrays_sdk_sort_stream_indices(values:*mut usize,length:usize,context:*mut c_void,
        compare:unsafe extern "C" fn(*mut c_void,usize,usize,*mut i32)->*mut c_void,
        exchange:Option<unsafe extern "C" fn(*mut c_void,usize,usize)>)->*mut c_void;}
    let mut call=Call{buffer};unsafe{check(native_arrays_sdk_sort_stream_indices(values.as_mut_ptr(),values.len(),
        (&mut call as *mut Call<'_>).cast(),compare,Some(exchange)))}
}
/// Same MAIN Arrays.asList object and its original fixed backing array.
pub struct ObjectList { original: Reference, _main: PhantomData<Rc<()>> }
/// Original nullable element loan with independent code held through its release return.
pub struct ObjectLoan { original: Option<ManuallyDrop<Reference>>,  _main: PhantomData<Rc<()>> }
impl ObjectLoan {
    /// Borrows the same original object; null remains absent rather than a replacement token.
    pub fn as_reference(&self) -> Option<&Reference> { self.original.as_deref() }
}
impl Drop for ObjectLoan { fn drop(&mut self) { if let Some(value) = &mut self.original { unsafe { ManuallyDrop::drop(value); } }  } }
impl ObjectList {
    /// Original null-filled varargs array, retained by its fixed-size Arrays.asList view.
    pub fn null_varargs(length: usize) -> Result<Self, CallbackFailure> {
        extern "C" { fn native_arrays_main_as_list_nulls(length: usize, output: *mut Reference) -> *mut c_void; }
        unsafe { let mut output = MaybeUninit::uninit(); check(native_arrays_main_as_list_nulls(length, output.as_mut_ptr()))?;
            Ok(Self { original: output.assume_init(), _main: PhantomData }) }
    }
    /// Original fixed backing-array length.
    pub fn size(&self) -> Result<i32, CallbackFailure> {
        extern "C" { fn native_arrays_main_list_size(value: *const Reference, output: *mut i32) -> *mut c_void; }
        unsafe { let mut output = 0; check(native_arrays_main_list_size(&self.original, &mut output))?; Ok(output) }
    }
    /// Original indexed element query, including bounds failure and legitimate null.
    pub fn get(&self, index: i32) -> Result<ObjectLoan, CallbackFailure> { unsafe { self.element(index, false, None) } }
    /// # Safety
    /// Same actual original MAIN value/code, whose captures are independently
    /// declared by the real enclosing list field through original store RETURN.
    pub unsafe fn set(&self, index: i32, value: Option<&Reference>) -> Result<ObjectLoan, CallbackFailure> {
        self.element(index, true, value)
    }
    unsafe fn element(&self, index: i32, store: bool, value: Option<&Reference>) -> Result<ObjectLoan, CallbackFailure> {
        extern "C" { fn native_arrays_main_list_element(value: *const Reference, index: i32, store: bool,
            incoming: *const Reference,  data: *mut c_void,
            receive: unsafe extern "C" fn(*mut c_void, *const Reference)) -> *mut c_void; }
        let mut output = MaybeUninit::uninit(); check(native_arrays_main_list_element(&self.original, index, store,
            value.map_or(std::ptr::null(), |value| value), 
            (&mut output as *mut MaybeUninit<ObjectLoan>).cast(), receive))?; Ok(output.assume_init())
    }
}
// API: M:java.util.List#get(int), M:java.util.List#set(int,E)
unsafe extern "C" fn receive(data: *mut c_void, value: *const Reference) {
    data.cast::<MaybeUninit<ObjectLoan>>().as_mut().expect("synchronous original list collector").write(ObjectLoan {
        original: value.as_ref().cloned().map(ManuallyDrop::new),  _main: PhantomData });
}
unsafe fn check(value: *mut c_void) -> Result<(), CallbackFailure> { if value.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(value)) } }
