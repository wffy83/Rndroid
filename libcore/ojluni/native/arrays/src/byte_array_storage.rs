// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
//! Fixed primitive byte[] storage shared by the original Core stream owners.
//! This data-only crate has no Throwable, IO policy, callbacks, registry or DSO.
//! Primitive access closures must not call user/virtual operations or construct
//! errors with callbacks; their loans end before the caller does either.

#[cfg(not(native_framework_libcore))]
extern crate self as native_byte_array_storage;

use std::sync::{Arc, Mutex};

/// Failure allocating an original fixed Java-sized primitive array.
#[derive(Debug)]
pub enum NewError {
    /// Original negative array length.
    Negative(i32),
    /// Allocation or a length exceeding Java's signed length.
    Allocation,
}
/// Primitive indexed-access failure, converted at the original throw site.
#[derive(Clone, Copy, Debug)]
pub enum Fault {
    /// Read through a null array.
    NullRead,
    /// Store through a null array.
    NullWrite,
    /// Physical array index.
    Index {
        /// Fixed original length.
        length: i32,
        /// Original index, including signed wrapping.
        index: i32,
    },
}
/// Original System.arraycopy's null/range facts.
#[derive(Clone, Copy, Debug)]
pub enum CopyError {
    /// Source argument is null.
    NullSource,
    /// Original source/destination range failed.
    Bounds {
        /// Fixed source length.
        source: i32,
        /// Source position.
        source_position: i32,
        /// Fixed destination length.
        target: i32,
        /// Destination position.
        target_position: i32,
        /// Requested signed count.
        count: i32,
    },
}
struct Storage {
    length: i32,
    bytes: Mutex<Box<[u8]>>,
}
/// Same fixed allocation across aliases; no primitive borrow crosses a virtual
/// operation. storage / same original byte[] / live elements / last holder drop.
#[derive(Clone)]
pub struct ByteArray(Arc<Storage>);
impl ByteArray {
    /// Original zeroed allocation; negative length precedes allocation.
    pub fn new(length: i32) -> Result<Self, NewError> {
        if length < 0 {
            return Err(NewError::Negative(length));
        }
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(length as usize)
            .map_err(|_| NewError::Allocation)?;
        bytes.resize(length as usize, 0);
        Self::from_vec(bytes)
    }
    /// Takes an existing fixed allocation; clones never copy its contents.
    pub fn from_vec(bytes: Vec<u8>) -> Result<Self, NewError> {
        let length = i32::try_from(bytes.len()).map_err(|_| NewError::Allocation)?;
        Ok(Self(Arc::new(Storage {
            length,
            bytes: Mutex::new(bytes.into_boxed_slice()),
        })))
    }
    fn lock(&self) -> std::sync::MutexGuard<'_, Box<[u8]>> {
        self.0
            .bytes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    /// Original immutable array length, without acquiring an element loan.
    pub fn len(&self) -> i32 {
        self.0.length
    }
    /// Original array-reference equality, including empty arrays.
    pub fn same_allocation(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
    /// Original Arrays.equals(byte[],byte[]) value operation on the two live fixed
    /// arrays. The same-array case is immediate; distinct primitive loans use the
    /// same fixed lock order as copy/codec operations and cannot call out.
    pub fn content_equals(&self, other: &Self) -> bool {
        if self.same_allocation(other) { return true; }
        Self::with_pair(Some(self), Some(other), |pair| match &pair.kind {
            PairKind::Same(_) => true,
            PairKind::Distinct { input: Some(left), output: Some(right) } =>
                left.as_ref() == right.as_ref(),
            _ => unreachable!("both original arrays retained"),
        })
    }
    /// One live primitive element load, with the loan ended on return.
    pub fn get(&self, index: i32) -> Result<u8, Fault> {
        self.with_bytes(|bytes| get(bytes, index))
    }
    /// One live primitive element store, with the loan ended on return.
    pub fn set(&self, index: i32, value: u8) -> Result<(), Fault> {
        self.with_bytes_mut(|bytes| put(bytes, index, value))
    }
    /// Primitive/Native operations only; no user calls, error factories, reentry
    /// or escaped slice is permitted inside this bounded loan.
    pub fn with_bytes<T>(&self, body: impl FnOnce(&[u8]) -> T) -> T {
        let bytes = self
            .0
            .bytes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        body(&bytes)
    }
    /// Mutable counterpart of with_bytes, for the original final native syscall
    /// or array operation AFTER all policy/virtual calls have completed.
    pub fn with_bytes_mut<T>(&self, body: impl FnOnce(&mut [u8]) -> T) -> T {
        let mut bytes = self
            .0
            .bytes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        body(&mut bytes)
    }
    /// Original overlapping primitive System.arraycopy; only data faults escape.
    pub fn copy_from(
        &self,
        target_position: i32,
        source: Option<&Self>,
        source_position: i32,
        count: i32,
    ) -> Result<(), CopyError> {
        let source = source.ok_or(CopyError::NullSource)?;
        if source_position < 0
            || target_position < 0
            || count < 0
            || source_position > source.len()
            || count > source.len() - source_position
            || target_position > self.len()
            || count > self.len() - target_position
        {
            return Err(CopyError::Bounds {
                source: source.len(),
                source_position,
                target: self.len(),
                target_position,
                count,
            });
        }
        Self::with_pair(Some(source), Some(self), |pair| match &mut pair.kind {
            PairKind::Same(bytes) => bytes.copy_within(
                source_position as usize..(source_position + count) as usize,
                target_position as usize,
            ),
            PairKind::Distinct {
                input: Some(input),
                output: Some(output),
            } => output[target_position as usize..(target_position + count) as usize]
                .copy_from_slice(
                    &input[source_position as usize..(source_position + count) as usize],
                ),
            _ => unreachable!("both original array operands were retained"),
        });
        Ok(())
    }
    /// A defensive value copy, used only where the original caller requests it.
    pub fn to_vec(&self) -> Result<Vec<u8>, NewError> {
        self.with_bytes(|bytes| {
            let mut copy = Vec::new();
            copy.try_reserve_exact(bytes.len())
                .map_err(|_| NewError::Allocation)?;
            copy.extend_from_slice(bytes);
            Ok(copy)
        })
    }
    /// Ordered simultaneous primitive loans for an original in-place transform.
    /// The operation is primitive only, and cannot retain the pair or call out.
    pub fn with_pair<T>(
        input: Option<&Self>,
        output: Option<&Self>,
        body: impl FnOnce(&mut Pair<'_>) -> T,
    ) -> T {
        match (input, output) {
            (Some(input), Some(output)) if input.same_allocation(output) => body(&mut Pair {
                kind: PairKind::Same(input.lock()),
            }),
            (Some(input), Some(output)) if Arc::as_ptr(&input.0) < Arc::as_ptr(&output.0) => {
                let input = input.lock();
                let output = output.lock();
                body(&mut Pair {
                    kind: PairKind::Distinct {
                        input: Some(input),
                        output: Some(output),
                    },
                })
            }
            (Some(input), Some(output)) => {
                let output = output.lock();
                let input = input.lock();
                body(&mut Pair {
                    kind: PairKind::Distinct {
                        input: Some(input),
                        output: Some(output),
                    },
                })
            }
            (input, output) => body(&mut Pair {
                kind: PairKind::Distinct {
                    input: input.map(Self::lock),
                    output: output.map(Self::lock),
                },
            }),
        }
    }
}
/// Borrowed primitive operands, confined to ByteArray::with_pair's closure.
pub struct Pair<'a> {
    kind: PairKind<'a>,
}
enum PairKind<'a> {
    Same(std::sync::MutexGuard<'a, Box<[u8]>>),
    Distinct {
        input: Option<std::sync::MutexGuard<'a, Box<[u8]>>>,
        output: Option<std::sync::MutexGuard<'a, Box<[u8]>>>,
    },
}
impl Pair<'_> {
    /// Original indexed source read.
    pub fn input(&self, index: i32) -> Result<i32, Fault> {
        match &self.kind {
            PairKind::Same(bytes) => get(bytes, index),
            PairKind::Distinct { input, .. } => {
                get(input.as_deref().ok_or(Fault::NullRead)?, index)
            }
        }
        .map(i32::from)
    }
    /// Original indexed destination store.
    pub fn output(&mut self, index: i32, value: i32) -> Result<(), Fault> {
        match &mut self.kind {
            PairKind::Same(bytes) => put(bytes, index, value as u8),
            PairKind::Distinct { output, .. } => put(
                output.as_deref_mut().ok_or(Fault::NullWrite)?,
                index,
                value as u8,
            ),
        }
    }
}
fn get(bytes: &[u8], index: i32) -> Result<u8, Fault> {
    bytes.get(index as usize).copied().ok_or(Fault::Index {
        length: bytes.len() as i32,
        index,
    })
}
fn put(bytes: &mut [u8], index: i32, value: u8) -> Result<(), Fault> {
    let length = bytes.len() as i32;
    *bytes
        .get_mut(index as usize)
        .ok_or(Fault::Index { length, index })? = value;
    Ok(())
}
