# Toolchain

How to build for, emulate, and deploy to the reMarkable Paper Pro. Facts here
were collected as of 2026-11-20; device software moves quickly, so re-check
versions before relying on them.

## Target device

| Property       | Value                                                      |
| -------------- | ---------------------------------------------------------- |
| Device         | reMarkable Paper Pro, codename `ferrari`                   |
| SoC            | NXP i.MX 8M Mini, 4x Cortex-A53 (aarch64)                  |
| Display        | 11.8" color e-ink, 1620x2160 portrait                      |
| OS             | reMarkable OS ("Codex"), Yocto-based Linux with glibc      |
| Stock UI       | `xochitl`, Qt 6 / Qt Quick, started by systemd             |
| Rust target    | `aarch64-unknown-linux-gnu`                                |

Verified in the emulator (below):

| Software  | OS                     | glibc | Qt     |
| --------- | ---------------------- | ----- | ------ |
| 3.27.1.0  | `5.7.121 (scarthgap)`  | 2.39  | 6.8.2  |
| 3.29.1.0  | `6.0.112 (wrynose)`    | 2.43  | 6.10.3 |

Verified on hardware: a Paper Pro on 3.29.1.1831 (`6.0.112 (wrynose)`, Qt
6.10.3). Its input devices are `snvs-powerkey` (`event0`), `Hall effect
sensors` (`event1`), `Elan marker input` (`event2`), and `Elan touch input`
(`event3`).

The display platform plugin is `/usr/lib/plugins/platforms/libepaper.so`, and
the e-paper engine is `/usr/lib/plugins/scenegraph/libqsgepaper.so`. The shell
is BusyBox, so some GNU tools (such as `ldd`) are missing.

The Paper Pro Move (`chiappa`, 954x1696) is a sibling device and not a target
yet.

## Cross-compiling

The default path needs no reMarkable SDK:

```sh
brew install zig                  # or your platform's package manager
cargo install cargo-zigbuild
cargo device                      # alias defined in .cargo/config.toml
```

The output is `target/aarch64-unknown-linux-gnu/release/stepanova`. The alias
targets glibc 2.35 as a floor, which is older than the device's glibc (2.39)
and therefore safe. CI also builds this binary and uploads it as an artifact. This works for pure-Rust code and for C code built from source.

For the emulator, `cargo emu` builds the same code with thin
LTO into `target/aarch64-unknown-linux-gnu/emu/stepanova`: a rebuild takes
about a minute instead of a quarter of an hour. Ship only the release build.

### Official SDK (only when linking device libraries)

If Stepanova ever links against libraries that exist only on the device (for
example Qt 6 with the `epaper` platform plugin), use reMarkable's official SDK,
which provides a cross-compiler and sysroot. The SDK only runs on Linux, so on
macOS use a Linux container. Since OS 3.27 there are aarch64-host builds, which
run natively in an arm64 container on Apple Silicon. Download links and the
mapping of SDK versions to OS versions are at
<https://developer.remarkable.com/links>. Use the SDK that matches the device's
OS version.

## Emulator

