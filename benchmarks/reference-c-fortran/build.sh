#!/usr/bin/env bash
# Build every reference binary into build/ and the lamedh release CLI.
# Intel oneAPI (icx/ifx) is optional: its columns are skipped when absent.
set -euo pipefail
cd "$(dirname "$0")"
B=build; mkdir -p $B
ROOT=../..
(cd $ROOT && cargo build --release -p lamedh-cli)
versions=$B/compilers.txt; : > $versions
v() { echo "$1: $($2 2>&1 | head -1)" >> $versions; }

# "precise" = IEEE semantics with no FMA contraction, the semantics lamedh
# implements; only these columns count toward the ceiling.
gcc   -O3 -march=native -ffp-contract=off -o $B/gcc   c/kernels.c;  v gcc "gcc --version"
clang -O3 -march=native -ffp-contract=off -o $B/clang c/kernels.c;  v clang "clang --version"
gfortran -O3 -march=native -ffp-contract=off -o $B/gfortran fortran/kernels.f90; v gfortran "gfortran --version"
rustc --edition 2021 -C opt-level=3 -C target-cpu=native -o $B/rust rust/kernels.rs; v rustc "rustc --version"

if [ -f /opt/intel/oneapi/setvars.sh ]; then
  set +u; source /opt/intel/oneapi/setvars.sh > /dev/null 2>&1 || true; set -u
fi
if command -v icx > /dev/null; then
  # icx-fast / ifx-fast: Intel's default -fp-model=fast (reassociation, FMA).
  icx -O3 -xHost -static-intel -o $B/icx-fast c/kernels.c
  icx -O3 -xHost -static-intel -fp-model=precise -ffp-contract=off -o $B/icx c/kernels.c 2> /dev/null
  v icx "icx --version"
fi
if command -v ifx > /dev/null; then
  ifx -O3 -xHost -static-intel -o $B/ifx-fast fortran/kernels.f90
  ifx -O3 -xHost -static-intel -fp-model=precise -no-fma -o $B/ifx fortran/kernels.f90
  v ifx "ifx --version"
fi
# Valgrind cannot decode AVX-512, so instruction counts use AVX2 (x86-64-v3)
# builds of the same sources in build/cg/; wall-clock columns use -march=native.
mkdir -p $B/cg
gcc   -O3 -march=x86-64-v3 -ffp-contract=off -o $B/cg/gcc   c/kernels.c
clang -O3 -march=x86-64-v3 -ffp-contract=off -o $B/cg/clang c/kernels.c
gfortran -O3 -march=x86-64-v3 -ffp-contract=off -o $B/cg/gfortran fortran/kernels.f90
rustc --edition 2021 -C opt-level=3 -C target-cpu=x86-64-v3 -o $B/cg/rust rust/kernels.rs
if command -v icx > /dev/null; then
  icx -O3 -xCORE-AVX2 -static-intel -o $B/cg/icx-fast c/kernels.c
  icx -O3 -xCORE-AVX2 -static-intel -fp-model=precise -ffp-contract=off -o $B/cg/icx c/kernels.c 2> /dev/null
fi
if command -v ifx > /dev/null; then
  ifx -O3 -xCORE-AVX2 -static-intel -o $B/cg/ifx-fast fortran/kernels.f90
  ifx -O3 -xCORE-AVX2 -static-intel -fp-model=precise -no-fma -o $B/cg/ifx fortran/kernels.f90
fi
v lamedh "git -C $ROOT rev-parse --short HEAD"
cat $versions
