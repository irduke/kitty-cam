.PHONY: setup build test test-server test-certificates test-web test-e2e

setup:
	cd web && npm ci
	cd e2e && npm ci

build:
	cd web && npm run build
	cd server && cargo build --release --locked

test: test-server test-web test-e2e

test-server:
	cd server && cargo fmt --check
	cd server && cargo clippy --all-targets --locked -- -D warnings
	cd server && cargo test --locked

# Needs Go, to install Pebble, the test server that Let's Encrypt provides.
test-certificates: export GOBIN = $(CURDIR)/server/target/pebble
test-certificates:
	go install github.com/letsencrypt/pebble/v2/cmd/pebble@v2.10.3
	cd server && PATH="$(GOBIN):$$PATH" cargo test --locked --test https -- --ignored

test-web:
	cd web && npm test

test-e2e: build
	cd e2e && npm test
