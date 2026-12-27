# Hosting the server

How to keep a Stepanova server where the tablet reaches it from any network,
with a second copy of all it holds that a server on any other machine can
start from. For a server on your computer, on the USB link or the same Wi-Fi,
see the [README](../README.md).

- **Whoever controls the machine can read your notes.** They are encrypted on
  the way and in the vault, not on the machine's disk. Choose a machine and a
  company you trust.
- Put no reverse proxy or CDN in front. The server speaks TLS itself, with a
  certificate of its own that the tablet trusts by pairing; the tablet
  refuses any other. No domain name is needed, though one makes the address
  easier to type and lets the server move without the tablet being told.
- The tablet itself lets nobody in: Stepanova opens no port there. The SSH of
  developer mode answers on the USB link alone, unless someone has run
  `rm-ssh-over-wlan on` on it; `off` closes it again.
- A small machine does: one or two cores and 2 GB of memory. The server uses
  little; each question runs a Claude Code of its own beside it.
- Building needs more, about 4 GB: with less, have [another computer
  build](#from-another-computer).

## The vault

A vault is a second copy of the whole library: every document and version,
who is paired, the server's certificate, and what sessions worked on. It is
kept by [restic](https://restic.net) (0.18 or later), encrypted before it
leaves the machine, and brought up to date within about five minutes of any
change, and once more as the server ends. Each copy holds only what is new.
It can be anywhere restic can write:

| Place                      | `STEPANOVA_VAULT`                             |
| -------------------------- | --------------------------------------------- |
| Any S3-compatible bucket   | `s3:https://HOST/BUCKET`                      |
| Google Drive, through rclone | `rclone:drive:Stepanova`                    |
| A disk, or a mounted share | `/mnt/stepanova`                              |
| A machine you reach by SSH | `sftp:user@host:/stepanova`                   |

A share or a disk has to be there before the server starts for the first
time. If it is missing later, the server goes on without and says so in its
log; it begins no second vault. To begin a new one on purpose, remove
`vault/held` from the library's folder first. The server has to be let at the
folder, and so at rclone's settings or an SSH key, if the vault takes those:
with Docker, name them under `volumes` in `compose.yaml`; under systemd,
give the folder in `ReadWritePaths=`.

A bucket is the least to look after. Give the server a key to that bucket
alone, and have the bucket keep what is deleted for some weeks, so that
whoever breaks into the server cannot empty the vault for good. Google Drive
works too, but takes a client of your own at Google first, as
[rclone](https://rclone.org/drive/#making-your-own-client-id) says; while
that is only being *tested*, Google ends its access after seven days.

What a server starts from is two lines:

```sh
stepanova-server recovery --dir DIR
```

```
STEPANOVA_VAULT=s3:https://...
STEPANOVA_VAULT_KEY=...
```

**Keep them where neither the server nor the vault is**, such as in a
password manager, with the bucket's own key. Without them, nobody can read
the vault, you included. If they get out, begin a new vault at another place,
and empty the old one: its key cannot be changed for what was copied.

The vault has what the server's folder has, and that lets go of nothing by
itself: what you delete leaves the library, and what it held, and every
version it had, stays in the folder and in the vault.

Only you can have it let go of something for good, on a tablet: Settings,
Storage, Server lists the documents deleted, and those with old versions. The
file goes from the folder a day after, and from the vault within the day that
follows, with every copy that was made before: from then on, the vault goes
back no further than that. Versions with a number, and those another document
links to, stay.

## On a machine on the internet

With Docker, on Debian or Ubuntu, from this repository:

```sh
install -m 600 /dev/null stepanova.env
$EDITOR stepanova.env
docker compose up -d --build
docker compose logs
```

`stepanova.env` is all the server is told. Without the first line, it keeps a
library with no AI sessions:

```sh
ANTHROPIC_API_KEY=...
STEPANOVA_VAULT=s3:https://HOST/BUCKET
AWS_ACCESS_KEY_ID=...
AWS_SECRET_ACCESS_KEY=...
```

This begins a new vault, whose key `recovery` prints. To start from a vault
that is there, add its key, `STEPANOVA_VAULT_KEY=...`.

It answers on port 443, as many public networks let nothing else through,
and by IPv4 alone: give a domain name an A record and no AAAA.
Let that through the company's firewall, if it has one in front; SSH needs a
key rather than a password, and nothing else needs to be open.

The container may make namespaces of its own, which Docker otherwise forbids:
the sandbox that Claude Code runs in is made of them. On Ubuntu 24.04 and
later, whose AppArmor forbids it too, first:

```sh
echo kernel.apparmor_restrict_unprivileged_userns=0 \
  | sudo tee /etc/sysctl.d/60-stepanova.conf && sudo sysctl --system
```

On any system, so that a command cannot look into the memory of the program
it was started by:

```sh
echo kernel.yama.ptrace_scope=1 \
  | sudo tee /etc/sysctl.d/61-stepanova.conf && sudo sysctl --system
```

Set a spending limit for the API key where you made it, too: the server's own
limits hold what it asks, not what a key that got out does.

The server says as it starts whether questions run `in a sandbox`. Where it
cannot make one, it still answers them, with no shell.

### From another computer

A machine too small to build on is given the image as it is, over SSH, and
needs only `compose.yaml` and `stepanova.env` in a folder there. In this
repository on the other computer:

```sh
docker build --platform linux/amd64 -t stepanova .
docker save stepanova | gzip | ssh MACHINE 'gunzip | docker load'
ssh MACHINE mkdir -p stepanova && scp compose.yaml MACHINE:stepanova/
```

`linux/amd64` is most rented machines, `linux/arm64` those with ARM
processors; `uname -m` on it says `x86_64` or `aarch64`. A Mac builds both,
the first in half an hour rather than minutes. Then, on the machine, in that
folder, now and at each update:

```sh
docker compose up -d --no-build
```

### Pair the tablet

On the tablet, open *Settings*, *Library*, choose *Another address*, and type
the machine's address with `:443` after it. Then, on the machine:

```sh
docker compose exec stepanova stepanova-server pair
```

Type the code it prints on the tablet within ten minutes. A lost tablet is cut
off with `revoke` in place of `pair`; `devices` lists them, and `list` what
the library holds.

### Another library

A server has one library. For another, to keep work apart from the rest, say,
start a second server with a folder and an address of its own, and on the
tablet open *Settings*, *Library*, *New library*, which pairs with it as
above. The tablet holds each on its own: nothing goes from one to the other,
and only the one that is open syncs.

Give it a vault of its own too, at another place and with no
`STEPANOVA_VAULT_KEY` at first. With the lines of the first server it would
take that one's library over, as a new machine does.

## Taking documents out

`list` tells what the library holds, and `export` writes a document as a file,
or `--all` of them, into the folder it is run in. A document is meant by its
title, by words of its title, its authors or its tags, or by the start of its
id, as `list` has it. It leaves as it was when it last synced:

```sh
stepanova-server export --dir ~/Stepanova on rivers
```

| `--to`      | What it is                                                  |
| ----------- | ----------------------------------------------------------- |
| `pdf`       | Any document as it looks, with its writing, in pages        |
| `png`       | The same, a folder with a picture of each page              |
| `md`        | Any document in words, a folder with a Markdown file        |
| `stepanova` | Any document, with its writing, for another Stepanova       |
| `original`  | The PDF or EPUB as it came, with nothing written on it      |

Without `--to`, it leaves as a PDF, whose words can be searched and copied. A
link in it leads to its place in the same file, and a book keeps its table of
contents. A PDF nobody wrote on leaves as it came. An EPUB has the pages it has
on the tablet, held upright, at the size of text chosen there.

In words, a document is what is highlighted and quoted in it, by page or by
chapter, and a session its answers. What is written by hand has no words, so
the page or the question it is on goes along as a picture, as bubbles do. With
`--all`, links lead from one document to another.

A document in a `.stepanova` file is cut loose from the library: a link to
another document is a copy there, unless `--linked` takes along what it links
to, and a bubble that changes the library or the tablet is left out. A document
kept out of the library goes along only with `--hidden`. The command says what
went along and what did not, for each. Whoever has the file has all that is in it, but not
what a cut-out picture hides, and nothing of the rest of the library.

A tool preset, the panels of a kind of document, the library's pages and a
scheduled job can go to someone else as well, each in a `.stepanova` file of its
own. `list` has them after the documents, as they are on the tablet that was set
last:

```sh
stepanova-server export --dir ~/Stepanova --to stepanova field sketching
```

From a container, it leaves through a pipe, a folder as a tar:

```sh
docker compose exec -T stepanova stepanova-server export --to original on rivers -o - > rivers.pdf
docker compose exec -T stepanova stepanova-server export --to original --all -o - | tar x
```

## Taking documents in

`import` files a PDF, an EPUB or a `.stepanova` file as new documents, whether
the server is running or not, and tablets get them as they next sync:

```sh
stepanova-server import --dir ~/Stepanova rivers.pdf "Field notes.stepanova"
docker compose exec -T stepanova stepanova-server import - < "Field notes.stepanova"
```

They are in the library's home, to be moved from there, unless you say which
space they go into, which is made if it is not there:

```sh
stepanova-server import --dir ~/Stepanova --space Math/algebra groups.pdf
```

What comes in a `.stepanova` file is yours to go on with: to write in, and, in
a session, to ask more. All of it is taken in, or nothing, if any of it is
damaged, or more than a tablet can show. It replaces nothing: what a friend
sends back is another document. The agent is told that what such a session held
when it came was not written by you.

A preset, panels, pages or a job do nothing when they come: they wait in a
session, *From a file*, on the tablet that was set last, each with a button, and
with all that a job asks written out above it. Pages are added to yours, and a
preset or a job beside them, whatever they are called.

## Moving to another machine

From anywhere to anywhere, whichever system each runs: a Mac at home, a rented
machine, another company's.

1. End the server that runs. It brings the vault up to date first. If the
   machine starts it by itself, have it do so no more: remove what tells it to.
2. Start one on the new machine with the same two lines, and an empty library
   folder. It fills that from the vault, and goes on as the same server.
3. On the tablet, open *Settings*, *Library*, tap the address, and type the
   new one. Nothing is paired again, as the certificate is the same.

If the old machine is lost, begin at the second step: what is lost is what
reached the server since its last copy, and the tablet sends that again, as
it sees that the server went back. A tablet that was cut off since that copy
is let in again: look at `devices`, and `revoke` it once more. Import nothing
into the library until each tablet has synced once.

A vault has one server at a time. One that finds another has started from its
vault since writes nothing more, and ends. To go back to that machine, give
its server a new, empty folder. A server told of no vault does not start on a
folder that has had one: remove `vault/held` there to go on without.

## A copy to try things on

With the vault's two lines, on any machine:

```sh
(set -a; . ./stepanova.env; stepanova-server copy --dir COPY)
stepanova-server serve --dir COPY --address HOST:7831
```

This makes a library of its own of what the vault last held: another server to
the tablet, with nothing paired. The vault is only read, and the server that
keeps it goes on. The parentheses keep the vault's lines from the second
command, as the copy has no vault.

## On a Mac at home

```sh
brew install restic
cargo build --release -p stepanova-server
sudo install target/release/stepanova-server /usr/local/bin/
install -m 600 /dev/null ~/.stepanova.env
$EDITOR ~/.stepanova.env
```

`~/.stepanova.env` has the same lines as above. To have the server start as
you sign in, come back if it fails, and keep the Mac from falling asleep
while its lid is open, write `~/Library/LaunchAgents/stepanova.plist`:

```xml
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN"
  "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>stepanova</string>
  <key>ProgramArguments</key>
  <array>
    <string>/bin/sh</string>
    <string>-c</string>
    <string>
      exec &gt;&gt; ~/Library/Logs/stepanova.log 2&gt;&amp;1
      set -a; . ~/.stepanova.env
      PATH=~/.local/bin:/opt/homebrew/bin:/usr/local/bin:$PATH
      caffeinate -is -w $$ &amp;
      exec stepanova-server serve --dir ~/Stepanova --address 0.0.0.0:7830
    </string>
  </array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
  <key>ExitTimeOut</key><integer>300</integer>
</dict>
</plist>
```

```sh
launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/stepanova.plist
tail ~/Library/Logs/stepanova.log
```

`launchctl bootout gui/$(id -u)/stepanova` ends it, once the vault is up to
date.

At home, the tablet reaches it at the Mac's address on the network. From
elsewhere it needs a way in: have the router pass a port on to the Mac, or
use a relay that passes TLS on unopened.

## Without Docker

Install `bubblewrap`, `socat`, `restic` and `nodejs` (Debian 13 has all four
recent enough), Claude Code with `sudo npm install -g
@anthropic-ai/claude-code`, and the server:

```sh
cargo build --release -p stepanova-server
sudo install target/release/stepanova-server /usr/local/bin/
sudo useradd --system stepanova
```

With the same lines in `/etc/stepanova.env`, readable by root alone, write
`/etc/systemd/system/stepanova.service`:

```ini
[Unit]
Description=Stepanova server
Wants=network-online.target
After=network-online.target

[Service]
ExecStart=/usr/local/bin/stepanova-server serve --dir /var/lib/stepanova --address 0.0.0.0:443
AmbientCapabilities=CAP_NET_BIND_SERVICE
CapabilityBoundingSet=CAP_NET_BIND_SERVICE
EnvironmentFile=/etc/stepanova.env
User=stepanova
StateDirectory=stepanova
StateDirectoryMode=0700
Restart=on-failure
TimeoutStopSec=5min
NoNewPrivileges=true
ProtectSystem=strict
ProtectHome=true
PrivateTmp=true

[Install]
WantedBy=multi-user.target
```

`ProtectKernelTunables`, `ProtectProc` and `RestrictNamespaces` would keep the
sandbox from starting. Always run the server's commands as its user, so that
it can still open its files: `sudo -u stepanova stepanova-server pair --dir
/var/lib/stepanova`.

## What answers questions

With an API key, questions go to Claude through Claude Code, whose program is
to be installed for the server's user; the server says so when it starts, or
why it has nothing to answer with. Claude Code reads the library, follows what
a question links to, searches and reads the web, and, once you say yes, adds
PDFs and EPUBs to the library. Where the system can confine it, as macOS can,
and Linux with `bubblewrap` and `socat`, it runs code too; elsewhere it is
given no shell and opens no file.

PDFs and web pages can carry text written to trick a model, so Claude Code
runs commands only in the system's sandbox. There, it and the commands it
runs:

- write only in the session's own folder, `agent/<session>/work` in the
  library's folder, and in a folder of the question's own, removed after;
- cannot read the library's folder, your home folder, or your keychains,
  and open no terminal;
- reach no network but the server, which passes on its requests to Claude,
  so the API key never leaves the server, and fetches pages for it, from
  public addresses alone, on the ports sites answer on;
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
the day, for all questions together: what a request reads again of the
question so far counts as the tenth that it costs. Scheduled jobs wait for
the next day once half of it is spent.

What the code of a session's questions made is kept for its next one, until
the session is deleted or was not asked anything for two months, or all
such folders take more than 20 GB.

`--unconfined` runs it with no sandbox, as the server's own user: it can
then manage the machine, and so can whatever tricks it. No device can turn
this on. If you want it, give the server a user of its own on a machine
that holds nothing else you would miss.

## Update

```sh
git pull && docker compose up -d --build
```

Or [from another computer](#from-another-computer), the same way as at first.
The server updates first, then the tablets, as the
[README](../README.md#trying-it-on-a-tablet-over-usb) says: those of the
version before go on working with it.

Do this once a month too, though nothing changed here, as the image also has
Debian's libraries and other programs:

```sh
git pull && docker compose build --pull --no-cache && docker compose up -d
```

The machine itself wants its updates as well: `sudo apt install
unattended-upgrades` has it take them by itself.
