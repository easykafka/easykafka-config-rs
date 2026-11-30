# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project Overview

`easykafka-config-rs` (crate `easykafka-config`, imported as `easykafka_config`, in examples
`use easykafka_config as ekconfig;`) projects compacted Kafka topics into typed, concurrent, in-memory
maps and keeps them live for the lifetime of the process. It is a **1:1 port** of
[`easykafka-config-go`](https://github.com/easykafka/easykafka-config-go) 1.0.0: same public API (in
Rust naming), same behaviour, same file layout, same tests.

**Status: under construction.** The workspace, toolchain, `Makefile` and CI are in place; the library
is being ported in phases and exports nothing yet.

The authoritative design and phased plan live in the maintainers' design documents, outside this
repository: the API design (what is built), the feasibility analysis (why) and the implementation plan
(in which order, and each phase's handover notes). Read them before adding code — the decisions there
are settled, not open for re-litigation in a code review. Where Rust must behave differently from Go,
the API design says so in a **Differs** note; anything else that differs is a deviation and goes back
to the maintainers first.

## Commands

```bash
make help                 # every target, with a one-line description (the default goal)
make build                # cargo build --workspace, then --no-default-features
make lint                 # cargo fmt --check + cargo clippy --all-targets -D warnings
make build-lint           # both (mirrors CI)
make doc                  # cargo doc --no-deps with RUSTDOCFLAGS=-D warnings
make msrv                 # build with exactly the MSRV compiler (installs it if missing)

make test-unit            # cargo test --test unit (no Docker)
make test-integration     # cargo test --test integration (requires Docker)
make test                 # both
make test-unit-tsan       # unit tests under ThreadSanitizer on the pinned nightly

make install-tools        # pinned cargo-llvm-cov into ./bin (once after cloning)
make coverage             # unit + integration coverage → lcov.info (requires Docker)
```

Single test by name: `cargo test --test unit <name>`. Use `cargo test`, not nextest: nextest runs
every test in its own process, so every integration test would start its own broker.

### Toolchain and pins

- `rust-toolchain.toml` pins the development compiler (with `rustfmt` and `clippy`), the counterpart
  of Go's `.golangci-lint-version`: local builds, clippy and CI all use it.
- `rust-version` in `Cargo.toml` is the MSRV; `MSRV` in the `Makefile` is the exact compiler the
  `msrv` target and CI job build with. Raise both together, only in a minor release, with a changelog
  note.
- `TSAN_NIGHTLY` and `CARGO_LLVM_COV_VERSION` in the `Makefile` pin the nightly and the coverage tool.
  CI runs the `make` targets, so versions and flags cannot drift between local runs and CI.
- Dev tools go into `./bin` (gitignored) — never globally.
- `rdkafka` builds librdkafka from source and links it statically, with vendored OpenSSL, zlib and
  zstd: no system library is needed, only a C toolchain, `make` and `perl`. Keep its version on the
  librdkafka line `confluent-kafka-go` ships.

## Repository layout

```
Cargo.toml                         package easykafka-config + [workspace] (members: macros)
macros/                            easykafka-config-macros: the #[binding] attribute (proc-macro)
src/lib.rs                         crate docs (doc.go), lint settings, mod declarations, re-exports
src/{store,binding,codec,loader,registration,options,observer,detect,errors}.rs
                                   one file per Go file of the root package
src/context.rs                     shared group: Context; imports nothing from the rest of
                                   the crate (it is copied into easykafka-rs)
src/internal/driver/{config,consumer,errors,event,throttle}.rs
                                   Go's internal/driver: the only module that may name rdkafka
examples/quickstart.rs             examples/quickstart/main.go (to come)
tests/unit/main.rs                 one unit-test binary; directories are modules (Go's tests/unit)
tests/integration/main.rs          one integration-test binary (Go's tests/integration)
tests/README.md                    Go test → Rust test mapping
```

### The `test-seams` feature

`internal` is `pub` and `#[doc(hidden)]` only with the `test-seams` feature, and `pub(crate)`
otherwise — the counterpart of Go's `internal/`. Besides the driver it carries `internal::errors`
and `internal::driver::errors`, free functions forwarding to the crate-private error constructors,
so the unit tests can build errors. The crate's dev-dependency on itself switches the feature on for
every `cargo test`; never put `required-features` on the test targets (a plain `cargo test` would
then skip them silently). The feature is unstable, outside semver, and left out of the docs.rs build.

## Rules

- **Port, don't redesign.** Names, signatures and texts come from the API design; behaviour comes from
  the Go source. Error and log texts are copied **verbatim** from Go, including texts that name Go
  options such as `WithBrokers`. Values are formatted the Rust way: Go's `%q` becomes `{:?}` (of
  `String::from_utf8_lossy` for raw bytes), and a `%s` duration becomes `{:?}` of the `Duration`.
