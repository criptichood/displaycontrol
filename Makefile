.PHONY: test test-rust test-ui check-tauri check-version dev build-cli build-dmg build-dmg-universal status clean

test: test-rust test-ui check-tauri

test-rust:
	cargo test --workspace

test-ui:
	cd apps/desktop && npm test && npm run build

check-tauri:
	cd apps/desktop/src-tauri && cargo check

check-version:
	python3 scripts/check-version.py

dev:
	cd apps/desktop && npm run tauri dev

build-cli:
	cargo build --release -p displayctl

build-dmg:
	./scripts/package-macos.sh

build-dmg-universal:
	./scripts/package-macos.sh universal-apple-darwin

status:
	cargo run -p displayctl -- list

clean:
	cargo clean
