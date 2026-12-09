// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/IInterface.java
//   Copyright (C) 2006 The Android Open Source Project

//! Complete android.os.IInterface.java. No fields, locks, GC, callbacks or initialization.
//! The returned reference is the implementation's actual Binder (including a proxy), not
//! a cast, a replacement token or a descriptor-based lookup. Nullable custom implementations
//! remain nullable; AOSP's generated Rust interfaces supply their mature Binder projection.
pub use binder::SpIBinder;
/// Original single-method base interface. No new thread bound is imposed on implementations.
pub trait IInterface {
    /// Returns this interface's associated Binder, retaining its existing identity.
    fn as_binder(&self) -> Option<SpIBinder>;
}
// Only an actual Binder wrapper implements the generated native projection. A raw
// service implementation may inherit Interface's panicking default and is not a Binder.
impl<T: binder::binder_impl::Remotable> IInterface for binder::binder_impl::Binder<T> {
    fn as_binder(&self) -> Option<SpIBinder> {
        Some(binder::Interface::as_binder(self))
    }
}
impl<T: binder::Interface + binder::FromIBinder + ?Sized> IInterface for binder::Strong<T> {
    fn as_binder(&self) -> Option<SpIBinder> {
        Some(binder::Interface::as_binder(&**self))
    }
}
