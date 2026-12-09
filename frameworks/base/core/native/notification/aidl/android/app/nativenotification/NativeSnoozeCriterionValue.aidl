// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativenotification;

/** Reached plain-text SnoozeCriterion fields; styled text needs its own value owner. */
parcelable NativeSnoozeCriterionValue {
    // A null element in a non-null typed list is not the same as a criterion whose fields null.
    boolean present;
    @nullable char[] id;
    @nullable char[] explanation;
    @nullable char[] confirmation;
}
