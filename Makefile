.PHONY: build build-ohos run run-debug test check clean install-deps

build:
	cargo build --release -p figma-finnos

build-ohos:
	./scripts/build-ohos.sh arm64

run:
	cargo run --release -p figma-finnos

run-debug:
	RUST_LOG=debug cargo run -p figma-finnos

test:
	cargo test -p figma-fonts -p figma-mcp -p figma-ohos

check:
	cargo check --workspace

clean:
	cargo clean

install-deps:
	sudo dnf install -y gtk3-devel webkit2gtk4.1-devel libsoup3-devel pkgconf-pkg-config
