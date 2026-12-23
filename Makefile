.PHONY: setup build build-web package test test-server test-certificates test-web test-e2e test-deploy icons

setup:
	cd web && npm ci
	cd e2e && npm ci

build: build-web
	cd server && cargo build --release --locked

build-web:
	cd web && npm run build

test: test-server test-web test-e2e test-deploy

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

test-deploy:
	deploy/test-update.sh

package: build-web
	rm -f target/kittycam_*_arm64.deb
	deploy/package.sh
	deploy/test.sh target/kittycam_*_arm64.deb

# Draws the PNG icons again after a change to icon.svg.
icons:
	cd e2e && for size in 180 192 512; do \
		npx playwright screenshot --viewport-size=$$size,$$size \
			file://$(CURDIR)/web/public/icon.svg ../web/public/icon-$$size.png; \
	done
