// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0

use binder::binder_impl::Parcel;
use native_remote_transition_client::TransitionFilter;
use native_transition_player_sdk::{TransitionInfo, TransitionRequestInfo};

fn write_ints(parcel: &mut Parcel, values: &[i32]) {
    for value in values {
        parcel.write(value).unwrap();
    }
}

#[test]
fn transition_info_creates_the_original_ordered_lists_and_preserves_flags() {
    let mut parcel = Parcel::new();
    // type, flags, nullable change list, empty roots, null animation options, debug ID, track.
    write_ints(&mut parcel, &[3, 0x40, 1, 0, 0, 0, 109, 2]);
    unsafe { parcel.set_data_position(0).unwrap(); }
    let info = TransitionInfo::read_from_parcel(parcel.borrowed_ref()).unwrap();
    let fields = info.fields().unwrap();
    assert_eq!((fields.transition_type, fields.flags), (3, 0x40));
    assert_eq!((fields.debug_id, fields.track), (109, 2));
    assert_eq!((fields.change_count, fields.root_count), (1, 0));
    assert!(info.change(0).unwrap().is_none());
    assert!(info.root(0).is_err());

    let mut encoded = Parcel::new();
    info.write_to_parcel(&mut encoded.borrowed(), 0).unwrap();
    unsafe { encoded.set_data_position(0).unwrap(); }
    for value in [3, 0x40, 1, 0, 0, 0, 109, 2] {
        assert_eq!(encoded.read::<i32>().unwrap(), value);
    }
}

#[test]
fn frame_filter_checks_original_flags_and_release_on_an_empty_transition() {
    let mut parcel = Parcel::new();
    write_ints(&mut parcel, &[3, 0x40, 0, 0, 0, 110, 0]);
    unsafe { parcel.set_data_position(0).unwrap(); }
    let info = TransitionInfo::read_from_parcel(parcel.borrowed_ref()).unwrap();
    let filter = TransitionFilter::new().unwrap();
    assert!(info.matches_filter(&filter).unwrap());
    filter.set_not_flags(0x40).unwrap();
    assert!(!info.matches_filter(&filter).unwrap());
    filter.set_not_flags(0x80).unwrap();
    assert!(info.matches_filter(&filter).unwrap());
    info.release_animation_surfaces().unwrap();
    info.release_all_surfaces().unwrap();
}

#[test]
fn sync_signal_uses_the_original_transition_info_constructor() {
    let info = TransitionInfo::new(12, 0);
    let fields = info.fields().unwrap();
    assert_eq!((fields.transition_type, fields.flags), (12, 0));
    assert_eq!((fields.root_count, fields.change_count), (0, 0));
    info.set_unreleased_warning_site("Transitions.onTransitionReady").unwrap();
    assert!(info.is_independent(0).is_err());
    let mut parcel = Parcel::new();
    info.write_to_parcel(&mut parcel.borrowed(), 0).unwrap();
    unsafe { parcel.set_data_position(0).unwrap(); }
    let decoded = TransitionInfo::read_from_parcel(parcel.borrowed_ref()).unwrap();
    let decoded = decoded.fields().unwrap();
    assert_eq!((decoded.transition_type, decoded.flags, decoded.track, decoded.debug_id),
        (fields.transition_type, fields.flags, fields.track, fields.debug_id));
}

#[test]
fn transition_request_preserves_remote_identity_and_display_change() {
    let remote = native_binder_constructor_sdk::new_plain_token().unwrap();
    let mut parcel = Parcel::new();
    // Request mask, type, present remote, RemoteTransition's own flags.
    write_ints(&mut parcel, &[0x0c, 6, 1, 0]);
    parcel.write(&Some(remote.clone())).unwrap();
    // Present display change, physical/start-bounds bits, display, present Rect, rotations.
    write_ints(&mut parcel, &[1, 0x22, 4, 1, 0, 0, 640, 480, 0, 1]);
    unsafe { parcel.set_data_position(0).unwrap(); }
    let request = TransitionRequestInfo::read_from_parcel(parcel.borrowed_ref()).unwrap();
    let first = request.fields().unwrap();
    assert_eq!(first.transition_type, 6);
    assert!(first.trigger_task.is_none());
    let first_remote = first.remote.unwrap();
    assert_eq!(first_remote.as_binder().unwrap(), remote);
    let again = request.fields().unwrap().remote.unwrap();
    assert_eq!(first_remote.original_identity(), again.original_identity());
    let display = first.display_change.unwrap();
    assert_eq!(display.display_id, 4);
    assert_eq!(display.start, Some([0, 0, 640, 480]));
    assert_eq!(display.end, None);
    assert_eq!((display.start_rotation, display.end_rotation), (0, 1));
    assert!(display.physical_display_changed);

    let mut encoded = Parcel::new();
    request.write_to_parcel(&mut encoded.borrowed(), 0).unwrap();
    unsafe { encoded.set_data_position(0).unwrap(); }
    let round_trip = TransitionRequestInfo::read_from_parcel(encoded.borrowed_ref()).unwrap();
    assert_eq!(round_trip.fields().unwrap().remote.unwrap().as_binder().unwrap(), remote);
}
