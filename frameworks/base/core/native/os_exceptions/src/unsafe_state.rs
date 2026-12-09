// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! android.app.admin.UnsafeStateException's operation/reason data and original Parcel body.
//!
//! Holding table: operation and reason are owned scalars. Each get_reasons result is a new
//! one-element value; changing it cannot change this error. The caller owns the same error
//! through its Result or final CallbackFailure lease. Parcel is borrowed only for the call;
//! no DevicePolicyManager state, Throwable base, class lookup or service is introduced.

use crate::native_parcel_value_io::{parcelable, Read, Write};
use std::{collections::TryReserveError, error::Error, fmt};

/// The actual operation that was rejected and the validated Android safety reason.
#[derive(Debug)]
pub struct UnsafeState {
    operation: i32,
    reason: i32,
}

/// Failures at this declaring owner's constructor or nullable-array allocation boundary.
/// These are Native variants; their Android catch/wire mapping belongs to the actual caller.
#[derive(Debug)]
pub enum CreationError {
    /// DevicePolicyManager.isValidOperationSafetyReason accepts only driving distraction.
    InvalidReason(i32),
    /// CREATOR.newArray was given a negative length.
    NegativeArraySize(i32),
    /// The original result array could not be allocated.
    Allocation(TryReserveError),
}

impl fmt::Display for CreationError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidReason(reason) => write!(out, "invalid reason {reason}"),
            Self::NegativeArraySize(size) => write!(out, "{size}"),
            Self::Allocation(error) => fmt::Display::fmt(error, out),
        }
    }
}

impl Error for CreationError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Allocation(error) => Some(error),
            _ => None,
        }
    }
}

impl UnsafeState {
    /// Original constructor: validate the reason before publishing either field.
    /// The operation is deliberately unrestricted, including every signed int value.
    pub fn new(operation: i32, reason: i32) -> Result<Self, CreationError> {
        if reason != 1 {
            return Err(CreationError::InvalidReason(reason));
        }
        Ok(Self { operation, reason })
    }

    /// Original getOperation, without querying or validating an operation elsewhere.
    pub fn operation(&self) -> i32 {
        self.operation
    }

    /// Original Arrays.asList(mReason): a fresh fixed-size result containing that value.
    /// A native array replaces the boxed Integer/List representation, not its contents.
    pub fn reasons(&self) -> [i32; 1] {
        [self.reason]
    }

    /// Original operationSafetyReasonToString strips OPERATION_SAFETY_REASON_.
    /// Only the validated reason can be present; no reflection or fallback is needed.
    pub fn message(&self) -> &'static str {
        "DRIVING_DISTRACTION"
    }

    /// Original describeContents: neither scalar carries a file descriptor.
    pub fn describe_contents(&self) -> i32 {
        0
    }

    /// Original writeToParcel: operation precedes reason; flags have no effect here.
    /// A second-write failure retains the first field in the same destination.
    pub fn write_to_parcel<P: Write + ?Sized>(
        &self,
        destination: &mut P,
        _flags: i32,
    ) -> binder::Result<()> {
        destination.write_int(self.operation)?;
        destination.write_int(self.reason)
    }
}

impl fmt::Display for UnsafeState {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(self.message())
    }
}

impl Error for UnsafeState {}

impl<P: Write + ?Sized> parcelable::Parcelable<P> for UnsafeState {
    type Error = binder::Status;

    fn describe_contents(&self) -> Result<i32, Self::Error> {
        Ok(UnsafeState::describe_contents(self))
    }

    fn write_to_parcel(&self, destination: &mut P, flags: i32) -> Result<(), Self::Error> {
        UnsafeState::write_to_parcel(self, destination, flags)
    }
}

/// The stateless original declaring creator; it owns no cache or type registry.
pub struct Creator;

/// The original CREATOR, using exactly this owner's constructor and two-field body.
pub const CREATOR: Creator = Creator;

impl Creator {
    /// Read both ints in order, then run the same reason validation as the constructor.
    /// A native short int read remains zero and therefore fails validation for reason.
    pub fn create_from_parcel<P: Read + ?Sized>(
        &self,
        source: &mut P,
    ) -> Result<UnsafeState, CreationError> {
        let operation = source.read_int();
        let reason = source.read_int();
        UnsafeState::new(operation, reason)
    }

    /// Original newArray allocates null slots without constructing any error member.
    pub fn new_array(&self, size: i32) -> Result<Vec<Option<UnsafeState>>, CreationError> {
        if size < 0 {
            return Err(CreationError::NegativeArraySize(size));
        }
        let mut values = Vec::new();
        values
            .try_reserve_exact(size as usize)
            .map_err(CreationError::Allocation)?;
        values.resize_with(size as usize, || None);
        Ok(values)
    }
}

impl<P: Read + ?Sized> parcelable::Creator<P> for Creator {
    type Value = UnsafeState;
    type Array = Vec<Option<UnsafeState>>;
    type Error = CreationError;

    fn create_from_parcel(&self, source: &mut P) -> Result<Self::Value, Self::Error> {
        Creator::create_from_parcel(self, source)
    }

    fn new_array(&self, size: i32) -> Result<Self::Array, Self::Error> {
        Creator::new_array(self, size)
    }
}
