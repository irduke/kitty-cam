.PHONY: setup build package test test-server test-web test-e2e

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

test-web:
	cd web && npm test

test-e2e: build
	cd e2e && npm test

package: build
	deploy/package.sh
	deploy/test.sh target/kittycam_*_arm64.deb
