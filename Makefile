.PHONY: build lint build-lint test test-unit test-integration test-unit-tsan msrv \
        coverage coverage-html doc deps install-tools clean clean-tools help

## ——— Tooling ——————————————————————————————————————————
# The development toolchain is pinned in rust-toolchain.toml, so local runs and
# CI use the same compiler, rustfmt and clippy. Other pins live here, and CI
# calls these targets, so versions and flags cannot drift between the two.
# Dev tools are installed into ./bin (gitignored) by `make install-tools`.
TOOLS_ROOT ?= $(CURDIR)
TOOLS_BIN  ?= $(TOOLS_ROOT)/bin

CARGO_LLVM_COV_VERSION ?= 0.9.2
CARGO_LLVM_COV         := $(TOOLS_BIN)/cargo-llvm-cov

# Exactly the compiler `rust-version` in Cargo.toml promises.
MSRV ?= 1.100.0
# Pinned nightly for ThreadSanitizer (needs -Zsanitizer and -Zbuild-std).
TSAN_NIGHTLY ?= nightly-2026-11-26
HOST_TARGET   = $(shell rustc -vV | sed -n 's/^host: //p')

## ——— Build ————————————————————————————————————————————

build: ## Compile the workspace, with default features and without
	cargo build --workspace
	cargo build --no-default-features

lint: ## Check formatting and run clippy (lint config: [workspace.lints] in Cargo.toml)
	cargo fmt --all --check
	cargo clippy --workspace --all-targets -- -D warnings

build-lint: build lint ## Build + lint (mirrors CI)

doc: ## Build the API docs as docs.rs would, failing on any rustdoc warning
	RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps

msrv: ## Build with exactly the MSRV compiler, with default features and without
	@rustup run $(MSRV) rustc --version >/dev/null 2>&1 || \
		rustup toolchain install $(MSRV) --profile minimal
	cargo +$(MSRV) build --workspace
	cargo +$(MSRV) build --no-default-features

## ——— Tests ————————————————————————————————————————————

test-unit: ## Run unit tests
	cargo test --test unit

test-integration: ## Run integration tests (requires Docker)
	cargo test --test integration

test: test-unit test-integration ## Run all tests

test-unit-tsan: ## Run unit tests under ThreadSanitizer (pinned nightly)
	@rustup run $(TSAN_NIGHTLY) rustc --version >/dev/null 2>&1 || \
		rustup toolchain install $(TSAN_NIGHTLY) --profile minimal --component rust-src
	RUSTFLAGS="-Zsanitizer=thread" cargo +$(TSAN_NIGHTLY) test \
		-Zbuild-std --target $(HOST_TARGET) --test unit

## ——— Coverage —————————————————————————————————————————

coverage: $(CARGO_LLVM_COV) ## Generate coverage report (unit + integration, requires Docker)
	PATH="$(TOOLS_BIN):$$PATH" cargo llvm-cov --test unit --test integration \
		--lcov --output-path lcov.info
	PATH="$(TOOLS_BIN):$$PATH" cargo llvm-cov report

coverage-html: coverage ## Open coverage report in browser
	PATH="$(TOOLS_BIN):$$PATH" cargo llvm-cov report --html --open

## ——— Deps —————————————————————————————————————————————

deps: ## Download crates
	cargo fetch

install-tools: ## Install pinned cargo-llvm-cov into ./bin (and the llvm-tools it needs)
	@rustup component add llvm-tools-preview
	@if [ "$$($(CARGO_LLVM_COV) llvm-cov --version 2>/dev/null | awk '{print $$2}')" != "$(CARGO_LLVM_COV_VERSION)" ]; then \
		echo "Installing cargo-llvm-cov $(CARGO_LLVM_COV_VERSION)..."; \
		cargo install --locked --root $(TOOLS_ROOT) cargo-llvm-cov --version $(CARGO_LLVM_COV_VERSION); \
	else \
		echo "cargo-llvm-cov $(CARGO_LLVM_COV_VERSION) already installed"; \
	fi

# Fail with a useful hint instead of make's bare "No such file or directory"
# when a target needs a tool that has not been installed yet.
$(CARGO_LLVM_COV):
	@echo "cargo-llvm-cov not found in $(TOOLS_BIN) — run: make install-tools" >&2; exit 1

## ——— Misc —————————————————————————————————————————————

clean: ## Remove build output and generated files
	cargo clean
	rm -f lcov.info

clean-tools: ## Remove installed dev tools from ./bin (keeps bin/.gitignore)
	@find $(TOOLS_BIN) -mindepth 1 ! -name .gitignore -delete 2>/dev/null || true
	@rm -f $(TOOLS_ROOT)/.crates.toml $(TOOLS_ROOT)/.crates2.json

help: ## Show this help
	@grep -E '^[a-zA-Z_-]+:.*?## .*$$' $(MAKEFILE_LIST) | \
		awk 'BEGIN {FS = ":.*?## "}; {printf "  \033[36m%-20s\033[0m %s\n", $$1, $$2}'

.DEFAULT_GOAL := help
