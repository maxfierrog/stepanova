# Hosting the server

How to keep a Stepanova server on a machine of your own on the internet, so
that the tablet backs up and asks questions from any network. For a server
on your computer, on the USB link or the same Wi-Fi, see the
[README](../README.md).

Before you start:

- **Whoever controls the machine can read your notes.** They are encrypted on
  the way, not on its disk. Choose a machine and a company you trust.
- Do not put a reverse proxy or a CDN in front. The server speaks TLS itself,
  with a certificate of its own that the tablet trusts by pairing; the tablet
  refuses any other. No domain name is needed, though one makes the address
  easier to type.
- A small machine does: one or two cores, and 2 GB of memory to build the
  server (it runs in far less). These steps are for Debian or Ubuntu.

## Install

```sh
sudo apt install build-essential pkg-config libssl-dev git curl
curl https://sh.rustup.rs -sSf | sh && . ~/.cargo/env
git clone https://github.com/maxfierrog/stepanova && cd stepanova
cargo build --release -p stepanova-server
sudo install target/release/stepanova-server /usr/local/bin/
sudo useradd --system stepanova
```

Put your API key in `/etc/stepanova.env`, readable by root alone, for the
server to answer AI sessions; leave the file empty for backup only:

```sh
sudo install -m 600 /dev/null /etc/stepanova.env
sudoedit /etc/stepanova.env       # ANTHROPIC_API_KEY=...
```

Write `/etc/systemd/system/stepanova.service`:

```ini
[Unit]
Description=Stepanova server
Wants=network-online.target
After=network-online.target

[Service]
ExecStart=/usr/local/bin/stepanova-server serve --dir /var/lib/stepanova --address 0.0.0.0:7830
EnvironmentFile=/etc/stepanova.env
User=stepanova
StateDirectory=stepanova
StateDirectoryMode=0700
Restart=on-failure
NoNewPrivileges=true
ProtectSystem=strict
ProtectHome=true
PrivateTmp=true

[Install]
WantedBy=multi-user.target
```

Start it, and let port 7830 through the machine's firewall, and through the
company's, if it has one in front:

```sh
sudo systemctl enable --now stepanova
journalctl -u stepanova           # "stepanova-server ... on 0.0.0.0:7830"
sudo ufw allow OpenSSH && sudo ufw allow 7830/tcp && sudo ufw enable
```

## Pair the tablet

On the tablet, open *Settings*, *Server*, choose *Another address*, and type
the machine's address or name. Then, on the machine:

```sh
sudo -u stepanova stepanova-server pair --dir /var/lib/stepanova
```

Type the code it prints on the tablet within ten minutes. Always run the
server's commands as its user, as here, so that it can still open its files.
A lost tablet is cut off with `revoke` in place of `pair`; `devices` lists
them.

To move a library you already have, stop its server, copy its whole folder to
`/var/lib/stepanova`, make it the server's (`sudo chown -R stepanova:
/var/lib/stepanova`), start the server, and pair the tablet again at the new
address: it sends only what the copy lacks.

## Back it up

The server may hold the only copy of what you unloaded from the tablet, so
keep a second one. Copy the folder while the server is stopped, so that no
file is caught half written; the tablet waits, and sends what it could not
once the server is back:

```sh
sudo systemctl stop stepanova
sudo tar -czf stepanova-$(date +%F).tar.gz --exclude=stepanova/agent \
  -C /var/lib stepanova
sudo systemctl start stepanova
```

`agent` holds only what Claude Code worked on in each session. Keep the copy
elsewhere, and as private as the notes: it holds the server's key. If you go
back to a copy, import nothing into it until each tablet has synced: a tablet
sees that the server went back by its having less than before, and then sends
what is missing.

## What answers questions

With an API key, questions go to Claude in one of two ways, and the server
says which when it starts:

- **Claude Code**, if its program is installed for the server's user, as with
  `sudo npm install -g @anthropic-ai/claude-code`. It reads the library,
  follows what a question links to, searches and reads the web, and, once you
  say yes, adds PDFs and EPUBs to the library. Where the system can confine
  it, which only macOS can so far, it runs code too; elsewhere, as on the
  machine above, it is given no shell and opens no file.
- **Claude directly**, without it, or with `--agent direct`. It answers from
  the session alone.

`--agent code` refuses to answer questions any other way than by Claude
Code.

PDFs and web pages can carry text written to trick a model, so Claude Code
runs commands only in the system's sandbox. There, it and the commands it
runs:

- write only in the session's own folder, `agent/<session>/work` in the
  library's folder, and in a folder of the question's own, removed after;
- cannot read the library's folder, your home folder, or your keychains,
  and open no terminal;
- reach no network but the server, which passes on its requests to Claude,
  so the API key never leaves the server, and fetches pages for it, from
  public addresses alone;
- can ask Claude only for the tools the server gave it, and the commands it
  runs cannot use the library's tools themselves;
- load none of your own Claude Code settings, memory, hooks or plugins.

Its tools add to the library and fill in what it says of a work (who wrote
it, when, what it is about); they never delete or unpair, or change what a
document says. The server's log has a line for each use of one, with the
question it was for. It is told to ask you before it adds anything; the
server itself only holds it to ten documents a question. What the sandbox
does not stop is a tricked model putting words it has read into a web search
or a page's address.

Each question is held to `--question-dollars` (5), `--question-minutes`
(30) and `--question-turns` (200 requests to the model): near them, it is
told to answer with what it has. One whose code takes more than 6 GB of
memory, 4 GB of disk or 256 processes is ended. `--daily-tokens` holds for
the day. Every request reads the question so far again, which counts in
full toward the day's tokens though it costs a tenth or less, so Claude
Code needs a higher limit than direct questions do.

`--unconfined` runs it with no sandbox, as the server's own user: it can
then manage the machine, and so can whatever tricks it. No device can turn
this on. If you want it, give the server a user of its own on a machine
that holds nothing else you would miss.

## Update

```sh
git pull && cargo build --release -p stepanova-server
sudo install target/release/stepanova-server /usr/local/bin/
sudo systemctl restart stepanova
```
