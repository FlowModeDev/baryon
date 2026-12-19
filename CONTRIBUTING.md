# Contributing to Baryon

Issues and pull requests are welcome: bug reports, tests, reviews of the
design documents, fixes and documentation. Security vulnerabilities are the
exception: report them privately, as [SECURITY.md](SECURITY.md) describes.

## Licence and sign-off

Contributions are accepted under the Apache License 2.0 ([LICENSE](LICENSE)),
the licence of the whole repository.

Every commit must carry a `Signed-off-by` line, by which you certify the
[Developer Certificate of Origin](https://developercertificate.org/): that you
wrote the change or otherwise have the right to submit it under the project's
licence. `git commit -s` adds the line from your configured name and e-mail
address.

## Before you open a pull request

- **Tests.** Run the tests of every crate you touch, from `node/`:

  ```sh
  cargo test -p <crate>
  ```

  Some suites need a lot of memory (several of the consensus tests need more
  than 6 GB at once), and anything that produces real proofs needs far more
  than a desktop computer has. Say in the pull request which suites you ran
  and which you could not.
- **Formatting.** Format with rustfmt: `cargo fmt --all` (CI-style check:
  `cargo fmt --all -- --check`).
- **Change notices.** Neptune Core's files are Apache-2.0, which requires
  modified files to say that they were changed. When you modify an upstream
  file that has no notice yet, add one at its head in the style of the existing
  ones:

  ```rust
  // Modified by the Baryon project, 2026: <what changed, in one sentence>.
  ```

  If the file already has a notice, extend it when your change is of another
  kind. New files written for Baryon need no notice.
- **Keep upstream mergeable.** `node/` is a `git subtree` import of
  neptune-core, and upstream fixes are merged into it. Keep changes to upstream
  files small and local; put Baryon-only logic in Baryon-only modules or behind
  the network checks that already exist (`Network::is_baryon_family()`,
  `Network::pow_algorithm()`).

## Consensus changes

A change that alters which blocks or transactions are valid, the emission, the
proof of work or a consensus program's digest needs a written proposal, as
[GOVERNANCE.md](GOVERNANCE.md) and
[docs/design/upgrades.md](docs/design/upgrades.md) describe, before its pull
request can be merged. For anything in this area, open an issue before writing
code.

## Keep the repository technical

Issues, pull requests, commit messages and documents are about the code and the
protocol. No price, trading, market or promotional content, and no claims about
what holders of the coin would gain. Security claims need a source: a paper,
an advisory, or a code path.

Conduct in the project's spaces follows [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).
