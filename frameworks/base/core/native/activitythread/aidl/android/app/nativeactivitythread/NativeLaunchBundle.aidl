// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

/** Nullable field envelopes distinguish null from an empty original Bundle. The Holder
 * retains its original Parcel objects; it is not a flattened byte[] or a copied map. */
parcelable NativeLaunchBundle {
    ParcelableHolder payload;
}
