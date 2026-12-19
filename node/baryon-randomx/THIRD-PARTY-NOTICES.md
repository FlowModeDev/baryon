# Third-party notices for baryon-randomx

The crate's own files, everything outside `vendor/RandomX/` (`build.rs`,
`src/`, `shim/`, `tests/`, `examples/`, `Cargo.toml` and the documents), were
written by the Baryon project and are licensed under Apache-2.0, like the rest
of the node (see `LICENSE` at the root of the node).

## RandomX

`vendor/RandomX/` is an unmodified copy of `src/`, `CMakeLists.txt`,
`LICENSE` and `README.md` of <https://github.com/tevador/RandomX> at the
commit named in `vendor/RandomX.COMMIT`.

- Licence: BSD 3-Clause. The full text, with its copyright notices, is in
  `vendor/RandomX/LICENSE` and at the head of most source files; both stay
  in every copy of the source. The files under `src/asm/`,
  `src/blake2/endian.h` and most files under `src/tests/` carry no notice
  of their own and are covered by `LICENSE`.
- Copyright holders named in the tree: tevador, The Monero Project,
  SChernykh, jtgrassie.
- Binaries that contain this code must reproduce the notice of
  `vendor/RandomX/LICENSE` in their documentation or other materials.
- The names of the copyright holders and contributors are not used to
  endorse or promote this project.

## Code inside the RandomX tree that comes from elsewhere

Thirteen files under `vendor/RandomX/src/` say in their headers that they
hold code from the Argon2 reference source code package
(<https://github.com/P-H-C/phc-winner-argon2>, Copyright 2015 Daniel Dinu,
Dmitry Khovratovich, Jean-Philippe Aumasson and Samuel Neves), used under
the CC0 licence, with RandomX's changes under BSD 3-Clause:

- `argon2.h`, `argon2_core.c`, `argon2_core.h`, `argon2_ref.c`,
  `argon2_ssse3.c`, `argon2_avx2.c`;
- `blake2/blake2.h`, `blake2/blake2-impl.h`, `blake2/blake2b.c`,
  `blake2/blamka-round-ref.h`, `blake2/blamka-round-ssse3.h`,
  `blake2/blamka-round-avx2.h`;
- `dataset.cpp`.
