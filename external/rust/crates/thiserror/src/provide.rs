use std::error::{Error, Request};

pub trait ThiserrorProvide: Sealed {
    fn thiserror_provide<'a>(&'a self, demand: &mut Request<'a>);
}

impl<T: Error + ?Sized> ThiserrorProvide for T {
    #[inline]
    fn thiserror_provide<'a>(&'a self, demand: &mut Request<'a>) {
        self.provide(demand);
    }
}

pub trait Sealed {}
impl<T: Error + ?Sized> Sealed for T {}
