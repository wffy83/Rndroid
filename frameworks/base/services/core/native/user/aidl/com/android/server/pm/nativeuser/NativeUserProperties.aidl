// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativeuser;

/** @hide Selected fields of the original permission-filtered UserProperties copy. */
parcelable NativeUserProperties {
    boolean mediaSharedWithParent;
    /** Absence is the original getter's SecurityException, not a false default. */
    boolean hasUseParentsContacts;
    boolean useParentsContacts;
    /** Original copy constructor exposes this field to every permitted caller. */
    boolean credentialShareableWithParent;
}
