.PHONY: setup build package test test-server test-web test-e2e icons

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

# Draws the PNG icons again after a change to icon.svg.
icons:
	cd e2e && for size in 180 192 512; do \
		npx playwright screenshot --viewport-size=$$size,$$size \
			file://$(CURDIR)/web/public/icon.svg ../web/public/icon-$$size.png; \
	done
