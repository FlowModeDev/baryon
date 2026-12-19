# baryon-randomx

RandomX proof-of-work hashing for the Baryon networks: the reference
implementation, vendored unmodified, behind a C++ shim and a small safe Rust
wrapper. Added by the Baryon project, 2026.

The consensus rule that uses it is defined in `docs/design/randomx.md` at the
root of the repository; this crate only computes `RandomX(key, input)`.

## What is in here

| Path | What |
|---|---|
| `vendor/RandomX/` | `src/`, `CMakeLists.txt`, `LICENSE` and `README.md` of `github.com/tevador/RandomX`, byte for byte |
| `vendor/RandomX.COMMIT` | the upstream commit that the tree is |
| `vendor/RandomX.sha256` | the SHA-256 digest of every vendored file |
| `shim/` | our C++ shim: catches every exception, binds only what is used |
| `src/` | the Rust wrapper: `Flags`, `Cache`, `Vm`, `Engine`, the official test vectors; its unit tests cover the rules that need no RandomX |
| `tests/vectors.rs` | the official vectors under every implementation the machine supports, and what the wrapper promises about memory, threads and the floating-point state |
| `tests/start.rs` | that starting an engine runs the self-check, seen by the memory of a process that does nothing else |
| `build.rs` | checks the tree against the manifest, builds the library and the shim |

## Which RandomX

RandomX version 1 with the default configuration (Argon2 salt `RandomX\x03`),
from upstream's maintenance branch `v1.x`: version 1.2.3 plus three fixes
that upstream backported to it (a use-after-free in `randomx_vm_set_cache`,
ignored errors when the protection of JIT pages is changed, and the ARM64
light-mode JIT) and a change to upstream's CI. The reasons for this branch
and for the default configuration are in decision D5 of
`docs/design/randomx.md`. What upstream's `master` branch has fixed and this
branch has not, commit by commit, and what that means for each target, is in
`docs/design/randomx-upstream-branches.md`.

The shim refuses to compile against a tree whose `configuration.h` differs
from the default configuration in any value.

## What the wrapper does and does not do

- Light mode only: a 256 MiB cache per key, shared and read-only; one
  virtual machine per thread that hashes.
- Flags come from `randomx_get_flags()`, less what the wrapper will not use.
  With the JIT compiler, RandomX's secure mode is always on: code pages are
  switched between writable and executable and are never both. On macOS
  RandomX maps them both ways, so there the wrapper uses the interpreter.
  AVX2 is used only where the operating system has enabled it. Hardware AES
  is used only where RandomX reported it: on the pinned branch a machine
  that is asked for it on a processor without it stops the program.
- A cache is made without a compiler of its own, whatever the flags: a
  light-mode machine compiles into memory of its own, so a cache holds no
  generated code and a cache that cannot be made means no memory.
- Machines are made one at a time (RandomX writes to a global of its own
  while it makes one); hashing on them runs in parallel.
- `Engine::start()` checks the build against the two earliest official vectors,
  with the chosen flags and with the portable implementation. If a machine
  with the JIT compiler cannot be made or cannot hash, the interpreter is
  used. Every other failure is an error, and so is a wrong hash: neither is
  worked around.
- Not bound, on purpose: the 2 GiB dataset, large pages,
  `randomx_vm_set_cache`, `randomx_vm_set_dataset`, and the
  first/next/last batch calls (they change the rounding mode of the calling
  thread).
- An engine failure (no memory, no JIT) is an `Error`. It says nothing about
  the data that was to be hashed, and callers must not read it as a verdict.

## Building

