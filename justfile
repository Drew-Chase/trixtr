set windows-shell := ["powershell.exe", "-NoProfile", "-NoLogo", "-Command"]
set shell := ["bash", "-c"]

# Debug builds start Vite themselves and look it up on PATH.
export PATH := justfile_directory() / "node_modules" / ".bin" + (if os_family() == "windows" { ";" } else { ":" }) + env("PATH")

@default:
    just --list

# Install the frontend dependencies
install:
    pnpm install

# Run the server on :3699, with Vite and hot reload
dev: install
    cargo run

# Type-check the frontend and lint the backend
lint:
    pnpm exec tsc --noEmit
    cargo clippy --all-targets

# Run the backend tests
test *args:
    cargo test {{ args }}

# Build the frontend, then the release binary that embeds it
build: install
    pnpm run build:frontend
    cargo build --release
