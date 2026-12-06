.PHONY: help fmt fmt-check lint lint-windows test cov deny ci build release \
        run ui devices inputd inputd-nograb spikes

WIN_TARGET := x86_64-pc-windows-gnu

help:              ## Show targets
	@grep -E '^[a-z-]+:.*##' $(MAKEFILE_LIST) | awk -F':.*## ' '{printf "  %-14s %s\n", $$1, $$2}'

fmt:               ## Format code
	cargo fmt --all

fmt-check:         ## Check formatting
	cargo fmt --all -- --check

lint:              ## Clippy, warnings are errors
	cargo clippy --workspace --all-targets -- -D warnings

lint-windows:      ## Clippy for the Windows target (cross-check from Linux)
	cargo clippy --workspace --all-targets --target $(WIN_TARGET) -- -D warnings

test:              ## Run all tests
	cargo nextest run --workspace

cov:               ## Coverage report (target/llvm-cov/html/index.html)
	cargo llvm-cov nextest --workspace --html

deny:              ## Licenses, advisories, sources
	cargo deny check

ci: fmt-check lint lint-windows test deny  ## Everything CI runs

build:             ## Debug build
	cargo build --workspace

release:           ## Release build
	cargo build --workspace --release

run:               ## Run the agent (waits for keywiz-inputd, reconnects when it restarts)
	cargo run -p keywiz -- run

ui:                ## Open the settings editor
	cargo run -p keywiz -- ui

devices:           ## List keyboards keywiz-inputd would grab (sudo)
	cargo build -p keywiz-inputd && sudo ./target/debug/keywiz-inputd list-devices

inputd:            ## Run the input service in dev mode (sudo)
	cargo build -p keywiz-inputd && sudo ./target/debug/keywiz-inputd serve --allow-uid $$(id -u)

inputd-nograb:     ## Same, but without grabbing keyboards (safe while developing)
	cargo build -p keywiz-inputd && sudo ./target/debug/keywiz-inputd serve --allow-uid $$(id -u) --no-grab

spikes:            ## Build the Phase 0 spikes (spikes/README.md)
	cd spikes && cargo build
