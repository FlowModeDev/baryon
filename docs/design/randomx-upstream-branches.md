# RandomX upstream: what `master` has and the pinned `v1.x` has not

Design note of the Baryon repository; it describes the code of the commit it ships with.

Written on 2026-12-13 for decision D5 of `docs/design/randomx.md`.

Source: a read-only clone of `https://github.com/tevador/RandomX`, read with `git log`, `git show` and `git patch-id` only. Nothing in it was built or run. Branch heads at the time: `master` = `c23e97d` (2026-12-11), `v1.x` = `befccbf` (2026-10-25). The vendored tree (`node/baryon-randomx/vendor/RandomX`) is the `v1.x` head, `befccbf5954075ce169fa6d15859a9f7d6d49090`; its 109 files equal upstream's blobs path by path. A commit below is `https://github.com/tevador/RandomX/commit/<id>`, a pull request `https://github.com/tevador/RandomX/pull/<number>`. The numbers come from the commit titles, and for the seven commits whose titles carry none (pull requests #307, #308, #310, #313, #316 with two commits, #344) from the merge commits on `master`; GitHub itself was not consulted.

## Summary

- The pinned branch `v1.x` is version 1.2.3 plus three fixes and a change to the authors' automated tests.
- The `master` branch has 37 more commits. Most of them are RandomX version 2, new code for RISC-V, or documentation.
- Five of them fix code that the Baryon build also contains on x86-64 Linux. None of them changes what the library computes. The fixed defects are not reached through this crate, for the reasons in the table below; two of the reasons are checked again at the initial build: the non-executable stack (a test of the crate and `readelf`) and the readable code segment (`readelf`).
- Other platforms (ARM64, RISC-V, PPC64, systems that do not let code be read) lack fixes on `v1.x`. They must be reassessed before such a platform is declared supported.

## How the branches relate

`v1.x` left `master` at `102f8ac` (tag `v1.2.1`, 2023-10-20). `v1.2.3` (`12f2c2ffe2108d6cf54c391fee33c8bc3646cdab`, 2026-07-17) is on `v1.x` only.

On `v1.x` since `v1.2.3` (four commits):

| Commit | Date | PR | Title | Files |
|---|---|---|---|---|
| `397fd7a` | 2026-10-15 | #353 | Fix use-after-free in `randomx_vm_set_cache` | `randomx.cpp`, `randomx.h`, `virtual_machine.hpp`, `tests/tests.cpp` |
| `e23ff17` | 2026-10-16 | #360 | Fix and update CI | `.github/workflows/c-cpp.yml`, one line of `tests/tests.cpp` |
| `9b012ab` | 2026-10-16 | #361 | Fix JIT page protection errors being ignored | the three JIT compilers, `randomx.cpp`, `virtual_memory.c`, `virtual_memory.h`, `vm_compiled.cpp` |
| `befccbf` | 2026-10-25 | #366 | Fix ARM64 light-mode JIT reading below the stack pointer | `jit_compiler_a64_static.S` |

So the pinned tree is version 1.2.3 plus three fixes and a CI change. #361 is the one the wrapper relies on: with it, a system that refuses to change the protection of JIT pages gives an error (no machine, or a failed hash) where the code before it went on.

On `master` and not on `v1.x`: 37 commits, merges not counted (43 with them).

## The 37 `master`-only commits, by what they mean for the pinned tree

**A. The same change is on `v1.x` under another number (7).** #348 ↔ #353, #358 ↔ #360, #359 ↔ #361, #365 ↔ #366, #331 ↔ #337, #326 ↔ #325, #324 ↔ #327. Two pairs are the same patch (#331/#337, #324/#327). For the three fixes since 1.2.3 the changed lines were compared file by file: they are the same in every file that an x86-64 build uses (`randomx.cpp`, `randomx.h`, `virtual_machine.hpp`, `jit_compiler_x86.cpp`, `virtual_memory.c`, `virtual_memory.h`, `vm_compiled.cpp`) and in the ARM64 files; they differ in `jit_compiler_rv64.cpp` (`master` has vector code there) and in `tests.cpp`.