- **Generic library.** No name, topic or spec path of any service that uses the library, in code,
  tests or docs. Code and docs refer to "the maintainers' design documents", never link to them.
- **Comments explain in plain words** and never cite decision or design-item numbers.
- **Tests.** Table-driven tests (`rstest` with `#[case]`) only where they make the tests easier to
  read, such as many cases with simple inputs and outputs; otherwise one test per scenario, reading
  top to bottom. Decide case by case. No tests for trivial wiring or thin wrappers. Test files hold tests only; one helper per file under `helpers/`; fakes carry a `Fake`
  prefix. A ported test keeps its Go name in snake case without the `Test` prefix
  (`TestLoaderStartTwice` → `loader_start_twice`), and its file keeps the Go file name
  (`loader_test.go` → `loader_test.rs`). Tests reach the library only through its public paths plus
  `test-seams`. Every Go test has a row in `tests/README.md`.
- **Time in unit tests.** `tokio::time::pause()` wherever the code under test waits on tokio timers;
  real short timeouts only where a real driver or `spawn_blocking` is involved.
- **Locks.** `std::sync` or `parking_lot` locks only, never held across an `.await`
  (`clippy::await_holding_lock` is denied crate-wide). No `tokio::sync::RwLock` for shared state.
- **Names are descriptive** (`record`, `binding`, `item`, never `it`, `r`, `b`).
- **Commits.** Commit or push only when asked.

### Settled behaviour that constrains the code

- **Async on tokio.** Anything that waits on the broker or on time is `async`; anything that only
  touches memory (`Store` lookups, `stats`, `lookup_raw`, `err`) is sync. Blocking librdkafka calls
  run on `spawn_blocking`, inside the driver.
- **Manual partition assignment, never commit offsets.** No subscribe, no rebalance callback, no
  commit or offset-store call anywhere. The `group.id` is inert (default `easykafka-config-rs`).
- **The library never terminates the process.** Failures are errors, lifecycle state (`err()`), or
  `Observer` callbacks.
- **Silent by default.** Logging goes through `tracing`; the dispatch given to `with_logger` is
  attached to every spawned task, every `spawn_blocking` closure and every rdkafka callback.
- **Two repositories, no dependency between them.** Nothing here depends on `easykafka-rs`.

## CI/CD

GitHub Actions workflows in `.github/workflows/`, mirroring `easykafka-config-go`; each runs `make`
targets:

- `build-lint.yml` — build (default features and `--no-default-features`), rustfmt, clippy, docs; and
  an `msrv` job
- `unit-tests.yml` — unit tests, and `unit-tests-tsan` (ThreadSanitizer, the counterpart of `-race`)
- `integration-tests.yml` — integration tests with Docker/testcontainers
- `coverage.yml` — `cargo llvm-cov` over both test binaries, uploaded to Codecov

### The Kafka image mirror is shared across the organisation

Integration tests and the coverage job pull Kafka from
`ghcr.io/<owner>/mirror-confluentinc-cp-kafka:7.5.0` via the `KAFKA_IMAGE` environment variable, which
exists to avoid Docker Hub rate limits. Locally the helper falls back to Docker Hub, so no login or
mirror is needed for `make test-integration`.

**This repository does not mirror the image.** A GHCR package is owned by the organisation, and
`easykafka-go` owns the mirroring job for the whole org; every other repository consumes the result.
Each package keeps its **own per-repository access list**, so a new repository's `GITHUB_TOKEN` is
denied (a bare `denied` from the Docker daemon when testcontainers pulls) until the repository is
granted access in the org's package settings (**Manage Actions access**). `permissions: packages: read`
only lets the token ask; the package's access list decides.
