# WireTAP

A modern cross-platform tool for reverse engineering frame based protocols like CAN bus, MODBUS and serial.

Formerly known as CANdor.

## Features

- **Frame Discovery** - Capture and analyze CAN frames from multiple data sources
- **Signal Decoding** - Decode CAN signals using TOML-based catalog definitions
- **Catalog Editor** - Visual editor for creating and editing CAN frame/signal catalogs
- **Frame Transmission** - Send CAN frames with repeat/scheduling support
- **Multi-Protocol Support** - CAN, CAN FD, serial protocols, Modbus

## Documentation

The [user guide](docs/guide/README.md) covers each app and the hardware:

- [Installation](docs/guide/installation.md) - Download and setup instructions
- [Getting Started](docs/guide/README.md) - Overview and quick start guide
- [Supported Hardware](docs/guide/supported-hardware.md) - Compatible CAN interfaces
- [CANable Setup](docs/guide/canable-setup.md) - Firmware flashing guide

## Supported Hardware

| Device | Protocol | Platform |
|--------|----------|----------|
| ESP32-RET, M2RET, CANDue | GVRET (USB/TCP) | All |
| CANable, CANable Pro | gs_usb | All |
| CANable, CANable Pro | slcan | All |
| Native CAN interfaces | SocketCAN | Linux |

### CANable/CANable Pro: gs_usb vs slcan

CANable and CANable Pro devices support two firmware options that determine which protocol they use:

- **gs_usb** (candleLight firmware) — The device presents itself as a native USB CAN adapter using the gs_usb protocol. The host communicates directly over USB using raw packets, with no serial port involved. WireTAP talks to the device via [nusb](https://github.com/kevinmehall/nusb), a cross-platform userspace USB library.

- **slcan** (serial/LAWICEL firmware) — The device appears as a virtual serial port. CAN frames are exchanged as ASCII text commands over the serial link using the LAWICEL/slcan protocol.

**gs_usb is the recommended protocol** for several reasons:

1. **Higher throughput** — Binary USB transfers avoid the overhead of ASCII encoding/decoding each frame, so gs_usb sustains higher bus loads without dropping frames.
2. **Hardware timestamping** — gs_usb devices can provide hardware-level timestamps, giving more accurate frame timing than serial-based timestamps.
3. **No serial port configuration** — There's no baud rate, flow control, or COM port selection to get wrong. The device is detected automatically over USB.
4. **CAN FD support** — The CANable Pro with candleLight firmware supports CAN FD natively via gs_usb. slcan has no standard CAN FD extension.
5. **Cross-platform without drivers** — WireTAP's nusb integration means gs_usb works on macOS, Windows, and Linux without installing platform-specific drivers. On Linux, gs_usb devices also appear as native SocketCAN interfaces.

To use gs_usb, flash your CANable with [Elmue's CANable 2.5 firmware](https://github.com/Elmue/CANable-2.5-firmware-Slcan-and-Candlelight), which is maintained and supports both slcan and candleLight (gs_usb) modes; upstream candleLight is no longer actively developed. Elmue's [firmware updater](https://netcult.ch/elmue/CANable%20Firmware%20Update/) flashes it, and the [CANable Setup](docs/guide/canable-setup.md) page has more on flashing.

## Data Sources

- Live CAN hardware (GVRET, slcan, gs_usb, SocketCAN)
- WireTAP backend gateway (historical replay + analysis over its HTTP API, no direct database access)
- CSV file import
- In-memory buffer replay

> **Moving from a direct PostgreSQL source?** WireTAP no longer connects to a
> database itself — the backend owns it, and the app authenticates with an API
> key instead of database credentials. Existing PostgreSQL profiles are removed
> on first launch after upgrading and named in a notice. The archive-migration
> runbook lives with the backend in the WireTAP-Server repository.

## Tools

### [wiretap-can-cli](crates/wiretap-can-cli/)

A can-utils work-alike for every CAN adapter WireTAP drives (gs_usb, SLCAN, SocketCAN and GVRET) on macOS, Windows and Linux. Commands: `list`, `probe`, `dump` (`candump -L` format), `send` (`cansend` syntax), `gen` (`cangen`'s deterministic modes), `pattern` (a Test Pattern responder or initiator) and `gsusb diag` (USB descriptors and `BT_CONST`).

See [crates/wiretap-can-cli/README.md](crates/wiretap-can-cli/README.md) for build and usage instructions.

### WireTAP Server

The GVRET-compatible Raspberry Pi bridge and the TimescaleDB + API backend
gateway (binary ingest, HTTP query API, admin UI) live in the separate
WireTAP-Server repository.

## Tech Stack

- **Frontend**: React 19, TypeScript, Vite, Zustand
- **Backend**: Tauri 2 (Rust)
- **UI**: Dockview panels, `@wired-square/icons`

## Development

[CONTRIBUTING.md](CONTRIBUTING.md) covers building from source, working
against local checkouts of wslib-rs and wslib-ts, and adding a CAN adapter.

```bash
# Install dependencies
npm install

# Run tests
npm run test:watch

# Run in development mode
npm run tauri dev

# Build for production
npm run tauri build

# Build for production with dev tools (CSP enforced, console accessible)
npm run tauri:build:debug

# Clean build artifacts
rm -rf node_modules/.vite frontend/wiretap-ui/dist target
```

## Local CI

CI runs locally. `scripts/ci.sh` is the one definition: text gates, clippy
(natively and for Windows), and the Rust and frontend suites. GitHub Actions
runs only on a `v*` tag, to build and attach the release packages; `--tag`
builds what it would, so a tag that passed locally builds there too.

```bash
scripts/ci.sh          # everyday: a few minutes on a warm cache
scripts/ci.sh --tag    # adds the release builds; scripts/release.js runs it
```

`--tag` builds the commit from a `git archive` outside the checkout, so a local
`.cargo/config.toml` override never reaches it: both macOS targets as an `.app`
and an unsigned `.pkg`, and Linux for Docker's own architecture in a container
(`scripts/ci/linux.Dockerfile`). Linux on the other architecture and Windows are
reported as skipped. The output is under `target/ci-tag/`, and a pass is
recorded per clean commit, so a rerun there returns at once.

It needs `node_modules` from `npm ci`, the `x86_64-pc-windows-msvc`,
`aarch64-apple-darwin` and `x86_64-apple-darwin` targets (`rustup target add`),
and for Linux, Docker running. The host fetches the registry sources with its
own registry token; the container builds offline.

Run it before every push, once per clone:

```bash
git config core.hooksPath scripts/hooks
```

The hook refuses a dirty tree and lets a tag-only push through: the release
that made the tag ran `--tag`.

## License

MIT