reMarkable publishes no emulator. [`rmemu`](https://github.com/aetherino/rmemu)
(unofficial, MIT) runs the stock Paper Pro root filesystem in an arm64 Docker
container with a shim faking the e-ink controller, pen, touch, and buttons. It
provides a browser simulator and a CLI for screenshots and input injection
(including pen strokes with pressure), which suits agent-driven testing.

Requirements: Apple Silicon or arm64 Linux, Docker, Node 20+. Intel hosts are
not supported.

```sh
git clone https://github.com/aetherino/rmemu ../rmemu
cd ../rmemu
cd ../stepanova
scripts/emulator.py ../rmemu 3.29.1.0   # downloads firmware (~220 MB), builds the image
cd ../rmemu
bin/rmemu start 3.29.1.0
bin/rmemu open                # simulator at http://127.0.0.1:7777
bin/rmemu push ../stepanova/target/aarch64-unknown-linux-gnu/release/stepanova /home/root/stepanova
bin/rmemu ssh /home/root/stepanova
```

`scripts/emulator.py` provisions any version in
[codexctl's firmware index](https://github.com/Jayy001/codexctl), which tracks
releases more closely than rmemu's built-in `setup` command. CI smoke-tests
every supported version (see `.github/workflows/ci.yml`).

Caveats:

- It is a young, single-maintainer project. Treat it as a convenience, not a
  ground truth; the real device is the final arbiter.
- E-ink refresh behavior and colors are approximated, not exact.
- Wi-Fi, cloud sync, Bluetooth, and the Type Folio keyboard are not emulated.
- Firmware images are reMarkable's property. Never commit or redistribute them
  (they are gitignored).

## Running on the device

1. Enable developer mode: *Settings → General → Paper Tablet → Software →
   Advanced → Developer Mode*. **This factory-resets the device**, shows a
   warning on every boot, and can only be undone through recovery mode. Sync
   your documents first.
2. Find the root password under *Settings → General → Help → About →
   Copyrights and Licenses*, in the *General Information* section. If it is
   not there, developer mode is not on; SSH then accepts connections but
   drops them before logging in.
3. Connect over USB and copy the binary:

   ```sh
   scp target/aarch64-unknown-linux-gnu/release/stepanova root@10.11.99.1:/home/root/
   ssh root@10.11.99.1 /home/root/stepanova
   ```

Notes:

- The root filesystem is read-only. Keep everything under `/home/root`.
- The Paper Pro is encrypted, and `xochitl` is needed at boot to unlock it.
  Never disable the `xochitl` service; stopping it temporarily
  (`systemctl stop xochitl`) is fine.

## Backup server

The server keeps the library in a directory and answers on an address:

```sh
cargo run -p stepanova-server -- serve --dir ~/stepanova-library --address 10.11.99.2:7830
```

The server answers only the devices paired with it. To pair one, open
*Settings → Library* on the device, choose the server, make a code on the
server's computer, and type it:

```sh
cargo run -p stepanova-server -- pair --dir ~/stepanova-library
```

`pair` writes the code's secret to the library's folder, where a running
server finds it; no code is ever given over the network. A code is eight
letters, holds ten minutes, and serves once. The
device keeps the server's address and the token pairing gave in the `bond`
file of its store (`/home/root/.local/share/stepanova/bond`), and backs up
from then on; Unpair forgets the token and keeps the address. Over USB
the computer has an address on the `10.11.99.*` network (the device is
`10.11.99.1`; `ifconfig` on the computer shows its own), so the address
reads like `https://10.11.99.2:7830`; from the emulator's container it is
`https://host.docker.internal:7830`.
Without a server the device keeps to itself. It pushes every document at
start and after each checkpoint, and pulls at start and every fifteen
minutes, so a wiped store paired again restores the library.

The server speaks only TLS. The first time it opens its directory it
makes a self-signed certificate and keeps it there (`tls.der`, and its key
in `tls.key`, readable by its owner alone); it prints the certificate's
fingerprint as it starts. No authority signs it: pairing proves to the
device that the server showing it knows the code, and the device then pins
it, refuses any other after ("not the one paired with"), and shows its
fingerprint under Settings, Library.
Deleting `tls.der` and `tls.key` makes a new certificate, which paired
devices then refuse. The certificate is also how a device tells one server
from another: with a new one it is another server, for which a device that
holds documents makes another library.

A device holds a library for each server it is paired with. Pairing takes
the library the device is inside to a server that holds nothing, or that had
it before; one that holds documents gets a library of its own, unless the one
the device is inside is empty. So nothing is ever merged. Settings, Library,
New library always makes one. A library is called what its home is, and a new
one's home is called by its server's address until it is renamed. The bin of a
library there removes it from the device, never the first; its server keeps
it, and lists the device until that is revoked.

`serve --open` answers every device, paired or not: for the emulator, or a
link no one else is on. It starts only at an address of this computer or of a
private network.

`devices --dir ~/stepanova-library` lists the devices paired with the
server by identity, and `revoke --dir ~/stepanova-library <start of one>`
unpairs one, as for a lost tablet: its token is refused from then on,
even by the server already running. Unpair on the device keeps its token
for Undo; revoking is the server's side.

The agent answers sessions' questions, and runs what is scheduled in them by
the tablet's clock while the server is up, when `ANTHROPIC_API_KEY` is set for
`serve`. The tiers' models are `--strongest`, `--balanced` and `--fast`
(Claude Opus 5.5, Sonnet 5.5 and Haiku 5.5 unless given). Formulas in its
replies are drawn by MathJax through Node; without it they show as LaTeX:

```sh
npm install --prefix ~/stepanova-mathjax mathjax-full@3
cargo run -p stepanova-server -- serve --dir ~/stepanova-library --mathjax ~/stepanova-mathjax
```

A question reads its session up to about `--budget` tokens (100,000 unless
given), its earliest turns left out past that, and `--long-cache` keeps
what it reads cached an hour rather than five minutes, which pays when a
session's questions come minutes apart. `--daily-tokens` caps what the
tiers spend in a day (UTC), all told: 5,000,000 tokens unless given, ten
read from the cache counting as one, and 0 for no cap. Past it, a question fails at once, saying why, and can be
sent again after midnight; the Agent pane shows each tier's spending.

To try sessions on a device or the emulator without spending API credit,
`serve --canned answer.md` answers every question with that file's
Markdown, four seconds after it is asked, and takes precedence over the
key.

`STEPANOVA_MATHJAX=~/stepanova-mathjax cargo test -p stepanova-server` also
runs the test that draws formulas with it.

## Display and input

Stepanova stops `xochitl` and drives reMarkable's e-paper engine directly; see
`crates/device/src/os/vendor.rs`. It resolves private symbols of the vendor
engine at runtime, so each firmware release can break it; CI smoke-tests every
supported version in the emulator. The device binary handles
the takeover itself. To try it in the emulator:

```sh
cargo device
cd ../rmemu
bin/rmemu push ../stepanova/target/aarch64-unknown-linux-gnu/release/stepanova /home/root/stepanova
bin/rmemu ssh '(nohup /home/root/stepanova > /tmp/stepanova.log 2>&1 &)'
bin/rmemu draw 300,500 900,450 1200,700 --pressure 0.7
bin/rmemu screenshot shot.png --scale 0.25
bin/rmemu power                   # puts Stepanova to sleep, and wakes it
bin/rmemu ssh 'killall -TERM stepanova'   # restarts xochitl
bin/rmemu ssh 'cat /tmp/stepanova.log'
```

On a device, run it the same way over SSH. Exit from Settings, with a
five-finger tap, or, if nothing else works, by holding the power button for
five seconds. While a passcode locks the screen, ending the process in any
way restarts the tablet, since the stock UI would come up unlocked: remove
`/run/stepanova.locked` first to have it back instead. A forgotten passcode
goes with `/home/root/.local/share/stepanova/passcode`. If the process is killed hard, bring the stock UI back with
`ssh root@10.11.99.1 systemctl start xochitl`.

Input device numbering differs between the emulator (pen on `event1`) and the
device (pen on `event2`), so devices are always found by name.
