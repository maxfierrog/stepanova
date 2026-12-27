# Stepanova

Stepanova is a note-taking and knowledge application for the reMarkable Paper
Pro that unifies knowledge creation (writing, drawing, markup) with organized
information retrieval through agentic AI.

Its core idea is the **selection**: any region of any document can be linked
from any other document, where it renders inline and stays clickable. Prompts
work the same way. Every selection included in a prompt carries a reference to
its source document and its location inside it, recursively, so the agent sees
exactly what you see.

The design is developed incrementally through experimentation on the
device. Notes, PDFs, EPUBs, links and versions, AI sessions, search, and backup to
a server of your own all work on the emulator, and have begun to be tried
on a tablet: treat a first run there as a trial.

## Layout

| Path             | Crate              | Purpose                                                 |
| ---------------- | ------------------ | ------------------------------------------------------- |
| `crates/core`    | `stepanova-core`   | Platform-independent model shared by device and server. |
| `crates/draw`    | `stepanova-draw`   | Drawings and type that device and server set alike.     |
| `crates/ui`      | `stepanova-ui`     | The interface's parts and bubbles, drawn alike by both. |
| `crates/epub`    | `stepanova-epub`   | Reads EPUBs, for the device and the server.             |
| `crates/pdf`     | `stepanova-pdf`    | Reads PDFs, for the device and the server.              |
| `crates/device`  | `stepanova-device` | Client running on the Paper Pro (binary `stepanova`).   |
| `crates/server`  | `stepanova-server` | Self-hosted server: agent harness, rendering, storage.  |

## Building

```sh
cargo build                   # host build of the whole workspace
cargo test                    # run tests
cargo device                  # cross-compile the device client for the Paper Pro
```

Cross-compilation, the emulator, and deploying to a device are covered in
[`docs/toolchain.md`](docs/toolchain.md).

## Trying it on a tablet, over USB

It takes [Rust](https://rustup.rs), and for the tablet's program Zig and
`cargo-zigbuild` too, as [`docs/toolchain.md`](docs/toolchain.md) says. Run
everything from this folder.

1. Turn on developer mode on the tablet (*Settings → General → Paper
   Tablet → Software → Advanced*). **This factory-resets it**: sync your
   documents first. The root password is then under *Settings → General →
   Help → About → Copyrights and Licenses*.
2. Plug the tablet in, awake, and start the server on your computer, on the
   USB link's address: there is none without the cable. Keep its
   library out of folders that are synced or backed up while it runs, as
   that copies files half written: `--vault` keeps a second copy, as
   [`docs/hosting.md`](docs/hosting.md) says. With `ANTHROPIC_API_KEY` set,
   AI sessions are answered, by Claude Code, which is to be installed;
   `--daily-tokens` caps what they spend in a day:

   ```sh
   cargo run --release -p stepanova-server -- serve \
       --dir ~/Stepanova --address 10.11.99.2:7830
   ```

3. Build the client and run it on the tablet:

   ```sh
   cargo device
   scp target/aarch64-unknown-linux-gnu/release/stepanova root@10.11.99.1:/home/root/
   ssh root@10.11.99.1 /home/root/stepanova
   ```

4. On the tablet, swipe in from the left edge for Settings, open *Library*,
   choose `10.11.99.2`, make a code on your computer, and type it:

   ```sh
   cargo run --release -p stepanova-server -- pair --dir ~/Stepanova
   ```

5. PDFs and EPUBs filed on your computer reach the tablet when it next syncs:
   within a quarter of an hour, or at once by *Sync now* in Settings,
   *Library*:

   ```sh
   cargo run --release -p stepanova-server -- import --dir ~/Stepanova ~/Books/one.pdf ~/Books/two.epub
   ```

6. For its clock, the tablet asks ipinfo.io, every six hours, which time
   zone its internet address is in. The question carries
   nothing else. *Settings*, *Display*, *Fixed* stops it.
7. *Exit to reMarkable*, at the foot of Settings, returns to the stock
   interface until five fingers are held on the screen, or the tablet is next
   woken. After the tablet restarts, the stock interface stays until
   Stepanova is started again, as in the third step.
8. A newer build takes the place of the one that runs, which cannot be
   written over:

   ```sh
   scp target/aarch64-unknown-linux-gnu/release/stepanova root@10.11.99.1:/home/root/stepanova.new
   ssh root@10.11.99.1 'killall stepanova; sleep 5; killall stepanova; mv stepanova.new stepanova && ./stepanova'
   ```

   Leave some minutes between one and the next: started five times within
   ten, the tablet restarts itself.
9. To be rid of it:

   ```sh
   ssh root@10.11.99.1 'killall stepanova; sleep 5; killall stepanova; rm -r stepanova stepanova.log .local/share/stepanova'
   ```

   **This removes what the tablet holds**: what had not reached the server
   is gone. The library stays in the server's folder on your computer until
   you remove that.

[`docs/toolchain.md`](docs/toolchain.md) has the details, and
[`docs/hosting.md`](docs/hosting.md) how to keep the server on a machine on
the internet instead, reached from any network.

## Contributing

See [`CONTRIBUTING.md`](CONTRIBUTING.md). Contributions require agreeing to the
[Contributor License Agreement](CLA.md).

## License

Stepanova is licensed under the [GNU Affero General Public License v3.0 or
later](LICENSE).

Stepanova is an independent project and is not affiliated with or endorsed by
reMarkable AS. "reMarkable" and "reMarkable Paper Pro" are trademarks of
reMarkable AS.
