#pragma once
#include "rust/cxx.h"

namespace rt {
int launch(rust::Str options);
void post(rust::Str what, rust::Str name, rust::Str value);
}
