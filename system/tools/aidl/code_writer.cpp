/*
 * Copyright (C) 2015, The Android Open Source Project
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *     http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */
// Modified for the Native Android port.
#include "code_writer.h"

#include "logging.h"

#include <stdarg.h>
#include <algorithm>
#include <cstdint>
#include <fstream>
#include <iostream>
#include <sstream>
#include <unordered_map>
#include <vector>

#include <android-base/stringprintf.h>

namespace android {
namespace aidl {

CodeWriter::CodeWriter(std::unique_ptr<std::ostream> ostream) : ostream_(std::move(ostream)) {}

std::string CodeWriter::ApplyIndent(const std::string& str) {
  std::string output;
  if (!start_of_line_ || str == "\n") {
    output = str;
  } else {
    output = std::string(indent_level_ * 2, ' ') + str;
  }
  start_of_line_ = !output.empty() && output.back() == '\n';
  return output;
}

bool CodeWriter::Write(const char* format, ...) {
  va_list ap;
  va_start(ap, format);
  std::string formatted;
  android::base::StringAppendV(&formatted, format, ap);
  va_end(ap);

  // extract lines. empty line is preserved.
  std::vector<std::string> lines;
  size_t pos = 0;
  while (pos < formatted.size()) {
    size_t line_end = formatted.find('\n', pos);
    if (line_end != std::string::npos) {
      lines.push_back(formatted.substr(pos, (line_end - pos) + 1));
      pos = line_end + 1;
    } else {
      lines.push_back(formatted.substr(pos));
      break;
    }
  }

  std::string indented;
  for (const auto& line : lines) {
    indented.append(ApplyIndent(line));
  }

  (*ostream_) << indented;
  return !ostream_->fail();
}

void CodeWriter::Indent() {
  indent_level_++;
}
void CodeWriter::Dedent() {
  AIDL_FATAL_IF(indent_level_ <= 0, "Mismatched dedent");

  indent_level_--;
}

bool CodeWriter::Close() {
  if (ostream_.get()->rdbuf() != std::cout.rdbuf()) {
    // if the steam is for file (not stdout), do the close.
    static_cast<std::fstream*>(ostream_.get())->close();
    return !ostream_->fail();
  }
  return true;
}

CodeWriter& CodeWriter::operator<<(const char* s) {
  Write("%s", s);
  return *this;
}

CodeWriter& CodeWriter::operator<<(const std::string& str) {
  Write("%s", str.c_str());
  return *this;
}

CodeWriterPtr CodeWriter::ForFile(const std::string& filename) {
  if (filename == "-") {
    // Keep stdout streaming, including its existing ownership/Close behavior.
    return CodeWriterPtr(new CodeWriter(
        std::unique_ptr<std::ostream>(new std::ostream(std::cout.rdbuf()))));
  }

  // Publish at the caller's explicit Close or, for destructor-only callers,
  // final retirement. Buffering permits comparison before truncating an old
  // output; required write/close failures are returned by explicit Close.
  class FileCodeWriter : public CodeWriter {
   public:
    explicit FileCodeWriter(const std::string& filename)
        : CodeWriter(std::unique_ptr<std::ostream>(new std::stringstream())), filename_(filename) {}
    ~FileCodeWriter() override {
      if (!closed_) Close();
    }
    bool Close() override {
      // Like a closed fstream, a second Close and subsequent writes fail. The
      // destructor must not retry a failed write or publish the buffer twice.
      if (closed_) return false;
      closed_ = true;
      const bool good = !ostream_->fail();
      const std::string contents = static_cast<std::stringstream*>(ostream_.get())->str();
      ostream_->setstate(std::ios::failbit);
      if (!good) return false;
      if (SameContents(contents)) return true;

      std::fstream output(filename_, std::fstream::out | std::fstream::binary);
      output.write(contents.data(), contents.size());
      output.close();
      return !output.fail();
    }

   private:
    bool SameContents(const std::string& contents) const {
      // A missing, unreadable or unseekable old output is not proof of equality.
      // In particular do not read an unbounded device when handed a non-file.
      std::ifstream current(filename_, std::ifstream::in | std::ifstream::binary |
                                           std::ifstream::ate);
      if (!current) return false;
      const std::streamoff length = current.tellg();
      if (length < 0 || static_cast<std::uintmax_t>(length) != contents.size()) return false;
      current.seekg(0);
      char chunk[4096];
      for (size_t offset = 0; offset < contents.size();) {
        const auto count = std::min(sizeof(chunk), contents.size() - offset);
        if (!current.read(chunk, count) ||
            !std::equal(chunk, chunk + count, contents.data() + offset)) return false;
        offset += count;
      }
      // Catch a short read, read failure or a file that grew during comparison.
      if (current.peek() != std::char_traits<char>::eof() || !current.eof() || current.bad()) {
        return false;
      }
      current.close();
      return !current.fail();
    }
    const std::string filename_;
    bool closed_ = false;
  };
  return CodeWriterPtr(new FileCodeWriter(filename));
}

CodeWriterPtr CodeWriter::ForString(std::string* buf) {
  // This class is defined inside this static function of CodeWriter
  // in order to have access to private constructor and private member
  // ostream_.
  class StringCodeWriter : public CodeWriter {
   public:
    StringCodeWriter(std::string* buf)
        : CodeWriter(std::unique_ptr<std::ostream>(new std::stringstream())), buf_(buf) {}
    ~StringCodeWriter() override { Close(); }
    bool Close() override {
      // extract whats written to the stringstream to the external buffer.
      // we are sure that ostream_ is indeed stringstream.
      *buf_ = static_cast<std::stringstream*>(ostream_.get())->str();
      return true;
    }

   private:
    std::string* buf_;
  };
  return CodeWriterPtr(new StringCodeWriter(buf));
}

std::string QuotedEscape(const std::string& str) {
  std::string result;
  result += '"';
  static const std::unordered_map<char, std::string> escape = {
      {'"', "\\\""}, {'\\', "\\\\"}, {'\n', "\\n"}, {'\r', "\\r"}, {'\t', "\\t"}, {'\v', "\\v"},
  };
  for (auto c : str) {
    auto it = escape.find(c);
    if (it != escape.end()) {
      result += it->second;
    } else {
      result += c;
    }
  }
  result += '"';
  return result;
}

}  // namespace aidl
}  // namespace android