Needs `cmake`, a C and a C++ compiler; the node already needs them for other
dependencies. RandomX is always built as CMake's `Release` configuration
(upstream's default) and as upstream's portable build (`ARCH=default`): it
picks its AES and Argon2 code paths when it runs. Only the static library is
built, from an empty build directory every time the build script runs, so
that CMake's cache keeps nothing of an earlier environment.

RandomX and the shim are compiled without the options that the environment
would add: `CFLAGS`, `CXXFLAGS` and `CPPFLAGS` under each of their names,
options written beside the compiler's name in `CC` or `CXX`, Clang's
`CCC_OVERRIDE_OPTIONS`, and the processor that rustc is told to build for
(`-C target-cpu`). `CRATE_CC_NO_DEFAULTS`, which would take away the `cc`
crate's own options for the target, is left out too. So `-march=native`
does not reach them that way, and neither do hardening options set there.
The build prints a warning for each of those variables that it leaves out
and for options beside a compiler; rustc's `-C target-cpu` is left out
without a message.

The build fails if the vendored tree differs from the manifest. It also
fails if the `cc` crate itself adds an option that the build script knows to
change floating-point results or to tie the code to the machine that builds
it; the version in use adds none on x86-64 Linux, so that check guards
against a later version or another target. Where upstream's
`CMakeLists.txt` checks the compiler for `-maes`, `-mssse3` and `-mavx2`
(x86-64 with 64-bit pointers, not MSVC), the build fails as well unless
those checks are recorded as passed: a library built without one of them
computes the same hashes, more slowly. Nothing else in the build says so;
one test of this crate does, on a processor that has the feature.

The script does not check everything. These can still change what is built:
a compiler that is itself a wrapper script; a compiler cache that the `cc`
crate puts ahead of the compiler (from `CC`, `CXX` or `RUSTC_WRAPPER`: the
shim is compiled through it, RandomX never is); a CMake toolchain file (the
build warns about one); a compiler launcher given to CMake
(`CMAKE_C_COMPILER_LAUNCHER` and its like); a sanitizer that rustc is told
to use, which the `cc` crate passes on; the other variables that a compiler
or `make` reads by itself (include paths such as `CPATH`, Clang's
configuration files, `CL` for cl.exe, `GNUMAKEFLAGS`, `MAKEFILES`); which
programs `PATH` leads to, or `CMAKE_PREFIX_PATH` and `CMAKE_PROGRAM_PATH`,
by which CMake looks for `make`; a `cmake` program named by the
environment; a cargo configuration that replaces this crate. The test of
what was actually built is `Engine::start()`, which a node on a RandomX
network runs before it loads its state (it does not run if the check
fails), and the tests here.

Target platform: x86-64 Linux, where `cargo test -p baryon-randomx` passed
on 2026-12-13 with clang 14 and CMake 3.22. A target counts as supported
only once that command passes on it.

After the initial build of the node for a target, look at the binary with
`readelf -lW <binary>`:

- `GNU_STACK` must have the flags `RW`, not `RWE`: the stack is not
  executable. The assembly in the vendored tree carries no note that says so
  (upstream added it on its `master` branch only). rustc passes
  `-z noexecstack` on its link line; a link by any other driver must pass it
  itself. One of the tests here looks at the stack of its own program.
- The `LOAD` segment that holds `.text` must have the flags `R E`: the code
  can be read. The JIT compiler copies its templates out of it (upstream
  moved them to read-only data on its `master` branch only). Where code
  cannot be read, that copy is a memory fault, not an error that the
  wrapper could answer with the interpreter.

## Testing

`cargo test -p baryon-randomx`. The tests that make caches take turns, so at
most two caches (512 MiB) are alive at a time, with any number of test
threads.

The unit tests in `src/lib.rs` call nothing of RandomX: they cover how the
flags are chosen and when `Engine::start` falls back to the interpreter,
with the self-check replaced by scripted results. That `Engine::start` runs
the self-check at all is the one test of `tests/start.rs` (Linux): starting
an engine must fill the memory of a cache. It measures resident memory, so
it can fail where the cache is swapped out while it is filled or sits on
hugetlb pages; the file says when.

On x86-64, one test of `tests/vectors.rs` compares what RandomX recommends
with the features of the processor: the build must hold hardware AES and
the SSSE3 and AVX2 code of Argon2 wherever the processor has them. The
vectors alone would pass without them, on fewer implementations.

To hash one input under one key, given in hexadecimal, with the flags that
the engine chooses and with the interpreter (the program stops unless the
two agree):

```
cargo run -p baryon-randomx --example hash -- <key in hex> <input in hex>
```

The outputs that the tests of the consensus crate pin were computed with it.

## Updating the vendored tree

RandomX fixes are tracked like upstream soundness fixes of the node. To move
to another upstream commit:

1. Read what changed between the two commits. A change to
   `configuration.h`, or to what a hash is, is a consensus change and needs a
   decision, not an update. A change to `CMakeLists.txt` may need one in
   `build.rs`, which names four of upstream's checks of the compiler
   (`CHECKS_OF_THE_PORTABLE_BUILD`) and repeats the conditions under which
   upstream makes them.
2. Replace `vendor/RandomX` with `src/`, `CMakeLists.txt`, `LICENSE` and
   `README.md` of the new commit, exported from a clone
   (`git archive <commit> src CMakeLists.txt LICENSE README.md`), and check
   every file against upstream's blob ids
   (`git hash-object --no-filters` against `git ls-tree -r <commit>`).
3. Write the commit to `vendor/RandomX.COMMIT` and regenerate the manifest
   from `vendor/`: `find RandomX -type f | LC_ALL=C sort | xargs sha256sum > RandomX.sha256`.
4. If upstream's test program has new hash vectors, add them to
   `OFFICIAL_VECTORS`.
5. Run `cargo test -p baryon-randomx`, then the tests of the consensus crate
   that pin hashes through our key and input functions, then the two checks
   of the binary described under Building.

Never edit a file under `vendor/RandomX`: a needed change goes to the shim,
or upstream.

## Licences

The wrapper and the shim are Apache-2.0, like the rest of the node. The
vendored tree is BSD-3-Clause and includes code derived from the Argon2 and
BLAKE2 reference implementations; see `THIRD-PARTY-NOTICES.md` and
`vendor/RandomX/LICENSE`.
