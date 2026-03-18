# local-proxy-rs

`local-proxy-rs` is a standalone Rust implementation of the SDGO local proxy.

It keeps the existing traffic split:

- TCP goes directly to the game server
- UDP is rewritten locally and forwarded over HY2
- `0x09FB` room setup frames are rewritten so the client talks to the local UDP mux

## Build

```bash
cargo build --release
```

## Run

```bash
./target/release/local-proxy-rs \
  --listen-tcp 127.0.0.1:34003 \
  --upstream-tcp 34.96.150.192:4003 \
  --listen-udp 127.0.0.1:37010 \
  --upstream-udp 34.96.150.192:37000 \
  --hy2-host 34.96.150.192 \
  --hy2-port 4433 \
  --hy2-password '<hy2 password>' \
  --hy2-target-udp 127.0.0.1:37000 \
  --log-level info
```

## Release

Push a tag like `v0.1.0` to trigger the GitHub Actions release workflow. It builds and uploads release artifacts for:

- Linux `x86_64-unknown-linux-gnu`
- macOS `x86_64-apple-darwin`
- Windows `x86_64-pc-windows-msvc`
