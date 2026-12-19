/*
 * Baryon's shim around the RandomX C interface. Added by the Baryon
 * project, 2026. Apache-2.0, like the rest of the node.
 *
 * See baryon_randomx_shim.h for what this is and why.
 */

#include "baryon_randomx_shim.h"

#include <cfenv>

#include "configuration.h"
#include "randomx.h"

namespace {

constexpr bool same_text(const char *a, const char *b) {
	return *a == *b && (*a == '\0' || same_text(a + 1, b + 1));
}

/*
 * The flags that this shim hands to RandomX. A cache is never given
 * RANDOMX_FLAG_JIT: see brx_cache_alloc in the header.
 */
constexpr int cache_flags = RANDOMX_FLAG_ARGON2_SSSE3 | RANDOMX_FLAG_ARGON2_AVX2;
constexpr int vm_flags = RANDOMX_FLAG_JIT | RANDOMX_FLAG_SECURE | RANDOMX_FLAG_HARD_AES;

/* The flags that this shim refuses: it has no dataset and takes no large pages. */
constexpr int refused_flags = RANDOMX_FLAG_FULL_MEM | RANDOMX_FLAG_LARGE_PAGES;

} // namespace

/*
 * The values that src/ffi.rs repeats.
 */
static_assert(RANDOMX_HASH_SIZE == 32, "src/lib.rs assumes 32-byte hashes");
static_assert(RANDOMX_FLAG_LARGE_PAGES == 1, "src/ffi.rs repeats the flag values");
static_assert(RANDOMX_FLAG_HARD_AES == 2, "src/ffi.rs repeats the flag values");
static_assert(RANDOMX_FLAG_FULL_MEM == 4, "src/ffi.rs repeats the flag values");
static_assert(RANDOMX_FLAG_JIT == 8, "src/ffi.rs repeats the flag values");
static_assert(RANDOMX_FLAG_SECURE == 16, "src/ffi.rs repeats the flag values");
static_assert(RANDOMX_FLAG_ARGON2_SSSE3 == 32, "src/ffi.rs repeats the flag values");
static_assert(RANDOMX_FLAG_ARGON2_AVX2 == 64, "src/ffi.rs repeats the flag values");

/*
 * The vendored tree must be RandomX with the default configuration: these
 * are consensus parameters of the Baryon networks. A tree with any other
 * value does not compile here.
 */
static_assert(same_text(RANDOMX_ARGON_SALT, "RandomX\x03"), "not the default RandomX configuration");
static_assert(sizeof(RANDOMX_ARGON_SALT) == 9, "not the default RandomX configuration");
static_assert(RANDOMX_ARGON_MEMORY == 262144, "not the default RandomX configuration");
static_assert(RANDOMX_ARGON_ITERATIONS == 3, "not the default RandomX configuration");
static_assert(RANDOMX_ARGON_LANES == 1, "not the default RandomX configuration");
static_assert(RANDOMX_CACHE_ACCESSES == 8, "not the default RandomX configuration");
static_assert(RANDOMX_SUPERSCALAR_LATENCY == 170, "not the default RandomX configuration");
static_assert(RANDOMX_DATASET_BASE_SIZE == 2147483648, "not the default RandomX configuration");
static_assert(RANDOMX_DATASET_EXTRA_SIZE == 33554368, "not the default RandomX configuration");
static_assert(RANDOMX_PROGRAM_SIZE == 256, "not the default RandomX configuration");
static_assert(RANDOMX_PROGRAM_ITERATIONS == 2048, "not the default RandomX configuration");
static_assert(RANDOMX_PROGRAM_COUNT == 8, "not the default RandomX configuration");
static_assert(RANDOMX_SCRATCHPAD_L3 == 2097152, "not the default RandomX configuration");
static_assert(RANDOMX_SCRATCHPAD_L2 == 262144, "not the default RandomX configuration");
static_assert(RANDOMX_SCRATCHPAD_L1 == 16384, "not the default RandomX configuration");
static_assert(RANDOMX_JUMP_BITS == 8, "not the default RandomX configuration");
static_assert(RANDOMX_JUMP_OFFSET == 8, "not the default RandomX configuration");
static_assert(RANDOMX_FREQ_IADD_RS == 16, "not the default RandomX configuration");
static_assert(RANDOMX_FREQ_IADD_M == 7, "not the default RandomX configuration");
static_assert(RANDOMX_FREQ_ISUB_R == 16, "not the default RandomX configuration");
static_assert(RANDOMX_FREQ_ISUB_M == 7, "not the default RandomX configuration");
static_assert(RANDOMX_FREQ_IMUL_R == 16, "not the default RandomX configuration");
static_assert(RANDOMX_FREQ_IMUL_M == 4, "not the default RandomX configuration");
static_assert(RANDOMX_FREQ_IMULH_R == 4, "not the default RandomX configuration");
static_assert(RANDOMX_FREQ_IMULH_M == 1, "not the default RandomX configuration");
static_assert(RANDOMX_FREQ_ISMULH_R == 4, "not the default RandomX configuration");
static_assert(RANDOMX_FREQ_ISMULH_M == 1, "not the default RandomX configuration");
static_assert(RANDOMX_FREQ_IMUL_RCP == 8, "not the default RandomX configuration");
static_assert(RANDOMX_FREQ_INEG_R == 2, "not the default RandomX configuration");
static_assert(RANDOMX_FREQ_IXOR_R == 15, "not the default RandomX configuration");
static_assert(RANDOMX_FREQ_IXOR_M == 5, "not the default RandomX configuration");
static_assert(RANDOMX_FREQ_IROR_R == 8, "not the default RandomX configuration");
static_assert(RANDOMX_FREQ_IROL_R == 2, "not the default RandomX configuration");
static_assert(RANDOMX_FREQ_ISWAP_R == 4, "not the default RandomX configuration");
static_assert(RANDOMX_FREQ_FSWAP_R == 4, "not the default RandomX configuration");
static_assert(RANDOMX_FREQ_FADD_R == 16, "not the default RandomX configuration");
static_assert(RANDOMX_FREQ_FADD_M == 5, "not the default RandomX configuration");
static_assert(RANDOMX_FREQ_FSUB_R == 16, "not the default RandomX configuration");
static_assert(RANDOMX_FREQ_FSUB_M == 5, "not the default RandomX configuration");
static_assert(RANDOMX_FREQ_FSCAL_R == 6, "not the default RandomX configuration");
static_assert(RANDOMX_FREQ_FMUL_R == 32, "not the default RandomX configuration");
static_assert(RANDOMX_FREQ_FDIV_M == 4, "not the default RandomX configuration");
static_assert(RANDOMX_FREQ_FSQRT_R == 6, "not the default RandomX configuration");
static_assert(RANDOMX_FREQ_CBRANCH == 25, "not the default RandomX configuration");
static_assert(RANDOMX_FREQ_CFROUND == 1, "not the default RandomX configuration");
static_assert(RANDOMX_FREQ_ISTORE == 16, "not the default RandomX configuration");
static_assert(RANDOMX_FREQ_NOP == 0, "not the default RandomX configuration");

