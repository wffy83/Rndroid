/* SPDX-License-Identifier: Apache-2.0 */
#pragma once

#include "TreeInfo.h"

#include <functional>
#include <future>

namespace android::uirenderer::renderthread {

// The existing RenderThread/CommonPool job owns its one result. Keep packaged_task's
// original completion/future: a synchronous waiter must be released before this job's
// uncaught reporter can call back out. No queue, worker, TLS or renderer error state lives here.
class CallbackWork final {
public:
    explicit CallbackWork(std::function<CallbackResult()>&& body)
          : mBody(std::move(body)), mTask([this] {
                mResult = mBody();
                // Operation trace and engine/data loans end before the promise is ready.
            }) {}
    CallbackWork(const CallbackWork&) = delete;
    CallbackWork& operator=(const CallbackWork&) = delete;
    CallbackWork(CallbackWork&&) = delete;
    CallbackWork& operator=(CallbackWork&&) = delete;

    std::future<void> future() { return mTask.get_future(); }
    void run() {
        mTask();
        // Final data-root release can itself run cleanup/error handling. It also needs the
        // caller's completed future and no engine loan; keep no callback beyond this job.
        mBody = nullptr;
        mResult.report();
    }

private:
    std::function<CallbackResult()> mBody;
    CallbackResult mResult;
    std::packaged_task<void()> mTask;
};

} // namespace android::uirenderer::renderthread
