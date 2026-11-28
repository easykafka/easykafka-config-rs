# Tests

`unit/` and `integration/` are one test binary each (`cargo test --test unit`,
`cargo test --test integration`); their directories are modules and mirror the Go repository's
`tests/` tree. A ported test keeps its Go name in snake case without the `Test` prefix, and its file
keeps the Go file name (`loader_test.go` → `loader_test.rs`).

## Go → Rust test mapping

Every test of `easykafka-config-go` 1.0.0 has a row here. *Note* is empty for a straight port, or says
*inverted*, *merged into …*, or *not ported:* with the reason.

| Go test (file) | Rust test (file) | Note |
|---|---|---|
