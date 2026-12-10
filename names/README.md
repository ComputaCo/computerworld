# names

Placeholders that hold ComputaCo's names on the package registries until each has its real code. Each is version
0.0.1, says what it will be, and has no functions.

| name | PyPI | npm | crates.io |
|---|---|---|---|
| `computaco` | placeholder | placeholder | placeholder |
| `computatrum` | placeholder | placeholder | placeholder |
| `computaco-core` | placeholder | placeholder | placeholder |
| `computerworld` | real package (Python/Rust wheels + sdist, repo root, `publish.yml` env `pypi`) | real package (repo root, `publish.yml` env `npm`) | engine crate at `crates/computerworld` |
| `computerworld-cloud` | Python cloud client, `python/` (`publish.yml`) | bundled inside `computerworld` | — |
| `computerworld-harnesses` | compiled binary-only harness wheel (no source; published from `ComputaCo/computaco-service`) | — | — |

The npm scope `@computaco` is the npm organisation `computaco`.

How each was made (2026-11-25): PyPI by `publish.yml` (`what: names`) through a pending trusted publisher; npm by
`npm publish names/<name> --access public`, logged in; crates.io by `cargo publish` with CommandAGI's crates.io token. A real version replaces a placeholder from the
repository that holds its code, with that repository as the package's trusted publisher.
