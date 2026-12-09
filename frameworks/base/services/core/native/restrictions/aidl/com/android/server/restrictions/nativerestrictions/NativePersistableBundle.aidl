// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.restrictions.nativerestrictions;

import com.android.server.restrictions.nativerestrictions.NativePersistableNode;

/** @hide Typed Native projection of android.os.PersistableBundle. */
parcelable NativePersistableBundle {
    NativePersistableNode[] nodes;
}
