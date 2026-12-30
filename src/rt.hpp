#pragma once
#include "rust/cxx.h"
#include <cstdint>

namespace rt {
int launch(rust::Str options);
void post(rust::Str what, rust::Str name, rust::Str value, std::uint64_t edits);
}