extern "C" {

int brx_recommended_flags(void) BRX_NOEXCEPT {
	try {
		return static_cast<int>(randomx_get_flags()) & (cache_flags | vm_flags) & ~RANDOMX_FLAG_SECURE;
	}
	catch (...) {
		return -1;
	}
}

struct randomx_cache *brx_cache_alloc(int flags) BRX_NOEXCEPT {
	if ((flags & refused_flags) != 0) {
		return nullptr;
	}
	try {
		return randomx_alloc_cache(static_cast<randomx_flags>(flags & cache_flags));
	}
	catch (...) {
		return nullptr;
	}
}

int brx_cache_init(struct randomx_cache *cache, const uint8_t *key, size_t key_length) BRX_NOEXCEPT {
	if (cache == nullptr || key == nullptr || key_length > BRX_MAX_KEY_LENGTH) {
		return BRX_ERR_ARGUMENT;
	}
	try {
		randomx_init_cache(cache, key, key_length);
		return BRX_OK;
	}
	catch (...) {
		return BRX_ERR_EXCEPTION;
	}
}

void brx_cache_release(struct randomx_cache *cache) BRX_NOEXCEPT {
	if (cache == nullptr) {
		return;
	}
	try {
		randomx_release_cache(cache);
	}
	catch (...) {
	}
}

struct randomx_vm *brx_vm_create(int flags, struct randomx_cache *cache) BRX_NOEXCEPT {
	if (cache == nullptr || (flags & refused_flags) != 0) {
		return nullptr;
	}
	try {
		return randomx_create_vm(static_cast<randomx_flags>(flags & vm_flags), cache, nullptr);
	}
	catch (...) {
		return nullptr;
	}
}

void brx_vm_destroy(struct randomx_vm *vm) BRX_NOEXCEPT {
	if (vm == nullptr) {
		return;
	}
	try {
		randomx_destroy_vm(vm);
	}
	catch (...) {
	}
}

int brx_hash(struct randomx_vm *vm, const uint8_t *input, size_t input_length, uint8_t *output) BRX_NOEXCEPT {
	if (vm == nullptr || input == nullptr || output == nullptr) {
		return BRX_ERR_ARGUMENT;
	}

	// RandomX changes the rounding mode while it runs and puts the
	// environment back on its way out, but not when it leaves by exception.
	std::fenv_t environment;
	if (std::fegetenv(&environment) != 0) {
		return BRX_ERR_FENV;
	}
	try {
		randomx_calculate_hash(vm, input, input_length, output);
		return BRX_OK;
	}
	catch (...) {
		std::fesetenv(&environment);
		return BRX_ERR_EXCEPTION;
	}
}

} // extern "C"
