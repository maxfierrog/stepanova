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

Write `/etc/systemd/system/stepanova.service`. `--daily-tokens` is the most
that questions may spend in a day:

```ini
[Unit]
Description=Stepanova server
Wants=network-online.target
After=network-online.target

[Service]
ExecStart=/usr/local/bin/stepanova-server serve --dir /var/lib/stepanova --address 0.0.0.0:7830 --daily-tokens 500000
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

The tablet holds your notes too, but a second copy costs little. Copy the
folder while the server is stopped, so that no file is caught half written;
the tablet waits, and sends what it could not once the server is back:

```sh
sudo systemctl stop stepanova
sudo tar -czf stepanova-$(date +%F).tar.gz -C /var/lib stepanova
sudo systemctl start stepanova
```

Keep the copy elsewhere, and as private as the notes: it holds the server's
key.

## Update

```sh
git pull && cargo build --release -p stepanova-server
sudo install target/release/stepanova-server /usr/local/bin/
sudo systemctl restart stepanova
```
