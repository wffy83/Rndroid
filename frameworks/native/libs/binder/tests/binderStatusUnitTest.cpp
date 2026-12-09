/*
 * Copyright (C) 2020 The Android Open Source Project
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *      http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */
// Modified for the Native Android port.

#include <binder/IPCThreadState.h>
#include <binder/Parcel.h>
#include <binder/Status.h>
#include <gtest/gtest.h>

using android::BAD_VALUE;
using android::IPCThreadState;
using android::OK;
using android::Parcel;
using android::binder::Status;

namespace {

struct StrictModeTestState {
    bool gathered = false;
    int32_t policy = 0;
    int handled = 0;
    int clears = 0;
};

thread_local StrictModeTestState gStrictModeState;

void onStrictModeTransactionStart() {}
void onStrictModePolicyChange(int32_t policy) {
    gStrictModeState.policy = policy;
}
void onStrictModeTransactionEnd() {}
bool hasStrictModeViolations() {
    return gStrictModeState.gathered;
}
android::status_t writeStrictModeViolations(Parcel* reply) {
    gStrictModeState.gathered = false;
    if (android::status_t status = reply->writeInt32(1); status != OK) return status;
    return reply->writeInt32(0x53545243);
}
android::status_t readStrictModeViolations(const Parcel* reply, size_t headerEnd) {
    if (reply->dataPosition() > headerEnd ||
        headerEnd - reply->dataPosition() < 2 * sizeof(int32_t)) {
        return BAD_VALUE;
    }
    int32_t count;
    int32_t marker;
    if (android::status_t status = reply->readInt32(&count); status != OK) return status;
    if (android::status_t status = reply->readInt32(&marker); status != OK) return status;
    if (count != 1 || marker != 0x53545243) return BAD_VALUE;
    ++gStrictModeState.handled;
    return OK;
}
void clearStrictModeViolations() {
    gStrictModeState.gathered = false;
    ++gStrictModeState.clears;
}

const IPCThreadState::StrictModeCallbacks kStrictModeCallbacks = {
        .onTransactionStart = onStrictModeTransactionStart,
        .onPolicyChange = onStrictModePolicyChange,
        .onTransactionEnd = onStrictModeTransactionEnd,
        .hasGatheredViolations = hasStrictModeViolations,
        .writeGatheredViolations = writeStrictModeViolations,
        .readAndHandleBinderCallViolations = readStrictModeViolations,
        .clearGatheredViolations = clearStrictModeViolations,
};

} // namespace

TEST(Status, WriteOverParcel) {
    Status status = Status::fromExceptionCode(Status::EX_NULL_POINTER);

    Parcel indirect;
    indirect.writeInt32(64);
    status.writeOverParcel(&indirect);

    Parcel direct;
    status.writeToParcel(&direct);

    EXPECT_EQ(0, indirect.compareData(direct));
}

TEST(Status, NativeStrictModeReplyHeader) {
    ASSERT_EQ(OK, IPCThreadState::registerStrictModeCallbacks(&kStrictModeCallbacks));
    gStrictModeState = {.gathered = true};

    Parcel reply;
    ASSERT_EQ(OK, Status::ok().writeToParcel(&reply));
    ASSERT_FALSE(gStrictModeState.gathered);
    ASSERT_EQ(OK, reply.writeInt32(42));

    reply.setDataPosition(0);
    EXPECT_EQ(Status::EX_HAS_REPLY_HEADER, reply.readInt32());
    EXPECT_EQ(3 * sizeof(int32_t), reply.readInt32());
    reply.setDataPosition(0);

    Status status;
    ASSERT_EQ(OK, status.readFromParcel(reply));
    EXPECT_TRUE(status.isOk());
    EXPECT_EQ(1, gStrictModeState.handled);
    EXPECT_EQ(42, reply.readInt32());
}

TEST(Status, NativeStrictModeReplyHeaderBounds) {
    ASSERT_EQ(OK, IPCThreadState::registerStrictModeCallbacks(&kStrictModeCallbacks));

    Parcel undersized;
    ASSERT_EQ(OK, undersized.writeInt32(Status::EX_HAS_REPLY_HEADER));
    ASSERT_EQ(OK, undersized.writeInt32(sizeof(int32_t)));
    undersized.setDataPosition(0);
    Status status;
    EXPECT_EQ(BAD_VALUE, status.readFromParcel(undersized));

    Parcel zeroSized;
    ASSERT_EQ(OK, zeroSized.writeInt32(Status::EX_HAS_REPLY_HEADER));
    ASSERT_EQ(OK, zeroSized.writeInt32(0));
    ASSERT_EQ(OK, zeroSized.writeInt32(42));
    zeroSized.setDataPosition(0);
    ASSERT_EQ(OK, status.readFromParcel(zeroSized));
    EXPECT_TRUE(status.isOk());
    EXPECT_EQ(42, zeroSized.readInt32());
}

TEST(Status, NativeStrictModeViolationsClearedByException) {
    ASSERT_EQ(OK, IPCThreadState::registerStrictModeCallbacks(&kStrictModeCallbacks));
    gStrictModeState.gathered = true;
    const int clearsBefore = gStrictModeState.clears;

    Parcel reply;
    ASSERT_EQ(OK, Status::fromExceptionCode(Status::EX_ILLEGAL_STATE).writeToParcel(&reply));
    EXPECT_FALSE(gStrictModeState.gathered);
    EXPECT_EQ(clearsBefore + 1, gStrictModeState.clears);
    reply.setDataPosition(0);
    EXPECT_EQ(Status::EX_ILLEGAL_STATE, reply.readInt32());
}
