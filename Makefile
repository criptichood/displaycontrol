.PHONY: test test-rust test-ui check-tauri dev build-cli build-dmg status clean

test: test-rust test-ui check-tauri

test-rust:
	cargo test --workspace

test-ui:
	cd apps/desktop && npm test && npm run build

check-tauri:
	cd apps/desktop/src-tauri && cargo check

dev:
	cd apps/desktop && npm run tauri dev

build-cli:
	cargo build --release -p displayctl

build-dmg:
	./scripts/package-macos.sh

status:
	cargo run -p displayctl -- list

clean:
	cargo clean
