#!/bin/sh
# Build the C++ reference tools at the pinned commit, into reference/build/.
# Extra arguments go to cmake, e.g.  reference/build.sh -DCMAKE_CXX_FLAGS=-march=native
set -eu
cd "$(dirname "$0")"
commit=98e6836298529c130241c3a54fc990a2c841f3ec
if [ ! -d build/core ]; then
    git clone https://github.com/sdatkinson/NeuralAmpModelerCore build/core
fi
git -C build/core checkout -q "$commit"
git -C build/core submodule update --init
cmake -S build/core -B build/out -DCMAKE_BUILD_TYPE=Release "$@"
cmake --build build/out -j "$(getconf _NPROCESSORS_ONLN)" --target render benchmodel
