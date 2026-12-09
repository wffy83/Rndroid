// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! NetworkStatsCollection persistence with the production stream owners.

use native_network_stats_collection_client::{Collection, Error};
use std::{
    cell::{Cell, RefCell},
    io::{self, Cursor, Read},
};

fn read_into(collection: &Collection, data: &[u8]) -> Result<(), Error<io::Error>> {
    let source = RefCell::new(Cursor::new(data));
    collection.read_with(
        |bytes| match source.borrow_mut().read(bytes)? {
            0 => Ok(-1),
            count => Ok(count as i32),
        },
        || {
            let mut byte = [0];
            match source.borrow_mut().read(&mut byte)? {
                0 => Ok(-1),
                _ => Ok(i32::from(byte[0])),
            }
        },
    )
}

fn main() {
    let collection = Collection::new(1000);
    let bytes = RefCell::new(Vec::new());
    let flushed = Cell::new(false);
    let written: Result<(), Error<()>> = collection.write_with(
        |value| {
            bytes.borrow_mut().extend_from_slice(value);
            Ok(())
        },
        |byte| {
            bytes.borrow_mut().push(byte);
            Ok(())
        },
        || {
            flushed.set(true);
            Ok(())
        },
    );
    assert!(written.is_ok() && flushed.get());
    let bytes = bytes.into_inner();
    assert_eq!(bytes, b"ANET\0\0\0\x10\0\0\0\0");
    assert!(read_into(&collection, &bytes).is_ok() && collection.is_empty());
    println!("PASS NetworkStatsCollection stream round trip and flush");

    let eof = read_into(&collection, &bytes[..3]);
    assert!(matches!(eof, Err(Error::Owner(error)) if error.kind() == 1));
    let original: Result<(), Error<&str>> = collection.read_with(
        |_| Err("original read failure"),
        || panic!("readInt must use the bulk callback"),
    );
    assert!(matches!(original, Err(Error::Stream("original read failure"))));
    println!("PASS NetworkStatsCollection preserves EOF and upstream failure");
}