**B. Code that `v1.x` does not have (15).** RandomX version 2 (`bb6ed2c` #317, and `e0db3c4` #318, `aaafe71` #329 for its version numbers); the RISC-V vector JIT and RISC-V hardware AES (`72d0871`, `f7c3a9c`, both #316) with their fixes (`f865ff6` #346, `fe31b28` #349, `115f723` #354, `19f98e6` #356, `ff6daa1` #367, `9d3e606` #371); `c866c15` #345 (version 2 hashes on big-endian PPC64); `8a13070` #355 (defines `HAVE_POSIX_MEMALIGN`, which the version 2 change #317 tested for in CMake and never defined; on `master` two places in `intrin_portable.h` read it, the portable fallback (reader added by #317) and the PPC64 path (reader added by #357); `v1.x` has both paths, each with plain `malloc`, and neither reader); `caa844a` #313 (a new function, `randomx_get_cache_memory`); and `7c761cf` #340. That last one repairs a line that the version 2 change put into the x86 JIT's program for the full dataset; `v1.x` still has the original two lines (`jit_compiler_x86.cpp:255-256` in the vendored tree).

**C. Documentation, CI and build conveniences (6).** `3dd670e` #307 (typos, comments only in the two source files it touches), `b0eb888` #308, `edd477a` #323, `7c95217` #344, `489cc7d` #351, `7607fb2` #342.

**D. Fixes to code that `v1.x` has (9).** These are the ones to weigh.

| Commit | PR | What it fixes | For x86-64 Linux behind this crate |
|---|---|---|---|
| `afc64eb` | #310 (2025-03-12) | `freePagedMemory` called `munmap` on a null pointer, "a crash on some systems" | Not reached. Its callers free large-page memory, which the shim refuses for caches and machines, and the code buffer of a JIT compiler, which is never null: the constructor throws when the allocation fails, so there is no object to destroy (`jit_compiler_x86.cpp:226-236`, `allocator.cpp:52-61`, `virtual_machine.cpp:100-103` in the vendored tree). |
| `615de64` | #341 | The assembly sources carried no `.note.GNU-stack`; with some linkers such an object makes the stack of the whole program executable | The vendored assembly has no note (checked). The outcome is checked at the link instead: rustc 1.100.1 passes `-z noexecstack` on its link line and links with LLD (seen with `--print link-args` and in the `.comment` section of the binaries), and a node binary built on 2026-12-13 without RandomX has `GNU_STACK` `RW`. For binaries that contain RandomX, a test of the crate reads the stack of its own program, and `readelf -lW` on the node binary is a step of the initial build (`docs/design/randomx.md`, section 6). |
| `994b4af` | #343 | The x86 JIT templates sat in `.text`; on systems that map code execute-only the compiler could not read them. The fix moves them to `.rodata` on ELF targets | The JIT compiler copies its templates out of the text segment, so that segment has to be readable. Binaries linked for this project have it `R E` (`readelf -lW` on the node binary and on a test program, both without RandomX). The `readelf -lW` step of the initial build looks at it on the binary that contains RandomX. An execute-only system would need this fix; the interpreter does not read the templates. |
| `418f549` | #362 | Undefined behaviour in the portable `smulh` | Not compiled. `instructions_portable.cpp:35-46` takes the 128-bit version when the compiler defines `__SIZEOF_INT128__`, and the configured compiler does (clang 14 for x86-64, asked with `-dM -E` on an empty input). |
| `c23e97d` | #369 | `RANDOMX_FLAG_HARD_AES` on a processor without AES crashed; the fix makes it an error | On `v1.x`, making such a machine runs an AES instruction on purpose (`virtual_machine.cpp:109-113`), so the program stops with an illegal instruction. Not reached: a `Flags` set starts from `randomx_get_flags()`, which sets the flag only when the processor reports AES, or from the portable flags, and the wrapper's methods only take features away (unit tests of the wrapper). The shim header says so for any other caller. |
| `91eff3f` | #357 | Misaligned allocations on PPC64 | Another target. |
| `a901d5b` | #363 | ARM64 JIT templates on execute-only systems | Another target. |
| `daecc16` | #368 | RISC-V JIT templates on execute-only systems | Another target. |
| `e3fd781` | #322 | Shared-library build on aarch64 | Another target, and this crate links RandomX statically. |

## What follows

- For x86-64 Linux, the reasons for `v1.x` in D5 hold: none of the nine fixes changes what the library computes, and none of the five that touch code the Baryon build contains is reached through this crate. Two of the five rest on properties of the link that are checked again on the initial build: the stack that cannot run (#341) by a test of the crate and by `readelf -lW`, the code segment that can be read (#343) by the same `readelf -lW`.
- A target other than x86-64 Linux needs this list read again: ARM64 lacks #363 and #322, RISC-V lacks #368, PPC64 lacks #357, and any system with execute-only code lacks #343, #363 or #368. Besides the fixes: a target on the portable fallback of `intrin_portable.h` (RISC-V, and any other without SSE2, PPC64 VSX or ARM64) allocates with plain `malloc` on `v1.x` (`intrin_portable.h:542` in the vendored tree), where `master` uses `posix_memalign` since #317 with #355; whether that matters on `v1.x` was not assessed.
- A later `v1.x` release or a move to `master` is tracked like an upstream soundness fix; the steps are in `node/baryon-randomx/README.md`.

## Not verified

- Anything that needs a build was out of reach when this map was written. Since then (2026-12-13) the crate has been built and its tests pass, and `readelf -lW` on its test binaries, which contain RandomX, and on a release binary of the node built that day shows `GNU_STACK` `RW` and the segment that holds `.text` `R E` (`docs/design/randomx.md`, section 5).
- That LLD leaves the stack non-executable for an object without the note when it is not told to; only the outcome on rustc's own link line was seen.
- The five pairs of group A whose patches differ were compared by their changed lines in the files named above, not line by line elsewhere.
- The version 2 change (#317: 67 files) and the RISC-V change `72d0871` were not audited line by line for a silent repair of version 1 code. Their parts in files that an x86-64 build uses were read in internal reviews, not every hunk more than once (the assembly includes and `soft_aes.cpp` were read once), and no such repair was found. The lists of files, the change to the Linux prologue and #340 were read in full.
- Whether upstream intends further backports to `v1.x`.
