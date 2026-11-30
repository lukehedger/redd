.PHONY: verify fmt lint test mutants

# Every check CI runs on every change. Run it before you hand over a change.
# The tests include the self-check: redd must score Ready on its own repo.
verify: fmt lint test

fmt:
	cargo fmt --check

lint:
	cargo clippy --all-targets --locked -- -D warnings

test:
	cargo test --locked

# Mutation tests on the whole core. Slow, so not part of verify.
mutants:
	cargo mutants --file 'src/core/**' --output target
