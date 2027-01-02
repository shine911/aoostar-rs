# Installation

There are multiple ways to install the `asterctl` CLI tool. Choose any one of the methods below that best suit your needs.

Please note that Linux has been tested most thoroughly; Windows support is newer, see [Windows](windows/README.md)
for build steps and the additional `hwbridge` sensor tool.

## Pre-compiled binaries

Executable binaries are available for download on the [GitHub Releases page](https://github.com/shine911/aoostar-rs/releases).
Download the binary for your platform (only Linux available at the moment) and extract the archive.
The archive contains the `asterctl` and `aster-sysinfo` executables which you can run.

## Build from source using Rust

To build the `asterctl` and `aster-sysinfo` executables from source, you will first need to install Rust and Cargo.
Follow the instructions on the [Rust installation page](https://www.rust-lang.org/tools/install).
At least Rust version 1.92 is required. For `aster-launcher` you also need Node.js 20+ with npm to build the Svelte/Vite frontend in `crates/aster-launcher/ui` (see the main README).

The project contains IDE settings for [RustRover](https://www.jetbrains.com/rust/) (or other JetBrain IDEs with the Rust
plugin) to get you up and running in no time. This is not a requirement, everything can be easily built on the command line.

Once you have installed Rust, the following commands can be used to build `asterclt` and all other binaries:

1. On Linux, install required build dependencies (shown for Debian/Ubuntu; `aster-launcher` is now a Tauri v2 app with a Svelte/Vite UI, so it additionally needs WebKitGTK 4.1, GTK3 and Node.js 20+):

```shell
sudo apt install build-essential git pkg-config libudev-dev libdbus-1-dev \
  libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev nodejs npm
```

Install the Svelte/Vite frontend (`npm ci && npm run build` in
`crates/aster-launcher/ui`) before plain `cargo build` commands; see the main
README for the full Linux/Windows build and packaging instructions.

2. Checkout project:

```shell
git clone https://github.com/shine911/aoostar-rs.git
cd aoostar-rs
```

3. Build

A release build is highly recommended, as it significantly improves graphic rendering performance:

```shell
cargo build --release
```

The binaries will be located in the `./target/release` folder.

Debian packages (`.deb`), Fedora RPMs and an Arch PKGBUILD are available; see the main README.

See [Linux systemd Service](linux/) on how to automatically switch off the LCD at boot up.

## Contributing

Pull requests are welcome. For major changes, please open an issue first to discuss what you would like to change.
