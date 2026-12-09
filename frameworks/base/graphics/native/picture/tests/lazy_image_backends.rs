// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Device regression for HEIF first use and hardware bitmap rendering without the Media NDK facade.

use native_bitmap_client::{Bitmap, Config};
use native_picture_sdk::Picture;

fn is_mapped(library: &str) -> bool {
    let path_suffix = format!("/{library}");
    std::fs::read_to_string("/proc/self/maps")
        .expect("read the test process's library mappings")
        .lines()
        .any(|line| line.ends_with(&path_suffix))
}

#[test]
fn decode_heif_and_create_a_hardware_bitmap() {
    assert!(!is_mapped("libheif.so"));
    assert!(is_mapped("libmediandk_image.so"));
    assert!(!is_mapped("libmediandk.so"));
    assert!(!is_mapped("libpdfium.so"));

    let fixture = std::env::var_os("NATIVE_HEIF_TEST_FILE").expect("path to the CTS HEIF fixture");
    let bytes = std::fs::read(fixture).expect("read the existing CTS HEIF image");
    let length = i32::try_from(bytes.len()).expect("HEIF fixture fits a BitmapFactory byte array");
    let bitmap = Bitmap::decode_byte_array(Some(&bytes), 0, length)
        .expect("decode the HEIF image")
        .expect("HEIF decoding returned a bitmap");
    assert!(bitmap.width().unwrap() > 0);
    assert!(bitmap.height().unwrap() > 0);
    assert!(is_mapped("libheif.so"));
    assert!(!is_mapped("libmediandk.so"));

    let picture = Picture::new().expect("construct a Picture");
    let canvas = picture.begin_recording(32, 24).expect("begin recording");
    canvas.draw_color(0xff42_587d).expect("record a solid fill");
    picture.end_recording().expect("end recording");
    let hardware = Picture::create_bitmap(Some(&picture))
        .expect("render the Picture into a hardware bitmap")
        .expect("hardware readback returned a bitmap");
    assert_eq!((hardware.width().unwrap(), hardware.height().unwrap()), (32, 24));
    assert_eq!(hardware.config().unwrap(), Some(Config::Hardware));
    assert!(!is_mapped("libmediandk.so"));
    assert!(!is_mapped("libpdfium.so"));
}
