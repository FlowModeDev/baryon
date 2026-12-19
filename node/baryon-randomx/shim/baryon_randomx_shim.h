/*
 * Baryon's shim around the RandomX C interface. Added by the Baryon
 * project, 2026. Apache-2.0, like the rest of the node.
 *
 * Why it exists: the RandomX C interface is implemented in C++, and two of
 * its functions (randomx_init_cache, randomx_calculate_hash) can let a C++
 * exception escape. An exception that reaches Rust is undefined behaviour.
 * Every function here catches everything and reports a status.
 *
 * What it leaves out on purpose: the full dataset, large pages,
 * randomx_vm_set_cache, randomx_vm_set_dataset and the first/next/last
 * batch calls. The batch calls change the rounding mode of the calling
 * thread; re-keying a machine is how a machine ends up pointing at freed
 * memory. A machine here is made for one cache and dies before it.
 *
 * `src/ffi.rs` declares the same functions for Rust; keep the two in step.
 */

#ifndef BARYON_RANDOMX_SHIM_H
#define BARYON_RANDOMX_SHIM_H

#include <stddef.h>
#include <stdint.h>

/*
 * In C++ every function here is `noexcept`: should an exception ever get
 * past a handler, the program stops there and does not unwind into Rust.
 */
#ifdef __cplusplus
#define BRX_NOEXCEPT noexcept
extern "C" {
#else
#define BRX_NOEXCEPT
#endif

/* Opaque: defined by RandomX. */
struct randomx_cache;
struct randomx_vm;

/* Statuses. */
#define BRX_OK 0
/* An argument that the shim refuses: a null pointer or a key that is too
 * long. (A flag that the shim refuses gives NULL: see the two functions that
 * take flags.) */
#define BRX_ERR_ARGUMENT 1
/* RandomX threw a C++ exception. The object it was working on must not be
 * used again, except to release it. */
#define BRX_ERR_EXCEPTION 2
/* The floating-point environment of the thread could not be saved. */
#define BRX_ERR_FENV 3

/* The longest key, in bytes, that the RandomX specification allows. */
#define BRX_MAX_KEY_LENGTH 60

/*
 * The flags that RandomX recommends for this machine (randomx_get_flags):
 * JIT, hardware AES and the Argon2 variant. Never large pages, the full
 * dataset or the secure-JIT flag. Returns -1 on failure.
 */
int brx_recommended_flags(void) BRX_NOEXCEPT;

/*
 * Allocates a cache. Of the flags, only the choice of Argon2 is used: the
 * cache gets no compiler of its own, whatever the flags say. The compiler
 * that RANDOMX_FLAG_JIT adds to a cache serves the full dataset only, and a
 * light-mode machine compiles from the cache's programs into memory of its
 * own. So NULL means that memory could not be had, that the flags hold one
 * that the shim refuses (large pages, the full dataset), or that they name
 * an Argon2 implementation that this build does not have (never the case
 * for flags from brx_recommended_flags).
 */
struct randomx_cache *brx_cache_alloc(int flags) BRX_NOEXCEPT;

/*
 * Fills the cache for a key of at most BRX_MAX_KEY_LENGTH bytes. Call once
 * per cache, before any machine is made on it, from one thread.
 */
int brx_cache_init(struct randomx_cache *cache, const uint8_t *key, size_t key_length) BRX_NOEXCEPT;

/* Releases a cache. Every machine made on it must be destroyed first. */
void brx_cache_release(struct randomx_cache *cache) BRX_NOEXCEPT;

/*
 * Makes a light-mode machine on an initialised cache. NULL when memory
 * cannot be had; for a null cache; with RANDOMX_FLAG_JIT, also on a platform
 * without a JIT compiler and on a system that forbids generated code; with
 * RANDOMX_FLAG_HARD_AES, on a build without hardware AES; and when the flags
 * hold one that the shim refuses (large pages, the full dataset).
 *
 * Pass RANDOMX_FLAG_HARD_AES only if brx_recommended_flags reported it: a
 * build with hardware AES runs an AES instruction here whatever the
 * processor has, and on a processor without it the program stops with an
 * illegal instruction (the pinned branch has no check; upstream added one
 * on its master branch only, #369).
 *
 * Any number of machines may share one cache and hash on any threads, but
 * machines are made one at a time: with hardware AES, RandomX writes to a
 * global of its own while it makes one (aesDummy in virtual_machine.cpp).
 */
struct randomx_vm *brx_vm_create(int flags, struct randomx_cache *cache) BRX_NOEXCEPT;

/* Destroys a machine. */
void brx_vm_destroy(struct randomx_vm *vm) BRX_NOEXCEPT;

/*
 * Computes one hash: 32 bytes written to `output`. One thread at a time per
 * machine. The floating-point environment of the calling thread is the same
 * after the call as before it, also when the status is not BRX_OK.
 */
int brx_hash(struct randomx_vm *vm, const uint8_t *input, size_t input_length, uint8_t *output) BRX_NOEXCEPT;

#ifdef __cplusplus
}
#endif

#endif
