# Storage and wire format

The bytes Stepanova stores and sends: the codec primitives, extension maps,
the sealed envelope, every object kind, the device store, the server's
tables, and the wire. The code is the authority. The sources are
`crates/core/src/`, `crates/device/src/store/`, `crates/device/src/os/net.rs`
and `crates/server/src/`.

## Notation

Field tables list fields in the order they are written. Encodings:

| Encoding | Bytes                                                  |
| -------- | ------------------------------------------------------ |
| `uint`   | unsigned varint                                        |
| `uintN`  | `uint` whose value must fit in N bits, else `Range`    |
| `int`    | zigzag signed varint                                   |
| `bool`   | one byte, 0 or 1                                       |
| `bytes`  | `uint` length, then that many bytes                    |
| `str`    | `bytes` holding UTF-8                                  |
| `raw N`  | exactly N bytes, no length                             |
| `hash`   | `raw 32`, a BLAKE3 hash                                |
| `[T]`    | `uint` count, then that many `T`                       |
| `[T, U]` | `uint` count, then that many pairs of `T` then `U`     |
| `ext`    | an extension map                                       |
| `T`      | the encoding of type `T`, given in its own section     |

Error names (`Range`, `Truncated`, and so on) are the variants of
`codec::Error`. Byte examples are hex.

## Primitives

### uint

Unsigned LEB128 of a `u64`: seven bits per byte, least significant group
first, bit 7 set on every byte but the last.

| Value        | Bytes          |
| ------------ | -------------- |
| 0            | `00`           |
| 127          | `7f`           |
| 128          | `80 01`        |
| 300          | `ac 02`        |
| `u64::MAX`   | `ff` × 9, `01` |

Decoding refuses:

- a last byte of `00` after at least one other byte (`Overlong`);
- a tenth byte whose low seven bits exceed 1, or an eleventh byte
  (`Overlong`);
- bytes that end inside the value (`Truncated`).

`uint8`, `uint16` and `uint32` are written as `uint`. Decoding refuses a
value that does not fit (`Range`).

### int

Zigzag, then `uint`: `(v << 1) ^ (v >> 63)`. So 0 is `00`, -1 is `01`, 1
is `02`, -2 is `03`. Decoding is `(u >> 1) ^ -(u & 1)`.

### bool

One raw byte: `00` is false, `01` is true. Any other byte is `Range`.

### bytes and str

A `uint` length, then the bytes. A length beyond the bytes left is
`Truncated`. A `str` must be valid UTF-8 (`Utf8`). Strings are stored as
given, without normalization.

### Fixed-size values

| Type       | Encoding | Text form                       |
| ---------- | -------- | ------------------------------- |
| `Hash`     | `raw 32` | 64 lowercase hex digits         |
| `DocID`    | `raw 16` | 32 lowercase hex digits         |
| `DeviceID` | `raw 16` | none                            |
| `Print`    | `raw 32` | none                            |

Hex parsing refuses uppercase digits and odd lengths.

### Counts

Every item count is read with `Reader::count`: a `uint` that must not
exceed the number of bytes left (`Truncated`). This covers extension maps,
kids, batch edits, lasso points, path chains, span quads, portal masks,
buffer entries, hash lists, feed items, version and link lists, and hello
schemas.

### Limits

| Limit                         | Value                         | Error       |
| ----------------------------- | ----------------------------- | ----------- |
| `Sp` coordinate or length     | absolute value below 2^62     | `Range`     |
| Stroke spot coordinate        | absolute value below 2^62     | `Range`     |
| Stroke spot pressure          | 0 to 65535                    | `Range`     |
| Tree depth                    | 64 levels (0 to 63)           | `Range`     |
| Batch inside a batch          | refused                       | `Range`     |
| Lasso                         | at least 3 points             | `Range`     |
| Item count                    | at most the bytes left        | `Truncated` |
| Extension tag                 | `uint16`                      | `Range`     |
| Journal frame body            | length is a `u32`             | none        |

The codec has no limit on the size of a string, an object, or a file.

## Extension maps

Every record ends with an extension map (`Ext`): tags with opaque values.

| Field   | Encoding                     | Notes                         |
| ------- | ---------------------------- | ----------------------------- |
| count   | `uint`                       | number of entries             |
| entries | per entry: `uint16`, `bytes` | tag, then value; sorted       |

An empty map is the single byte `00`.

Order. Entries are sorted by the bytes of the tag's `uint` encoding,
compared lexicographically, and strictly increasing: no tag repeats.
Tags below 128 sort numerically and before every tag from 128 up. From 128
up the order is not numeric: 128 (`80 01`) sorts before 256 (`80 02`),
which sorts before 254 (`fe 01`). The encoder sorts. The decoder refuses
entries out of order (`Order`).

Critical bit. Bit 0 of the tag marks it critical. The decoder refuses every
odd tag (`Critical`). Every defined tag is even.

Unknown tags. The decoder keeps every even tag as an opaque value. Whether
a rewrite keeps unknown tags depends on the record: `Meta` and `Profile`
keep them; every other record takes the tags it knows and drops the rest.

Defined tags:

| Record    | Tag | Name     | Value                              |
| --------- | --- | -------- | ---------------------------------- |
| `Tree`    | 2   | `PLACE`  | `Place`                            |
| `Refs`    | 2   | `BASE`   | `raw 32`, a hash                   |
| `Refs`    | 4   | `PAST`   | `[hash]`                           |
| `Mint`    | 2   | `PRINT`  | `raw 32`, a `Print`                |
| `Link`    | 2   | `OWNER`  | `GlyphID`                          |
| `Meta`    | 2   | `HIDDEN` | empty                              |
| `Meta`    | 4   | `LOCKED` | empty                              |
| `Meta`    | 6   | `COUNT`  | `uint32`                           |
| `Meta`    | 8   | `LAST`   | `Last`                             |
| `Meta`    | 10  | `MINTS`  | `[Mint]`                           |
| `Meta`    | 12  | `LINKS`  | `[Link]`                           |
| `Meta`    | 14  | `SYNCED` | `Card`, `uint32`, then a `hash`    |
| `Meta`    | 16  | `ROOT`   | `uint`: the root body's tag        |
| `Meta`    | 18  | `HOME`   | `uint`: where its content is       |
| `Meta`    | 20  | `AUTHOR` | `str`                              |
| `Meta`    | 22  | `WORK`   | `Work`                             |
| `Meta`    | 24  | `SENT`   | `Card`, then `Stamp`               |
| `Meta`    | 26  | `NEWS`   | flag, empty                        |
| `Card`    | 2   | `KNOWN`  | `Work`                             |
| `Card`    | 4   | `PLACE`  | `str`                              |
| `Profile` | 2   | `THUMBS` | one raw byte                       |
| `Profile` | 4   | `OPEN`   | one raw byte                       |
| `Profile` | 6   | `TIER`   | one raw byte                       |
| `Profile` | 8   | `EFFORT` | one raw byte                       |
| `Profile` | 10  | `HAND`   | one raw byte                       |
| `Profile` | 12  | `PRESETS`| the presets, as below              |
| `Profile` | 14  | `USES`   | the preset each document uses      |
| `Profile` | 16  | `LAYOUTS`| each kind of document's own panels |
| `Profile` | 18  | `ZONE`   | the time zone's name, UTF-8        |
| `Profile` | 20  | `STAYS`  | `[1]`: the zone does not follow    |
| `Profile` | 22  | `LAMP`   | step 1 to 10, lit, boost: a byte each; boost shines, lit or not |
| `Profile` | 24  | `LOCKED` | quarter turns, 0 to 3, a byte      |
| `Profile` | 26  | `SHELVES`| read only: the one page, before 24 |
| `Profile` | 28  | `SLEEPS` | minutes left alone before sleep, `u16`, little-endian; 0 never |
| `Profile` | 30  | `PAGES`  | the library's pages, as below      |
| `Profile` | 32  | `ANSWERS`| one raw byte                       |
| `Profile` | 34  | `KNOWS`  | `u16`, little-endian               |
| `Profile` | 36  | `SPENT`  | `u16`, little-endian               |
| `Profile` | 38  | `ROUTINES`| the scheduled jobs, as below      |
| `Profile` | 40  | `SPACES` | the library's spaces, as below     |

`Body`, `Edit`, `Head`, `Card`, `Path`, `Portal`, `Buffer`, `Message` and
`Hello` end with a map that has no defined tags.

## Envelope

Stored objects and wire messages are sealed (`codec::seal`):

| Field  | Encoding | Notes                       |
| ------ | -------- | --------------------------- |
| kind   | `uint8`  | the `Kind` byte             |
| schema | `uint8`  | the kind's schema           |
| body   | `T`      | the value                   |

`codec::open` reads the kind and refuses another (`Kind`), reads the schema
and refuses any but the one this build writes (`Schema`), decodes the body,
and refuses bytes left after it (`Trailing`).

| Kind      | Byte | Schema | Type               | Kept in            |
| --------- | ---- | ------ | ------------------ | ------------------ |
| `Tree`    | 1    | 1      | `glyph::Tree`      | `objects/`         |
| `Head`    | 2    | 1      | `version::Head`    | `objects/`         |
| `Record`  | 3    | 1      | `edit::Edit`       | journal frames     |
| `Meta`    | 4    | 1      | `meta::Meta`       | `docs/<doc>/meta`  |
| `Refs`    | 5    | 1      | `version::Refs`    | `docs/<doc>/refs`  |
| `Profile` | 6    | 1      | `profile::Profile` | `profile`          |
| `Buffer`  | 7    | 1      | `portal::Buffer`   | `buffer`           |
| `Message` | 8    | 1      | `wire::Message`    | HTTP bodies        |
| `Card`    | 9    | 1      | `meta::Card`       | `objects/`         |
| `Bundle`  | 10   | 1      | `bundle::Bundle`   | `.stepanova` files |

An object's name is the BLAKE3 hash of its stored bytes: the sealed bytes
of a sealed object, or the bytes of a file. Files (PDFs, PNGs) are stored
as they are, unsealed.

## Revision

`codec::REVISION` is 33. It is bumped by every change to any encoder, and
by every new reference to stored objects that an older build would not
keep. The store's `FORMAT` line carries it.

| Revision | Adds                                                        |
| -------- | ----------------------------------------------------------- |
| 1        | the first format                                            |
| 2        | highlights: `Body::Highlight`, `Rect`, `Span`               |
| 3        | versions in catalog entries (`Meta` tag `MINTS`)            |
| 4        | a glyph's place in its parent (`Tree` tag `PLACE`)          |
| 5        | portals and their snaps (`Body` 5 and 6)                    |
| 6        | links in catalog entries (`Meta` tag `LINKS`)               |
| 7        | rasters (`Body` 7)                                          |
| 8        | the selection buffer (`Kind::Buffer`)                       |
| 9        | the checkpoint the server last acknowledged (`Refs` `BASE`) |
| 10       | what the server last acknowledged of an entry (`SYNCED`)    |
| 11       | sessions, turns and replies (`Body` 8 to 10); `Edit::Set`   |
| 12       | the kind of document an entry is (`Meta` tag `ROOT`)        |
| 13       | the parameters new questions start with (`Profile` `TIER`,  |
|          | `EFFORT`)                                                   |
| 14       | the version a pending question was sent from (`Turn` state  |
|          | 4), which it names                                          |
| 15       | the frames kept for kinds added after the freeze: `Body`    |
|          | 11, `Block` 8, `Inline` 5, `Selector` 2                     |
| 16       | the hand the person writes with (`Profile` `HAND`)          |
| 17       | presets, and the preset each document uses (`Profile`       |
|          | `PRESETS`, `USES`)                                          |
| 18       | each kind of document's own arrangement (`Profile`          |
|          | `LAYOUTS`)                                                  |
| 19       | the time zone the tablet is in (`Profile` `ZONE`, `STAYS`)  |
| 20       | the front light and the rotation lock (`Profile` `LAMP`,    |
|          | `LOCKED`)                                                   |
| 21       | the library's sections (`Profile` `SHELVES`)                |
| 22       | when the tablet sleeps by itself (`Profile` `SLEEPS`)       |
| 23       | a section of hidden documents (`Profile` `SHELVES`)         |
| 24       | the library's pages, each divided upright, sideways or both |
|          | (`Profile` `PAGES`, in place of `SHELVES`)                  |
| 25       | how far along its edge a panel is (`Profile` `PRESETS`,     |
|          | `LAYOUTS`)                                                  |
| 26       | quotations (`Highlight` in a `Snap`), and the page or turn  |
|          | a link is on (`Link` `OWNER`); how many turns a session has |
|          | (`Meta` `COUNT`); documents whose content is on the server  |
|          | alone (`Meta` `HOME`); lists numbered from other than 1     |
|          | (`Block` 2)                                                 |
| 27       | how large the text of answers is, and which panel items the |
|          | person's arrangements were made with (`Profile` `ANSWERS`,  |
|          | `KNOWS`)                                                    |
| 28       | EPUBs (`Body` 11, kind 12) and passages of their text       |
|          | (`Selector` 2, kind 3); who wrote a document (`Meta`        |
|          | `AUTHOR`)                                                   |
| 29       | what is known of the work a document holds (`Work`, `Meta`  |
|          | `WORK`, `Card` `KNOWN`)                                     |
| 30       | the versions of how the device is set: heads whose tree is  |
|          | a `Profile`, named by the store's `config`; interactive     |
|          | bubbles (`Body` 11, kind 13); a section of documents with a |
|          | tag (`Profile` `PAGES`); the ids presets had (`Profile`     |
|          | `SPENT`); what is printed on a note's paper (`Body` 11,     |
|          | kind 14); the scheduled jobs (`Profile` `ROUTINES`), whose  |
|          | answers have a context (`Turn`)                             |
| 31       | the model and the effort of new questions, each a setting   |
|          | of its own in a bubble (`Piece` 14, 15, in place of 6)      |
| 32       | scheduled jobs at any interval, by the clock of a place     |
|          | (`Profile` `ROUTINES`); how a bubble is composed (`Part` 4  |
|          | to 9); the library's spaces (`Profile` `SPACES`, `Piece`    |
|          | 16)                                                         |
| 33       | a section of the library's spaces, and the names of pages   |
|          | (`Profile` `PAGES`)                                         |

The device store opens revisions 1 to 32 unchanged (`READS` in
`crates/device/src/store/docs.rs`).

## Geometry

### Sp

`int`. One sp is 1/65536 of a PostScript point; one inch is 72 × 65536
sp. Its absolute value must be below 2^62 (`Range`).

### Point

| Field | Encoding | Notes              |
| ----- | -------- | ------------------ |
| x     | `Sp`     |                    |
| y     | `Sp`     | grows downward     |

### Rect

| Field | Encoding | Notes                            |
| ----- | -------- | -------------------------------- |
| min   | `Point`  | top left, inside                 |
| max   | `Point`  | bottom right, just outside       |

`min.x <= max.x` and `min.y <= max.y`, else `Range`.

### Place

Where a glyph sits in its parent: point `p` maps to
`floor(p × num / den) + d`, per axis.

| Field | Encoding | Notes                |
| ----- | -------- | -------------------- |
| num   | `uint32` | above 0              |
| den   | `uint32` | above 0              |
| dx    | `Sp`     |                      |
| dy    | `Sp`     |                      |

`num` and `den` must be above 0 and coprime, else `Range`. The identity is
1, 1, 0, 0.

### Shape

| Tag | Shape   | Fields after the tag                       |
| --- | ------- | ------------------------------------------ |
| 0   | `Lasso` | `[Point]`, at least 3, closed to the first |
| 1   | `Rect`  | `Rect`                                     |

Any other tag is `Range`.

## Glyph trees (kind 1)

### Tree

| Field | Encoding | Notes                       |
| ----- | -------- | --------------------------- |
| id    | `uint`   | the `GlyphID`               |
| body  | `Body`   |                             |
| kids  | `[Tree]` | in order                    |
| ext   | `ext`    | tag `PLACE`                 |

`PLACE` is written only when the place is not the identity; absent, the
place is the identity. Its value must be exactly one `Place`; anything else
refuses the whole tree. A `PLACE` holding the identity is `Range`. Other
tags are dropped.

Depth counts from 0 at the tree being decoded; a tree at depth 64 is
`Range`. Each decode of a `Tree` counts afresh: the tree of an insert and
each buffer entry start at 0.

### GlyphID

| Id                     | Glyph                                         |
| ---------------------- | --------------------------------------------- |
| 0                      | the root                                      |
| 1 to 2^63 − 1          | counted ids, handed out from `Head.next` up   |
| 2^63 + n, n below 2^32 | page n of a PDF, from 0                       |

A glyph with any other id is refused when inserted.

### Body

| Tag | Body        | Fields after the tag                         |
| --- | ----------- | -------------------------------------------- |
| 0   | `Canvas`    | none                                         |
| 1   | `Stroke`    | `Stroke`                                     |
| 2   | `Pdf`       | media `hash`, arrange `uint`                 |
| 3   | `Page`      | none                                         |
| 4   | `Highlight` | `Span`, tone `uint8`, color `uint8`          |
| 5   | `Portal`    | `Portal`                                     |
| 6   | `Snap`      | none                                         |
| 7   | `Raster`    | `Raster`                                     |
| 8   | `Session`   | width `Sp`                                   |
| 9   | `Turn`      | `Turn`                                       |
| 10  | `Reply`     | `Reply`                                      |
| 11  | `Opaque`    | kind `uint`, `[Named]`, `bytes`              |

An `ext` follows the fields; it has no defined tags and is dropped. Any
other tag is `Range`.

`Opaque` is the frame every kind of glyph added after the freeze is
written in: its kind, as the build that knows it numbers it, the stored
objects it names, and its fields, as that build writes them. A build
that does not know the kind keeps the glyph as it came: it loads it
wherever it is (see Structure), draws it as nothing, keeps what it names
through sweeps, and lets no edit put it anywhere, change it, remove it,
or put anything in it. A `Named` is 0 then a checkpoint's `hash`, or 1
then a file's `hash`; any other value is `Range`.

| Kind | Body   | Names          | Fields, in its `bytes`                    |
| ---- | ------ | -------------- | ----------------------------------------- |
| 12   | `Epub` | the EPUB file  | size, margin, leading, face, each a       |
|      |        |                | `uint8`, then an `ext` with no defined    |
|      |        |                | tags, dropped                             |
| 13   | `Applet` | its figures' | `Applet`                                  |
|      |        | files          |                                           |
| 14   | `Backdrop` | its drawing, | where it is again: 0 nowhere, 1 below     |
|      |        | then its       | itself, 2 on every side, a `uint`; then   |
|      |        | source         | an `ext` with no defined tags, dropped    |

`Epub`: a book whose text is set for the screen it is read on, so it has no
pages of its own. Size, margin, leading and face are how it is set, each a
step from 0 on a scale of the reader's own (`ui::book::setting`); a
step past the end of a scale is its last. A frame of kind 12 that does not
name exactly one file is `Range`.

`Applet`: an interactive bubble (Applet, below). A frame of kind 13 whose
fields this build cannot read, or that does not name just the files they do,
in their order, is kept as one of a kind it does not know.

`Backdrop`: what is printed on a note's paper, under all that is written on it:
a drawing from the note's origin on, once, or tiled below itself or on every
side without end. It has no extent, so nothing chooses or erases it. A frame
of kind 14 that does not name exactly two files is `Range`. The drawing is an
SVG document as `draw::drawing` writes it:

```
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 W H">PATH...</svg>
PATH   <path d="D" fill="#rrggbb"/>
       <path d="D" fill="#rrggbb" fill-rule="evenodd"/>
```

W and H are its size, and D is absolute commands M, L, Q, C and Z, all in
points, to a thousandth. There is nothing else in it: a line is the path
around it, and a letter its outline. What does not read as one is painted as
nothing. The source is the SVG its author wrote, which only the agent reads.

`Pdf`: media is the PDF file's object name. Arrange is 0 for `Column`, 1
for `Row`, 2 for `Spreads`; any other value is `Range`.

`Highlight`: tone and color as in a stroke.

### Turn

| Field | Encoding                                                  |
| ----- | --------------------------------------------------------- |
| role  | `uint`: 0 `Ask`; 1 `Reply`, then its label `str`          |
| state | `uint`: 0 `Open`; 1 `Cut`, then `Cut`; 3 `Sealed`, then   |
|       | the context as `bool` and `hash` if true, then the cut as |
|       | `bool` and `Cut` if true; 4 `Pending`, then the ticket    |
|       | `hash`, the version `hash` and `Cut`                      |

An answered question's context names the object the server stored,
before asking the model, holding the question as the model read it (see
Server store, Contexts). A pending question's version is the checkpoint
it was sent from, which the agent reads; its ticket is
`session::ticket(session, version, turn, seq)`, the BLAKE3 hash of the
session's `raw 16`, the version `hash`, the turn's `uint` and the `uint`
sequence of the journal record that sent it. State 2, a question sent
before revision 14, holds a ticket `hash` and `Cut` but no version, and
reads as `Cut`: the question taken back.

Any other role or state number is `Range`, and so is a combination no
turn has: a reply's state is always 3 without a cut (any other is `Range`), and a question's state 3 always has both (an answered
question); a question with only one of them is `Range`. From revision 30 a
reply's state may have a context and no cut: a scheduled job asked for it, and
no turn holds the question.

`Cut`: the line as `[Point]` (at least 2 points, else `Range`), the tier
`uint` (0 `Fast`, 1 `Balanced`, 2 `Strongest`), the effort `uint` (0
`Low`, 1 `Medium`, 2 `High`), then an `ext` with no defined tags, dropped.

### Reply

The reply's blocks as `[Block]`, then its Markdown source as `str`.

| Tag | Block     | Fields after the tag                               |
| --- | --------- | -------------------------------------------------- |
| 0   | `Heading` | level `uint` (1 to 6, else `Range`), `[Inline]`    |
| 1   | `Para`    | `[Inline]`                                         |
| 2   | `List`    | first `uint`, items as a count, each `[Block]`     |
| 3   | `Quote`   | `[Block]`                                          |
| 4   | `Code`    | lang `str`, text `str`                             |
| 5   | `Table`   | rows as a count, each a count of cells `[Inline]`  |
| 6   | `Math`    | `Figure`                                           |
| 7   | `Image`   | `Figure`                                           |
| 8   | `Unknown` | `Unknown`                                          |

| Tag | Inline    | Fields after the tag        |
| --- | --------- | --------------------------- |
| 0   | `Text`    | `str`                       |
| 1   | `Emph`    | `[Inline]`                  |
| 2   | `Strong`  | `[Inline]`                  |
| 3   | `Code`    | `str`                       |
| 4   | `Math`    | `Figure`, depth `Sp`        |
| 5   | `Unknown` | `Unknown`                   |

A `List`'s first is the number of its first item, below 2^32 (else
`Range`), or 0 if its items are not numbered.

`Unknown` is the frame every kind of block or run added after the freeze
is written in: kind `uint`, its plain text `str`, the objects it names
as `[hash]`, and its fields as `bytes`. A build that does not know the
kind sets its plain text in its place (a block as a paragraph), keeps
what it names, and writes it back as it came. Highlights index into the
plain text the newer build wrote, so both read the same offsets.

The kinds of run written in it:

| Kind | Run    | Plain text   | Names   | Fields                         |
| ---- | ------ | ------------ | ------- | ------------------------------ |
| 1    | `Link` | what it says | nothing | the document it leads to: its id, 16 bytes |

`Figure`: the object `hash`, width `Sp`, height `Sp`. The object is a drawing
in plain shapes, as on the paper of a note (see `Backdrop`): of a formula one
path, black if it says no colour, of an `Image` any number. Blocks and inlines nest at most 16 deep, counting each
list, quote, table and run of runs; deeper is `Range`. A reply names every
figure's object, so sweeps keep them.

### Applet

| Field | Encoding     | Notes                                             |
| ----- | ------------ | ------------------------------------------------- |
| parts | `[Part]`     | from the top                                      |
| own   | `[uint16]`   | its own values, each by its place                 |
| ext   | `ext`        | none yet                                          |

| Tag | `Part`    | Fields after the tag                                  |
| --- | --------- | ----------------------------------------------------- |
| 0   | `Text`    | `[Block]`                                             |
| 1   | `Control` | look `uint`: 0 button, 1 switch, 2 box to tick, 3     |
|     |           | choice, 4 steps; label `str`; `[State]`; `ext`        |
| 2   | `Row`     | `[Part]`, side by side: written by older servers      |
| 3   | `While`   | `[Value]`, then `[Part]` shown while all are so       |
| 4   | `Each`    | `[[Part]]`, for each state of the first control what  |
|     |           | shows, in one place, while it holds                   |
| 5   | `Label`   | `Label`                                               |
| 6   | `Shows`   | `View`                                                |
| 7   | `Group`   | `Group`                                               |
| 8   | `Space`   | how much is left free `uint16`, in place of the gap   |
| 9   | `Line`    | none: a fine line across a column, or down a row      |

A `View` is things the first control changes, drawn or told by the device:
their places in its states `[uint16]`; a `Sight`; whether it is in words
`bool`; which side of a job it is of, if of one: a `bool`, then 0, its hours
in a day, 1, its days, 2, what it asks and by which model, or 3, when it runs,
in words; and how many lines of what it asks show `uint16`, 0 being all. A
`Sight` is 1, how it is and how it would be, in one drawing; 2, how it is; or
3 and a state `uint16`, how that has it. The device adds nothing to what a
bubble has: that all a tap would change shows is for the server to see to.
Only under the control of a bubble without any `View`, as older servers left
them, it tells that in a sentence.

Words right after a control, with a `Space` of 0 between, are under its title,
and one thing with that beside the button or the options: a `Label`, a `View`
in words, or an `Each` of these.

A `Label` is words in the type of the interface: `str`; their size `uint16`,
in hundredths of that of the text around them, as all measures here are;
whether they are heavy `bool`; and whether they are grey `bool`.

| `Group` | Encoding      | Notes                                            |
| ------- | ------------- | ------------------------------------------------ |
| parts   | `[Part]`      |                                                  |
| widths  | `[uint16]`    | if across, next to one another, or 0 for as wide |
|         |               | as what it holds; alike if not one each          |
| of      | `uint16`      | the state it is of: pale while that is not so    |
| place   | `Place`       | what the parts keep to: 0 start, 1 middle, 2 end |
| along   | `Place`       | where a row stands that leaves room beside it    |
| size    | `uint16`      | of all it holds, next to what is around it       |
| gap     | `uint16`      | from each part to the next                       |
| pad     | `uint16`      | from the edges to the parts                      |
| across  | `bool`        | side by side                                     |
| boxed   | `bool`        | in an outline                                    |

A `bool` stands before `of`, `place` and `along`, and they follow if it is
true. An `ext` ends a `View`, a `Label` and a `Group`.

Parts nest at most 12 deep. A `State` is a label `str`, a `[Value]`, all that
is so in it, and an `ext`; the states of a control say how the same things are,
in the same order. Controls are numbered from 0 in the order they are written,
those within other parts and those not shown too.

| Tag | `Value`  | Fields after the tag                                   |
| --- | -------- | ------------------------------------------------------ |
| 0   | `Own`    | which of the bubble's own `uint16`, what it is `uint16` |
| 1   | `Config` | `Piece`                                                |
| 2   | `Entry`  | doc `raw 16`, `Fact`                                   |

A `Piece` is what a `Profile` says of one part, each as the profile has it: 0
`Layout`, a root and its panels, if it has its own; 1 `Preset`, an id and the
preset, if there is one; 2 `Uses`; 3 `Locked`; 4 `Zone`, none if it follows the
tablet; 5 `Pages`; 7 `Answers`; 8 `Thumbs`; 9 `Clock`; 10 `Open`; 11 `Hand`;
12 `Idle`; 13 `Routine`, an id and the job, if there is one; 14 `Effort`; 15
`Tier`; 16 `Spaces`. 6 was the last two before that in one, and is not used
again. No piece is of a passcode, a pairing or a network. A `Fact`
is what a `Card` says of one thing: 0 `Title`; 1 `Authors`; 2 `Date`; 3
`Publisher`; 4 `Edition`; 5 `Language`; 6 `Id`; 7 `Source`; 8 `About`; 9 `Tag`,
a tag and whether it has it; 10 `Created`; 11 `Hidden`; 12 `Locked`; 13 `Last`.
Any other tag of any of these is `Range`. (`core::config`, `core::entry`.)

What a value is of is read where it is as the bubble is shown or used; the
bubble holds nothing of it but what its states say. A control does something
only while all it is of is as one of its states says, its library pages each
taken by itself, and of the spaces only what its states say otherwise than one
another. A bubble with `Spaces` in it is only for a device that speaks protocol
10: an older one reads none of the answer it is in.

### Stroke

| Field  | Encoding | Notes                                   |
| ------ | -------- | --------------------------------------- |
| brush  | `uint8`  | the brush version, pinning its curve    |
| min    | `Sp`     | radius at no pressure                   |
| max    | `Sp`     | radius at full pressure                 |
| tone   | `uint8`  | 0 ink, 1 highlight under ink            |
| color  | `uint8`  | see below                               |
| origin | `Point`  | where the first spot is                 |
| spots  | `bytes`  | spot deltas                             |

A stroke has no map of its own; the body's map follows it.

A stroke's color is 0 black, 1 grey, 2 blue, 3 red, 4 green, 5 yellow or
6 pink; any other value reads as black. A highlight (tone 1) lays its
color as a light tint under ink, and black or grey as the light grey every
highlight had before highlights had colors.

The spots value holds one triple per spot, back to back, each an `int`:
dx, dy, dp. Each is the change from the spot before; the first spot's is
from the origin at pressure 0. Full pressure is 65535. Decoding refuses:

- no spots (`Truncated`), or a partial triple (`Truncated`);
- a first spot away from the origin (`Range`);
- an absolute coordinate of 2^62 or more, a pressure outside 0 to 65535,
  or a sum that overflows `i64` (`Range`).

### Raster

| Field  | Encoding | Notes                       |
| ------ | -------- | --------------------------- |
| png    | `hash`   | the PNG file's object name  |
| width  | `Sp`     | width shown                 |
| height | `Sp`     | height shown                |
| across | `uint32` | pixels across               |
| down   | `uint32` | pixels down                 |

### Span

| Field   | Encoding                 | Notes                         |
| ------- | ------------------------ | ----------------------------- |
| from    | `uint32`                 | first character               |
| to      | `uint32`                 | just past the last            |
| quads   | `[uint32, Rect]`         | page from 0, one box per line |
| before  | `str`                    | text just before              |
| exact   | `str`                    | the text                      |
| after   | `str`                    | text just after               |
| engine  | `uint8`                  | 1 hayro (PDFs), 2 reply text, |
|         |                          | 3 an EPUB's text              |
| version | `uint32`                 | the extractor's version       |

`from <= to`, else `Range`. A span has no map.

A span of an EPUB's text counts its characters from the first of the book,
as `stepanova-epub` numbers them at the span's version (`text::READER`):
each paragraph's, white space run together, then one for its end, an image
or a rule across being a paragraph of none. It has no quads. A reader that
numbers them otherwise finds the span again by its words.

### Portal

| Field  | Encoding  | Notes                           |
| ------ | --------- | ------------------------------- |
| origin | `Origin`  |                                 |
| mask   | `[Shape]` | in the snap's space             |
| taken  | `raw 32`  | the `Print` of the snap taken   |
| form   | `uint`    | 0 `Region`, 1 `Passage`         |
| linked | `bool`    |                                 |
| ext    | `ext`     | no defined tags; dropped        |

Any other form is `Range`. The mask's first shape is the one that selected
what the snap holds, and cuts its rasters; one after it, a rectangle, is
there when something in the snap reaches out of the first, and holds it all.

### Origin

| Field  | Encoding | Notes                                 |
| ------ | -------- | ------------------------------------- |
| path   | `Path`   | what was selected                     |
| cite   | `str`    | a line naming the source              |
| number | `Semver` | the source version taken from         |
| head   | `hash`   | that version's checkpoint             |
| when   | `Stamp`  | when it was taken                     |

An origin has no map.

### Path

| Field | Encoding   | Notes                                       |
| ----- | ---------- | ------------------------------------------- |
| doc   | `raw 16`   | the `DocID`                                 |
| chain | `[uint]`   | ids from the root's kid down; empty: root   |
| sel   | `Selector` |                                             |
| ext   | `ext`      | no defined tags; dropped                    |

### Selector

| Tag | Selector | Fields after the tag |
| --- | -------- | -------------------- |
| 0   | `Whole`   | none                 |
| 1   | `Shape`   | `Shape`              |
| 2   | `Unknown` | kind `uint`, `bytes` |

Any other tag is `Range`. `Unknown` is the frame every kind of selector
added after the freeze is written in, kept as it came; a build that does
not know its kind takes it to mean the whole glyph.

| Kind | Selector  | Fields, in its `bytes`                               |
| ---- | --------- | ---------------------------------------------------- |
| 3    | `Passage` | `Span`, without quads (else `Range`): what a link to |
|      |           | text of an EPUB that is not highlighted leads to     |

### Structure

Decoding does not check how glyphs nest. Loading a tree (`Doc::from`) and
applying an edit do, and refuse a tree that breaks these rules. Loading
checks each glyph by what its parent holds, as written, and so does
undoing a refused batch; an edit checks a glyph it puts in by what its
parent takes now. An `Opaque` glyph, and
anything in it, is held anywhere and taken nowhere.

| Parent    | Kids it holds                              |
| --------- | ------------------------------------------ |
| `Canvas`  | `Stroke`, `Portal`, `Backdrop`             |
| `Page`    | `Stroke`, `Portal`, `Highlight`            |
| `Snap`    | `Stroke`, `Portal`, `Raster`, `Highlight`  |
| `Pdf`     | `Page`                                     |
| `Epub`    | `Highlight`, without quads, of its text    |
| `Portal`  | `Snap` as kid 0 only, `Stroke` after it    |
| `Session` | `Turn`                                     |
| `Turn`    | see below                                  |
| others    | nothing, an `Applet` too                   |

A question holds strokes and portals, and takes new ones only while it is
open or cut; once it is pending or answered, everything below it is
frozen: nothing in it is inserted or removed. A reply turn holds a `Reply`
as kid 0 only, then highlights and `Applet`s, and takes them at any time. An
`Applet` is set only to one that differs in its own values alone.

A session takes a turn only at the end of its column, and only after a
turn that is closed, a reply or an answered question, so at most one
question is open, cut or pending, and it is last. A reply with a context of its
own, a scheduled job's, goes right above that one. No turn is ever removed.
A `Set` of a turn may only move a question from open to cut, from cut to
open, cut, or pending, and from pending to cut or answered; a reply never
changes. A question is cut as it is sent: whatever lies wholly below the
cutoff drawn across it, if one is, is removed, and its cut's line goes a
fiftieth of the session's width under its lowest writing, across the
session. It is never drawn. Taken back, or failed, the question returns to
that cut and then to open (one batch of two `Set`s), so it is written in
again. Sessions from before revision 27 may hold cuts drawn anywhere above
other writing.

- The root has id 0 and the identity place.
- Every portal has a `Snap` as kid 0.
- The root never changes, but for how an EPUB's is set: a `Set` of it may
  only change its size, margin, leading and face.
- A `Page` has a page id, the identity place, and at least one kid. The
  root's pages are in ascending id order. A page without kids has no node.
- Every glyph other than the root and the pages has a counted id. Ids are
  unique in the document.
- A highlight on a page has at least one quad. Every quad is on the page
  that holds it, with coordinates below 2^62 in absolute value.
- A highlight on a reply turn has no quads, and its span reads the reply's
  plain text: extractor engine 2, version 1, `from` and `to` counting
  characters (Unicode scalar values) of it. A reply's plain text is its
  blocks' in order: a heading's or paragraph's runs, then `\n`; a list's
  items' blocks in order; a table's cells, each as runs then `\n`; a
  quote's blocks; a code block's text then `\n`; a formula or image set
  apart as U+FFFC then `\n`. A run's plain text is its text, a formula
  in it being U+FFFC; emphasis and strength add nothing. The vectors pin
  the sample reply's plain text.
- A highlight in a snap has no quads. It is the words a quotation keeps as
  text; the snap's raster shows them.
- No glyph lies more than 63 below the root. An edit that would put one
  there is refused.
- A `Snap` is never inserted or removed by itself. Nothing in a linked
  portal's snap is inserted or removed.

## Edits (kind 3)

An edit is the body of a `Record`.

| Tag | Edit     | Fields after the tag                         |
| --- | -------- | -------------------------------------------- |
| 0   | `Insert` | parent `uint`, at `uint32`, tree `Tree`      |
| 1   | `Remove` | id `uint`                                    |
| 2   | `Batch`  | `[Edit]`                                     |
| 3   | `Set`    | id `uint`, body `Body`                       |

`Set` gives a glyph a new body of the same kind, keeping its kids and
place; it is refused for the root, for a frozen glyph, and when the
parent would no longer hold it or it would no longer hold its kids. Its
inverse is the `Set` of the old body.

An `ext` follows; it has no defined tags and is dropped. Each edit in a
batch is a whole `Edit` with its own map. A batch inside a batch is
`Range`. Any other tag is `Range`.

## Checkpoints

### Head (kind 2)

| Field      | Encoding | Notes                                 |
| ---------- | -------- | ------------------------------------- |
| has parent | `bool`   |                                       |
| parent     | `hash`   | present only if has parent            |
| tree       | `hash`   | the `Tree`, `Profile` or `Card`       |
| next       | `uint`   | the next counted glyph id             |
| device     | `raw 16` | the `DeviceID` that wrote it          |
| time       | `Stamp`  |                                       |
| ext        | `ext`    | no defined tags; dropped              |

### Refs (kind 5)

| Field | Encoding | Notes                                         |
| ----- | -------- | --------------------------------------------- |
| head  | `hash`   | the latest checkpoint                         |
| seq   | `uint`   | the last journal record it includes           |
| ext   | `ext`    | tags `BASE` and `PAST`                        |

`BASE` holds the 32 bytes of the checkpoint the server last acknowledged.
A value of any other length reads as absent. `PAST` holds those the server
held before that, oldest first, at most the last 64: the latest checkpoint
is known to have all that is in each, so if the server is ever found at one
of them again, as after it was put back to an earlier state, the device
writes over it. It is written unless empty, and reads as empty if it does
not read. Other tags are dropped.

## Versions

### Stamp

`int`: milliseconds since the Unix epoch.

### Semver

| Field | Encoding |
| ----- | -------- |
| major | `uint32` |
| minor | `uint32` |
| patch | `uint32` |

### Mint

A version. It is not sealed; it appears in `Meta` tag `MINTS`, in the
wire's `Request::Mint` and `Item::Mints`, and in the server's `mints`
table.

| Field   | Encoding | Notes                           |
| ------- | -------- | ------------------------------- |
| number  | `Semver` |                                 |
| head    | `hash`   | the checkpoint it names         |
| message | `str`    | may be empty                    |
| time    | `Stamp`  | when it was minted              |
| ext     | `ext`    | tag `PRINT`                     |

`PRINT` holds exactly one `Print`, the digest of the document the version
names. Any other value reads as absent; absent, the version has no digest.
Other tags are dropped.

## Catalog entries (kind 4)

### Meta

| Field   | Encoding | Notes                    |
| ------- | -------- | ------------------------ |
| title   | `str`    |                          |
| created | `Stamp`  |                          |
| opened  | `Stamp`  | when last opened         |
| ext     | `ext`    | tags below               |

| Tag | Name     | Written when                  | Value                      |
| --- | -------- | ----------------------------- | -------------------------- |
| 2   | `HIDDEN` | hidden                        | empty                      |
| 4   | `LOCKED` | locked                        | empty                      |
| 6   | `COUNT`  | a PDF, a session or an EPUB   | pages, turns or words,     |
|     |          |                               | `uint32`                   |
| 8   | `LAST`   | left at a screen              | `Last`                     |
| 10  | `MINTS`  | it has versions               | `[Mint]`, oldest first     |
| 12  | `LINKS`  | it holds links                | `[Link]`                   |
| 14  | `SYNCED` | the server acknowledged it    | as below                   |
| 16  | `ROOT`   | its kind is not the inferred  | root body tag, `uint`      |
| 18  | `HOME`   | its content is not here       | `uint`, as below           |
| 20  | `AUTHOR` | its file says who wrote it    | `str`                      |
| 22  | `WORK`   | something is known of it      | `Work`                     |
| 24  | `SENT`   | a version of it is being sent | `Card`, then `Stamp`       |

`SYNCED` is the `Card` the server last acknowledged; how many of the
versions, oldest first, it holds, a `uint32`; and the `hash` of the version
of the entry that has that card, absent in what a build before revision 30
wrote. What differs from it has yet to be sent.

`SENT` is a version of the entry as it was made to be sent: its card, and
when it was made. It follows the one `SYNCED` names, and is written before it
is sent, so that the same is sent again if the server's answer was lost.

`ROOT` holds the tag of the document's root body, or its kind if it is
framed: 0 for a note (`Canvas`), 2 for a PDF, 8 for a session, 12 for an
EPUB. It is written only when the kind is not the one inferred without it: a
PDF if `COUNT` is present, or else a note. A value that does not read counts
as absent and is kept as it was.

`HOME` says that the document's content is on the server alone, all of it
acknowledged: 2, or 1 if it is to be fetched once the server is in reach.
The store then holds neither its latest checkpoint nor its versions, those
that links in other documents stamp included, once the server was seen to
hold them, nor a journal; its preview is
kept beside its entry, in `docs/<doc>/cover`, a PNG. `HOME` is the device's
own, and never sent. 0, the content being on the device, is not written.

Reading:

- `HIDDEN` and `LOCKED` are set when present, whatever their value.
- `ROOT`, `HOME`, `LAST`, `SYNCED`, `SENT` and `WORK` ignore bytes after their
  value, which are not written again. The others must read with none left over.
- A value that does not read counts as absent, and its tag is kept on rewrite
  as an unknown one.
- A `MINTS` list of no versions does not read.
- While a `MINTS` tag is kept unread, the device adds no version to the
  entry, pushes none of its versions, and its store sweep removes nothing.
- Every other tag is kept as it was.

### Last

| Field  | Encoding | Notes                                       |
| ------ | -------- | ------------------------------------------- |
| origin | `Point`  | the point at the screen's top left pixel    |
| zoom   | `uint32` | percent                                     |
| page   | `uint`   | 0: none; n + 1: in the space of page n      |

Page n must fit a `uint32`, else `Range`. For an EPUB, whose pages are only
how it is set, n is instead the character the person was at, on the page the
screen was at, and the origin is in the space of that page.

### Work

What is known of the work a document holds, besides its title: as the agent
found out when it added the document, or was asked to since, or, for an EPUB
filed on the server, who its file says wrote it. A part that is not known is
empty.

| Field     | Encoding | Notes                                             |
| --------- | -------- | ------------------------------------------------- |
| authors   | `[str]`  | in the order the work names them                  |
| date      | `str`    | when it first appeared: `2017-06-12`, `2017-06`,  |
|           |          | `1895`, or in words                               |
| publisher | `str`    | or the journal, conference or archive it is in    |
| edition   | `str`    | which edition or translation this is              |
| language  | `str`    | in English                                        |
| id        | `str`    | the number it is known by, and of which kind      |
| source    | `str`    | the address it was had from                       |
| about     | `str`    | what it says, in a few sentences                  |
| tags      | `[str]`  | what it is about                                  |
| ext       | `ext`    | no defined tags; dropped                          |

The device shows `authors`, or while there are none, `AUTHOR`.

### Card

What of an entry the device and the server share.

| Field    | Encoding | Notes                        |
| -------- | -------- | ---------------------------- |
| title    | `str`    |                              |
| created  | `Stamp`  |                              |
| hidden   | `bool`   |                              |
| locked   | `bool`   |                              |
| has last | `bool`   |                              |
| last     | `Last`   | present only if has last     |
| ext      | `ext`    | tag below; others dropped    |

Tag 2, `KNOWN`, holds the `Work`, and is written when any of it is known. It
ignores bytes after its value, and one that does not read counts as absent.
Tag 4, `PLACE`, holds the way to the space a new document goes into, as names
with `/` between them, and is read the same. The server writes it, if whoever
imports a document says so; a device that has the document reads it no more,
and leaves it out of what it writes. No bit below names it.

Card fields are named by bits of a `uint16`, which are not extension tags:

| Bit | Field     |
| --- | --------- |
| 1   | `TITLE`   |
| 2   | `HIDDEN`  |
| 4   | `LOCKED`  |
| 8   | `LAST`    |
| 16  | `CREATED` |
| 32  | `WORK`    |
| 63  | `ALL`     |

### Link

| Field | Encoding | Notes                                          |
| ----- | -------- | ---------------------------------------------- |
| path  | `Path`   | what the link shows, in which source           |
| frame | `Rect`   | its mask's bounds, in the space of its owner   |
| when  | `Stamp`  | when it was taken                              |
| ext   | `ext`    | `OWNER`, the page or the turn it is on, absent |
|       |          | for the root; others dropped                   |

## Selection buffer (kind 7)

| Field   | Encoding | Notes                                |
| ------- | -------- | ------------------------------------ |
| entries | `[Tree]` | newest first; each a portal          |
| ext     | `ext`    | no defined tags; dropped             |

## Profile (kind 6)

| Field | Encoding | Notes                                             |
| ----- | -------- | ------------------------------------------------- |
| clock | `uint`   | 0 hours 0 to 23, 1 hours 1 to 12; else 0          |
| ext   | `ext`    | tags `THUMBS`, `OPEN`, `TIER`, `EFFORT`, `HAND`,  |
|       |          | `PRESETS`, `USES`, `LAYOUTS`, `ZONE`, `STAYS`,    |
|       |          | `LAMP`, `LOCKED`, `SHELVES`, `SLEEPS`, `PAGES`,   |
|       |          | `ANSWERS`, `KNOWS`, `SPENT`, `ROUTINES`           |

`THUMBS` (what library thumbnails show) and `OPEN` (where documents open)
each hold one raw byte: 0 for the first screen, 1 for the last. Both are
always written. A missing tag or any other value reads as the default,
first for `THUMBS` and last for `OPEN`, and is rewritten as the default.

`TIER` and `EFFORT` hold the model parameters new questions start with,
one raw byte each, numbered as in `Cut` (tier 0 fast, 1 balanced, 2
strongest; effort 0 low, 1 medium, 2 high). They are written only when
the parameters differ from the default, balanced and medium, which a
missing tag or any other value reads as.

`HAND` holds the hand the person writes with, as one raw byte, 1 for the
left; it is written only for the left, and a missing tag or any other
value reads as the right. Panels keep to the other side.

`PRESETS` holds the arrangements of panels the person made and named: a
`uint` count, then for each its id (`uint`, at most 65535), its name
(`str`), and its panels. `LAYOUTS` holds how the person arranged the panels
of all documents of a kind: a `uint` count, then for each its root's number,
as in the `Meta` tag `ROOT` (`uint`), and its panels. Panels are a `uint`
count, then for each a `uint` of where it is and a `uint` count of items.
The low two bits of where it is are its edge: 0 left, 1 right, 2 top, as the
design docks it for a right hand. The bits above them are 0 for a panel
where the design puts it, or one more than how far along the edge it is,
from the top or the left, in thousandths of the room it has to move (at most
65535). Each item is a `uint`: 1 pen, 2 highlighter, 3 eraser, 4 paste, 5
lasso, 6 rectangle, 7 cutoff, 8 undo, 9 redo, 10 versions, 11 send, 12
outline, 13 page, 14 separator, 15 first page, 16 previous, 17 next, 18
last, 19 previous document, 20 recent documents, 21 typography. Codes and
edges a device does not know are left out. `USES` holds the preset each
document wears: a `uint` count, then for each its raw 16-byte identity and
its preset's id. All three are written only when not empty. A document
missing from `USES`, or naming no preset, wears its kind's layout, and one
whose kind has none wears what the device has at first, which is never
stored. A tag of these that does not read whole counts as absent but is kept
as it is, until the person makes another. Unknown tags are kept.

`ANSWERS` holds how large the text of answers is, 0 small or 2 large; it is
written only for those, and a missing tag or any other value reads as
medium. `KNOWS` holds the highest item code the device had when it last
brought `LAYOUTS` up to what documents of each kind have at first: it adds
items newer than that to them, once, and writes its own highest. It is
missing before revision 27, which reads as 0. `SPENT` holds the highest id
a preset or a job ever had, so that none has it again; it is missing until one
is made or taken away, which reads as 0.

`ROUTINES` holds what the agent is asked at set times, written only when there
is some: a `uint` count, then for each a `core::routine::Routine`: its id
(`uint16`, never a preset's); its title and its words (`str`); the days of the
week it runs on (`uint16`, Monday the lowest bit); the minutes of the day it
runs at (`[uint16]`); the session its answers go to (`raw 16`); tier and
effort, as in `Cut`; flags (`uint`): 1, it is on, 2, it says more; if it is on,
the device it runs for (`raw 16`); and if it says more, its days, its hours,
the name of the time zone whose clock it goes by, "America/New_York" (`str`),
and an `ext`. Days are 0 and a set of days of the week, as above (`uint16`); 1
and a set of dates (`uint32`, the 1st the lowest bit, bit 31 the last day of
the month); or 2, every so many days (`uint16`) from a day counted since 1970
(`uint32`). Hours are 0 and minutes of the day, as above; or 1, every so many
minutes from one minute of the day to another (`uint16` each). A job that says
more has nothing in the days and minutes before that, and one that says no
more goes by the clock of `ZONE`, which it keeps from then on.

`PAGES` is the library's pages in order, written unless the person left the
library as it was, one section, "All documents": a `uint` count, then for
each page how it is divided (`core::shelves`), `uint` 0 and that upright, 1
and that sideways, or 2 and both, upright first; the way not given follows
the one that is. If the page has a name, that comes first, as `uint` 3 and a
`str` that is never blank; the tablet and the agent keep it to 24 letters, and
one without goes by its number. `SHELVES`, last written at revision 23, held one page's
division and is read as an upright page if there is no `PAGES`. A page's
division is a part, and a part is a `bool`: false, then a section,
its title `str`, which documents it shows `uint` (0 all but the hidden, 1 one
kind, whose root body tag `uint` follows, 2 the hidden, 3 those with a tag,
which follows as `str`, whatever its capitals, 4 none but the spaces, which 0
has too), its order `uint` (0 last
opened, 1 last created, 2 title) and whether it shows rows `bool`; or
true, then a split, whether the second part is below the first `bool`, how
much the first takes `uint` (of 1,000, held within 100 and 900), and its two
parts. A part more than 8 deep is refused.

`SPACES` is the library's spaces (`core::spaces`), written unless there are
none: what the library itself is called `str`, blank for "Home"; which space
each document is in, a `uint` count, then for each its id `raw 16` and that of
the space `uint16`, in order, those in none left out; and the spaces, by id:

| Field  | Encoding | Notes                                               |
| ------ | -------- | --------------------------------------------------- |
| id     | `uint16` | never that of another: odd if a person made it, and |
|        |          | even if the server offered it, as presets and jobs  |
|        |          | have; 0 is the library itself                       |
| within | `uint16` | the space it is in, 0 for the library itself        |
| gone   | `bool`   | removed: what is in it counts as in `within`        |
| name   | `str`    | at most 40 letters                                  |
| pages  | `[Page]` | as in `PAGES`; none for one undivided page          |

A space removed is left as a trace for as long as a document or a space is in
it, so that it can come back with all of that. Spaces are the only place that
says where a document is: nothing in the document or on disk does.

## Content digests

A `Print` is BLAKE3 in derive-key mode, with the context string
`stepanova 2026-12 content digest`, over these bytes:

| Field  | Encoding          | Notes                                 |
| ------ | ----------------- | ------------------------------------- |
| scheme | `uint`            | `digest::SCHEME`, 2                   |
| body   | see below         |                                       |
| kids   | `uint`            | number of kids                        |
| kid    | `Place`, `raw 32` | per kid: its place, then its `Print`  |

The body is the glyph's `Body` encoding, map included, unless the glyph is
a portal. A portal's body is:

| Field  | Encoding  | Notes                        |
| ------ | --------- | ---------------------------- |
| tag    | `uint`    | `u64::MAX`                   |
| path   | `Path`    | the origin's path            |
| cite   | `str`     | the origin's citation        |
| mask   | `[Shape]` |                              |
| region | `bool`    | true if the form is `Region` |
| linked | `bool`    |                              |

No glyph ids are digested. A kid's place is written even when it is the
identity. Digests are stored as `Portal.taken` and in `Mint` tag `PRINT`.

## Device store

The store's directory is `/home/root/.local/share/stepanova` (`STORE` in
`crates/device/src/main.rs`).

| Path                           | Content                                  |
| ------------------------------ | ---------------------------------------- |
| `FORMAT`                       | one line of text, below                  |
| `LOCK`                         | empty; locked while Stepanova runs       |
| `device`                       | `raw 16`: the `DeviceID`                 |
| `objects/<xx>/<hash>`          | an object, read-only (mode 0444)         |
| `objects/tmp/<hash>.<p>.<n>`   | an object being written                  |
| `docs/<doc>/refs`              | sealed `Refs`                            |
| `docs/<doc>/meta`              | sealed `Meta`                            |
| `docs/<doc>/journal/<seq>`     | a journal segment                        |
| `docs/<doc>/journal.<s>.<ms>/` | a journal set aside                      |
| `docs/<doc>/cover`             | a PNG, its preview while it is unloaded  |
| `buffer`                       | sealed `Buffer`                          |
| `buffer.old`                   | a buffer that did not open, moved aside  |
| `profile`                      | sealed `Profile`                         |
| `profile.old`                  | a profile that did not open, moved aside |
| `config`                       | sealed `Refs`: the profile's versions    |
| `cursor`                       | how far the server's news was followed   |
| `bond`                         | the server backed up to, and its token   |
| `passcode`                     | the passcode asked for on waking         |
| `inside`                       | the library Stepanova was last inside    |
| `libraries/<id>/`              | another library: all of this once more   |
| `libraries/new/`               | one being made, removed on starting      |
| `libraries/gone-<id>/`         | one removed, whose files are to go       |
| `waits`                        | how much waited as the library was left  |
| `promise`                      | what a tap in a bubble is having be so   |
| `deleting`                     | documents the server has yet to delete   |
| `asking`                       | questions awaiting their answers         |
| `cancelling`                   | questions to take back from the server   |
| `covering`                     | documents whose previews are drawing     |
| `reading`                      | books' files being read                  |
| `reserve`                      | 4 MiB of zeros, below                    |

- `<hash>` is 64 lowercase hex digits, and `<xx>` its first two. Only
  two-character directories under `objects/` are shards.
- `<doc>` is a `DocID` in 32 lowercase hex digits. Entries under `docs/`
  whose names do not parse as one are skipped.
- `objects/` holds trees, heads, and files (PDFs and PNGs).
- `reserve` holds nothing: it is removed when a checkpoint, an entry, a new
  document or a deletion finds the disk full, to be written in its room, and
  made again after a sweep. A store without one is whole.
- `config` says where the versions of `profile` stand: the latest, and the one
  the server last took, if any; its sequence is 0. A version is a `Head`
  whose tree is a sealed `Profile` and whose next id is 0. One is made of
  `profile` once that is a minute old, before what changes much of it at
  once, before the device sleeps and as the store closes, unless the latest
  says the same.
- `cursor` is three lines: the hex `NewsID` of the last item of the server's
  news taken in, that of the last item the server told of, each empty if
  there is none, and the decimal newest protocol the build that wrote it
  speaks. All the store believes the server holds rests on the second, which
  is written before any of it (Hello, below). The first counts as empty, and
  the news is read from the start, if a build of older protocols wrote it,
  which passed over the items newer ones brought. A build before protocol 7
  wrote a sequence instead, which reads as no item, and kept the server's
  identity in a file `served`, which is ignored.
- `bond` is three lines: the server's address, as a URL such as
  `https://10.11.99.2:7830` (`http://` only for a server typed so); the
  token it gave when the device was paired (Settings, Server), sent with
  every request, empty once unpaired, the address kept; and the hex
  fingerprint (BLAKE3) of the certificate the server is trusted by: the one
  it proved the code with as it was paired, or else, empty until then, the
  first it shows. A sync thread runs only while there is a token.
- `promise` holds the `[Value]` a tap in an interactive bubble is having be so,
  sealed as nothing, while it does. If the store finds one as it opens, the
  device stopped in between: it has all of them be so, and removes it.
- `LOCK`, `passcode`, `inside` and `libraries` are the tablet's, and only in
  the first library's directory. `inside` holds one `DeviceID`, that of the
  library, which also names its directory; without it, the first is meant.
- `waits` is one decimal number: how much the library's server had yet to take
  as Stepanova stepped into another. It goes once Stepanova is back in it.
- `passcode` is two lines of 64 hex digits: a random salt, and the secret
  `core::pairing::Secret` makes of the four digits with the salt in the
  place of a certificate's fingerprint. There is none until one is set. A
  file that is not that stops the app before it takes over the screen.
- `deleting` holds one document per line, each line ending in a newline: its
  `DocID`, then the hashes of the checkpoints it held that the server may be
  at, separated by single spaces. A document is listed before its folder is
  removed, and dropped from the list once the server says it is deleted, or
  is at a checkpoint not listed: that was written elsewhere, was not seen
  here, and so comes back. A pull restores no document on the list. A line of
  a build before revision 30 names no checkpoints: whatever the server is at
  is deleted.
- `asking` holds one question per line, each line ending in a newline: the
  session's `DocID`, the turn's `GlyphID` in decimal, the ticket's hash, and
  the hash of the version it was sent from, separated by single spaces
  (`session::Asked`); a line that does not parse is skipped. `cancelling` holds
  one ticket hash per line. Both follow the journal: a record setting a
  session's turn `Pending` lists it in `asking`; one setting it to anything
  else drops it, and lists its ticket in `cancelling` unless the turn is now
  `Answered`. Loading or restoring a session lists its pending turns again, in
  case a list was not written; deleting it moves its questions to `cancelling`.
  A scheduled job's is listed with turn 0 once the news tells it is answered
  (`Item` `Ran`), and dropped once the answer is in the session.
  The lists are all the sync thread knows of questions: each pass reads them,
  after its pushes, takes back every ticket in `cancelling`, dropping it once
  the server took it back or had finished with it, then asks every other
  question in `asking` from the version it names, once the server holds that
  version (a `Have` naming it finds it not missing), until its job ends. A
  question's figures fetched with its answer are kept from sweeps, in memory,
  until it leaves `asking`.
- `covering` holds one `DocID` per line, and `reading` the hash of a book's
  file: a line for each time its preview was begun, or it was read for its
  author and its pages, and that did not end. What is there twice stopped
  Stepanova twice, and is left alone. A build before listed the documents not
  to draw in `coverless`, which is taken into `covering`, and the one that
  stopped it last in `suspect`, which is ignored.

### Writes

`FORMAT`, `device`, `refs`, `meta`, `buffer`, `profile`, `config`, `cursor`,
`bond`, `promise`, `passcode`, `inside`, `waits`, `deleting`, `asking`,
`cancelling` and `cover` are replaced whole: written to `<name>.tmp`, synced,
renamed over the file, and the directory synced. `covering` and `reading` are
too, with no sync.

An object is written to `objects/tmp/<hash>.<p>.<n>`, `<p>` the process and
`<n>` counting its writes, so that no two writes at once share a file;
synced, made read-only, renamed into its shard, and the shard synced.
`objects/tmp/` is emptied when the store opens.

The store writes a sealed value only after the sealed bytes open again.

### FORMAT

One line: `stepanova-store`, the layout generation (1), the codec
revision, `blake3`, and a newline. At revision 33:

```
stepanova-store 1 33 blake3
```

| `FORMAT` when the store opens            | Result                       |
| ---------------------------------------- | ---------------------------- |
| the line for `REVISION`                  | opens                        |
| the line for a revision in `READS`, 1-32 | rewritten for 33, then opens |
| missing                                  | written, then opens          |
| anything else, or unreadable             | the store is refused         |

### device

Exactly 16 bytes; any other length refuses the store. When missing, 16
random bytes are written.

### Journal

A document's journal holds its edits since its latest checkpoint. Records
are numbered from `refs.seq + 1` up, by one. A new document's `refs.seq`
is 0.

Segments are files in `docs/<doc>/journal/`, each named by the number of
its first record as 20 zero-padded decimal digits. Records are appended to
the open segment. A checkpoint syncs and closes it, writes `refs`, and
deletes every segment; the next record opens a new segment.

A record is one frame:

| Field | Encoding    | Notes                                  |
| ----- | ----------- | -------------------------------------- |
| len   | `raw 4`     | `u32`, little-endian: body length      |
| check | `raw 8`     | the first 8 bytes of BLAKE3(body)      |
| body  | `raw len`   | number `uint`, then a sealed `Record`  |

A frame is whole if its body is all there, its check matches, and its
number is a valid `uint`. Replay:

1. Reads segments in name order, each from its start up to its first
   frame that is not whole.
2. Where the rest of a segment is torn (too short to hold its length, or
   its length runs past the end of the file, and no whole frame starts
   anywhere in it), cuts the file back to its last whole frame.
3. Stops after the first segment that does not end with a whole frame.
4. Drops records numbered `refs.seq` or lower.

Loading applies records in order while each is numbered one past the last
applied, opens as an `Edit`, and applies. If a record is left unapplied,
a segment ended damaged rather than torn, or a segment that did not end
whole was followed by another, the document is checkpointed as loaded
and `journal/` is renamed `journal.<s>.<ms>`: `<s>` is the last record
applied and `<ms>` the time as a `Stamp`.

If the latest checkpoint does not open, the document loads from the newest
ancestor checkpoint, along `Head.parent`, that does, is checkpointed as
that, and its journal is set aside the same way; but not from `refs.base`
or older while the store is paired. The server then holds a newer one:
`refs.head` goes back to `refs.base`, the journal is set aside unless it
follows that, and the sync thread fetches the checkpoint. Only if the
server does not have it either, or the store is not paired, does the
document load from an older one, or else from the latest of its versions
that opens. A new checkpoint made from such an older one has `refs.base` as
its parent if the server took that, and none otherwise.

### Sweep

The sweep (`crates/device/src/store/gc.rs`) removes every object not kept.
It keeps:

- for each `docs/<doc>/` with `refs`, unless its `meta` has a `HOME`:
  `refs.head`, the head of every version in `meta`, and what the trees
  inserted by journal records after `refs.seq`, and the bodies set by them,
  name;
- the checkpoints from `refs.head` back to, not including, `refs.base`, as
  heads alone (none when there is no base);
- the profile's versions the server has yet to take, the one it last took, and
  the last hundred in any case, each with its profile;
- what the selection buffer's entries name, and the files the app stored
  outside any document since the buffer was last replaced or the store
  opened;
- the latest checkpoint of a document unloaded, and those of its versions,
  while that latest one is still there, until the sync thread has seen that
  the server holds all they name;
- until the store closes, what each document named as it was loaded and in
  every edit since, for undo, unless it was deleted or unloaded; and what
  the sync thread was told the store holds of a document it is fetching.

It runs when nothing was asked of the store for 2 seconds: after the store
opens, after a document is deleted, or unloaded and seen to be on the
server, after every 128 checkpoints, and at the first checkpoint after one
that failed.

From what it keeps it follows: a head keeps its tree; a tree keeps what its
glyphs name: a `Pdf`'s or an `Epub`'s media, a `Raster`'s PNG, a reply's
figures, a linked portal's origin head, and a pending question's version,
followed in turn. It does not follow a linked portal whose origin is a
document with a `HOME`: the server holds that version. A push sends what the
latest checkpoint names the same way, so a pending question's version
reaches the server with any later checkpoint. A missing object keeps
nothing. The sweep removes nothing if a `refs`, `meta`, head or tree it
reads does not open, or if a `meta` holds an unread `MINTS` tag. It does not
read journals set aside or `.old` files.

## Server store

`serve --dir <dir>` keeps:

| Path         | Content                                         |
| ------------ | ----------------------------------------------- |
| `objects/`   | objects, laid out as in the device store        |
| `server.db`  | SQLite tables, with its write-ahead log files   |
| `id`         | the server's identity: 16 raw random bytes      |
| `tls.der`    | its self-signed TLS certificate, DER            |
| `apart`      | a copy of the program, run apart                |
| `tls.key`    | the certificate's private key, PKCS#8 DER, 0600 |
| `LOCK`       | empty, locked by the one server running on it   |
| `agent/`     | what Claude Code works in, below                |
| `vault/`     | what its second copy elsewhere is known by      |

`agent/<session>/work` holds the files Claude Code made for a session's
questions, `<session>` being the session's id in hex, and is kept until the
session is deleted.
`agent/<session>/run-<ticket>` is one question's own, and is removed when
that ends, or when the server next starts.

`vault/` is there once the server has a vault. In it, `key` is **the key to
all that is there**, `held` says where it is and whose turn it is, `server.db`
is a copy of the tables from one moment, and `cache/` is restic's own.

The folder is readable by its owner alone.

`id`, `tls.der` and `tls.key` are made the first time the directory is
opened, each written whole or not at all, and never again: a file that
exists but cannot be read stops the server rather than make a new one,
since a new identity makes every device take the server for another and
send it everything again, and a new certificate is one no device has
pinned. A device's fingerprint of the server is the hash of `tls.der`.

The database runs with `journal_mode = WAL` and `synchronous = FULL`.
`PRAGMA user_version` records the tables' layout (`LAYOUT` in
`crates/server/src/db.rs`), 1; a store with a newer layout is refused, and
so is one with tables but no layout, from before there was one.

### Tables

| Table   | Column | SQL type        | Bytes                              |
| ------- | ------ | --------------- | ---------------------------------- |
| `docs`  | `doc`  | BLOB, key       | `DocID`, `raw 16`                  |
|         | `head` | BLOB            | `Hash`, `raw 32`                   |
|         | `seq`  | INTEGER         | feed sequence of the write         |
| `lines` | `line` | BLOB, key       | `Line`, unsealed                   |
|         | `head` | BLOB            | the version it is at, `hash`       |
|         | `seq`  | INTEGER         | feed sequence of the write         |
| `cards` | `doc`  | BLOB, key       | `DocID`                            |
|         | `card` | BLOB            | `Card`, unsealed                   |
|         | `seq`  | INTEGER         | feed sequence of the write         |
| `mints` | `doc`  | BLOB            | `DocID`; key with `n`              |
|         | `n`    | INTEGER         | position from 0, oldest first      |
|         | `mint` | BLOB            | `Mint`, unsealed                   |
|         | `seq`  | INTEGER         | feed sequence of the write         |
| `jobs`  | `ticket` | BLOB, key     | `Hash`, `raw 32`                   |
|         | `session` | BLOB         | `DocID`                            |
|         | `state` | BLOB           | `JobState`, unsealed               |
|         | `tries` | INTEGER        | how many times it was started      |
| `usage` | `day`  | INTEGER         | days since 1970 (UTC); key with    |
|         |        |                 | `tier`                             |
|         | `tier` | INTEGER         | 0 fast, 1 balanced, 2 strongest    |
|         | `tokens` | INTEGER       | tokens read and written that day   |
| `costs` | `day`  | INTEGER         | as in `usage`; key with `tier`     |
|         | `tier` | INTEGER         | as in `usage`                      |
|         | `micros` | INTEGER       | what they cost, in millionths of a |
|         |        |                 | dollar                             |
| `words` | `text` | TEXT, FTS5      | what one glyph says                |
|         | `doc`  | BLOB, unindexed | `DocID`                            |
|         | `chain` | BLOB, unindexed | count `uint`, then each `GlyphID` |
|         |        |                 | `uint`, from the root's kid        |
| `indexed` | `doc` | BLOB, key      | `DocID`                            |
|         | `head` | BLOB            | the head `words` holds of it       |
| `scheme` | `version` | INTEGER     | the indexer's version, one row     |
| `feed`  | `seq`  | INTEGER, key    | autoincrement                      |
|         | `doc`  | BLOB            | `DocID`, or the `DeviceID` whose   |
|         |        |                 | settings it is of                  |
|         | `item` | BLOB            | `Item`, unsealed                   |
|         | `name` | BLOB, unique    | `NewsID`, `raw 16`, random         |
| `devices` | `device` | BLOB, key   | `DeviceID`, `raw 16`               |
|         | `token` | BLOB           | `Hash` of the token it was granted |
| `codes`   | `secret` | BLOB        | the pairing code's secret, `hash`  |
|           | `until`  | INTEGER     | when it stops holding, Unix time   |
| `offers`  | `device` | BLOB, key   | `DeviceID`                         |
|           | `spent`  | INTEGER     | the highest id a preset or job     |
|           |          |             | offered it in a bubble was given   |

A device is answered once paired: pairing grants it a token, kept in
`devices` as its hash under the device's identity, and the device sends
the token with every request;
`revoke` deletes its row.

`lines` holds the lines that are not a document's content, which is in
`docs`: how each device is set, and each document's entry. The server never
drops a version of any, nor the objects it names. `cards` holds the card of
each entry's latest version, to be read without opening it. An entry with a
card and no version, as a server before protocol 7 left them, is given its
first when the server opens its tables.

A stored `Card`, `Mint` or `Item` must decode with no bytes left over.

Every write to a line, or to a document's card or versions, adds one `feed` row
and changes one table in one transaction, and a document the server adds itself
gets its head and its card in one; the row's `seq` is the write's sequence. The
feed is the server's news: rows are only ever added to it. A row's `name` tells
it from any other server's, and from those the same server writes after it is
put back to a time before it; rows written before protocol 7, which have none,
are given one when the server opens its tables. `jobs`, `usage` and `costs` are
not fed: a device asks for a job's state under its ticket, and each attempt at
an answer, whether it comes or not, adds its tokens to its day's and tier's
row, as the API counted them (input, cache writes and reads, and output), and
what they cost, by the prices in `crates/server/src/prices.rs`, to its row of
`costs`. Claude Code's are added at each of its requests to the model. A job
recorded as running when the server starts is started again when it is next
asked for, up to two starts in all (`TRIES` in `crates/server/src/jobs.rs`);
then it fails.

A run of a scheduled job is a job too, its ticket the BLAKE3 hash that
`Routine::ticket` makes of the device, the routine's id, the time it was due
and the zone whose clock that is by, so that none runs twice; a run done under
the ticket without the zone, as it was before revision 32
(`Routine::former`), is done. The server starts it by itself, up to three times
(`crates/server/src/routines.rs`), and once it is done tells the news of it
(`Ran`), under the first 16 bytes of its ticket in place of a document. If it
fails each time, its answer says why.

`words` is an FTS5 table (tokenizer `unicode61 remove_diacritics 2`) of
what documents say, never their ink: a row for each reply, its plain
text, and for each highlight, the text it quotes, with the glyph's chain.
Setting a head indexes its version in place of what `words` held of the
document, and records the head in `indexed`; the server indexes every
document whose head `indexed` does not hold when it starts, and deleting
a document drops its rows. Neither is fed. `scheme` holds the version
of the indexer that made the index (`SCHEME` in
`crates/server/src/search.rs`, 1); a server whose indexer is of another
version empties `indexed` when it starts, so it indexes every document
again.

| Write         | Feed item                   | Table change                  |
| ------------- | --------------------------- | ----------------------------- |
| set a head    | `Head`                      | upsert into `docs`            |
| set a card    | `Card`, every field, and    | upsert into `cards` and       |
|               | `Moved`                     | `lines`                       |
| set a device  | `Moved`                     | upsert into `lines`           |
| add a version | `Mints`, every version      | insert into `mints`           |
| delete        | `Deleted`                   | delete from `docs` only       |
| end a run     | `Ran`                       | upsert into `jobs`            |

A document given a head after it was deleted, or its first, is told of whole:
its entry and versions, if it has any, are told again after its `Head`.

### Contexts

Before putting a question to the model, the server stores the question
as the model reads it: each picture as a PNG object, then a UTF-8 JSON
object, `{"parts": [...]}`, listing the parts in order, each
`{"image": "<hash>"}` naming a PNG, or `{"text": "..."}`. The answer's
context is that object's hash. Later questions in the session give the
model each answered question as stored under its context, and draw it
again only if the context is not stored or does not read, so the model's
view of the history stays as it was. Each link is kept as a line, telling
what it led to then; the text around what it quotes, which Claude Code is
given beside the question, is not kept: it is read anew each time.

## Files between libraries (kind 10)

`Title.stepanova` is a document that left a library, with or without those it
links to, for another library to take in. It is, in this order:

| Part    | Bytes                                                          |
| ------- | -------------------------------------------------------------- |
| front   | 1,024                                                          |
| bundle  | the sealed `Bundle`, as many as the front says                 |
| objects | each that the bundle lists, as it is stored, one after another |

The front:

| Field    | Encoding | Notes                                             |
| -------- | -------- | ------------------------------------------------- |
| magic    | `raw 10` | `Stepanova` and a line feed                       |
| revision | `uint32` | the `REVISION` that the rest is written in        |
| bundle   | `hash`   | of the sealed bundle                              |
| len      | `uint`   | how long that is                                  |
| zeros    |          | up to 1,024 bytes: no `%PDF-` is looked for later |

### Bundle

| Field  | Encoding       | Notes                                            |
| ------ | -------------- | ------------------------------------------------ |
| docs   | `[Packed]`     | the one that was asked for first                 |
| files  | `[hash, uint]` | every object and its length, as they follow      |
| pieces | `[Piece]`      | parts of a configuration, to be offered          |
| ext    | `ext`          | no defined tags; dropped                         |

### Packed

| Field | Encoding | Notes                            |
| ----- | -------- | -------------------------------- |
| tree  | `hash`   | its sealed `Tree`, in `files`    |
| next  | `uint`   | the next id a glyph of it may have |
| card  | `Card`   | without `last`; never locked     |
| ext   | `ext`    | no defined tags; dropped         |

A document's `DocID` in a file is its number, from 1, in 16 bytes, the largest
first. Id 0 stands for a document that stayed behind, and 32 zero bytes for a
version, a context or a digest that did. `core/src/parcel.rs` says what of a
document goes along. What is taken in is cut loose once more, as nobody
vouches for a file, and is refused whole if any of it is damaged, written in a
later revision, or more than a tablet can show (`server/src/arrival.rs`). Each
document gets an id of its own, and each link the version there now is of what
it leads to. Where links lead in a circle, one document has a first version
without them.

## Wire

### Transport

HTTP over TLS (rustls, ring). The device's base URL is the first line of
its `bond` file; an address typed with `http://` is reached in the clear,
which only tests do. The server listens on `127.0.0.1:7830` unless given
`--address`. Its certificate is self-signed, kept in its directory, and
pinned by the device the first time it is shown (the bond's third line);
the device refuses any other, saying the server's key is not the one
paired with.

A paired device sends its token, the bond's second line, as
`Authorization: Bearer <token>` on every request. Who sent a request is
told before its body is read: one carrying `Origin` or `Sec-Fetch-Site`,
which browsers send and devices never do, is refused with 403. The server
answers a device only if the token is one it gave (it keeps each token's
BLAKE3 hash under the device), or if it was started `--open`. To any
other, it answers `Hello` and `Pair` alone, refuses every other request
`Allowed`, and answers 401 on the object routes, which the device reads
as that refusal.

| Method | Route               | Request body        | Answers                 |
| ------ | ------------------- | ------------------- | ----------------------- |
| `POST` | `/v1/message`       | sealed request      | 200, 400, 413           |
| `GET`  | `/v1/object/<hash>` | none                | 200, 400, 401, 404      |
| `PUT`  | `/v1/object/<hash>` | the object's bytes  | 204, 400, 401, 422, 507 |

- `<hash>` is 64 lowercase hex digits; any other is 400.
- `POST`: the body is a sealed `Message::Request`; the 200 body is a
  sealed `Message::Response`. A body that does not open as a request gets
  400 with an empty body.
- `GET`: 200 with the object's bytes, or 404 only if the server does not
  hold it. The device refuses bytes whose hash is not the name.
- `PUT`: 204 once stored; 422 if the bytes' hash is not the name; 507 if
  the server's disk is full.
- Any route: 500 if the server fails itself, 408 if the body stops coming,
  404 for any other route or method. A device tries again later what got a
  status from 500 on.

An envelope is at most 16 MB, and a stranger's 16 KB, sent within 10
seconds. A handshake is given 10 seconds; a request's head, and each read of
its body, 60, so a connection unused for as long is closed: a device opens
another after 30. The server keeps at most 128 connections open, 16 of them
from one address, and closes any past that. A device gives a message and its
answer 120 seconds in all, and takes at most 16 MB of answer, or 256 MB of
checkpoint or tree; files are streamed.

The routes are `wire::MESSAGES` and `wire::OBJECTS`.

### Message (kind 8)

| Field     | Encoding                | Notes                       |
| --------- | ----------------------- | --------------------------- |
| direction | `uint`                  | 0 request, 1 response       |
| payload   | `Request` or `Response` |                             |
| ext       | `ext`                   | tag 2, in a response to a   |
|           |                         | paired device: the last     |
|           |                         | item of the news, `raw 16`  |

Any other direction is `Range`. Requests, responses and items have no map
of their own. Every tag below is a `uint`; any other is `Range`.

### Request

| Tag | Request  | Fields after the tag                               |
| --- | -------- | -------------------------------------------------- |
| 0   | `Hello`  | `Hello`                                            |
| 1   | `Have`   | `[hash]`                                           |
| 2   | `Commit` | doc `raw 16`, has base `bool`, base, head `hash`   |
| 3   | `Feed`   | since `uint`, then a byte 0                        |
| 4   | `Delete` | doc `raw 16`                                       |
| 5   | `Card`   | doc `raw 16`, fields `uint16`, `Card`              |
| 6   | `Mint`   | doc `raw 16`, `Mint`                               |
| 7   | `Ask`    | session `raw 16`, version `hash`, ticket `hash`,   |
|     |          | turn `uint`                                        |
| 9   | `Cancel` | ticket `hash`                                      |
| 10  | `Tiers`  | since `uint`                                       |
| 11  | `Search` | the query `str`                                    |
| 14  | `Pair`   | device `raw 16`, proof `hash`                      |
| 15  | `Doing`  | ticket `hash`                                      |
| 16  | `Agent`  |                                                    |
| 17  | `News`   | has after `bool`, after `raw 16` if has            |
| 18  | `Move`   | `Line`, has from `bool`, from `hash` if has, has   |
|     |          | to `bool`, to `hash` if has                        |
| 19  | `Versions` | `Line`, has from `bool`, from `hash` if has      |
| 20  | `Pose`   | device `raw 16`, then as `Ask`, then a count and   |
|     |          | the documents not sent, each `raw 16`              |
| 21  | `Seek`   | as `Pose`                                          |
| 22  | `Find`   | a count and the documents, each `raw 16`, then the |
|     |          | query `str`                                        |

In `Commit`, base is a `hash` present only if has base. In `Card`, fields
holds card field bits.

A `Line` is what has versions, each following the one before: `uint` 0 and a
`DocID`, what that document holds, whose versions' trees are `Tree`s; 1 and a
`DeviceID`, how that device is set, whose versions' trees are `Profile`s; or
2 and a `DocID`, what the library says of that document, whose versions'
trees are `Card`s.
`Move` points a line at a version, saying which one it was at, or at none,
which deletes it. `Commit` and `Delete` are the same of a document's content,
as devices before protocol 7 say it; `Delete` does not say what it deletes.
`Versions` asks for the heads of a line from one on, or from its latest, each
followed by the one it follows. Both are protocol 7.

`Ask` puts the question turn `turn` of session `session` to the agent, as
the checkpoint `version` (which the server must hold) has it, under
`ticket`; the turn must be cut or pending there. Asking again under a
ticket answers the job's state. It is refused `Later` while the server
does not hold the version whole (its checkpoint, its tree, and every
file the tree names; not the versions its links stamp), and `Never` if
the server cannot read it, has no model, or the turn asks nothing there.
`Cancel` takes a running job back, and answers its state; it is refused,
never to be sent again, for a ticket the server knows no job under. `Tiers`
asks what each
of the agent's tiers is, and what it cost from day since on, counted in
days since 1970 (UTC). `Search` asks for the glyphs whose text holds
every word of the query as a word begins, whatever its case and accents,
best first, at most 50. `Find` asks for those of the documents it names alone,
as a search in a space does. It is protocol 10: a server that speaks none so
new is asked to `Search`, and the device leaves out what it did not mean.

`Seek` is `Ask` from a device that shows interactive bubbles, and says which
it is: the answer may leave some, made for how that device was last set, as
its line of versions says. It also names the documents the device has changes
to that it could not send before it asked, for the agent to know that what the
server holds of them is not the latest. It is protocol 9. `Pose`, protocol 8,
says the same of a device that shows drawings, but reads bubbles only as they
were before parts could be composed: it is answered without any, as `Ask` is.
Each may ask for what another started.

`Doing` asks what is being done for the job under `ticket`, to show while
it runs. `Agent` asks what answers questions, what it may do, and what it
has cost. Both are protocol 5.

Tag 8 asked for a job's state, though no device did, and tags 12 and 13
were protocol 3's pairing: they are not used again.

`Pair` pairs a device by a code, which neither side sends.
`stepanova-server pair --dir <dir>` makes one: eight of
`ABCDEFGHJKMNPQRSTUVWXYZ`, holding ten minutes, spent by its use, and
replaced by the next. Both sides make the same secret of it
(`core::pairing`): BLAKE3's `derive_key`, with the context `stepanova
2026-12-22 pairing secret`, of the 32 bytes of the server's certificate's
fingerprint and then the code's letters in capitals; hashed over 2^18
times. The device's proof is the keyed BLAKE3 hash, under the secret, of a
byte 0 and the device's id. The server compares it with its own, and
answers `Grant`: a token of 64 hex digits, and the keyed hash of a byte 1,
the device's id and the token. The device keeps the token, and pins the
certificate, only if that proof holds. A proof that does not is refused
`Never`, and does not spend the code. Pairing a device again replaces its
token. It is protocol 4.

### Response

| Tag | Response   | Fields after the tag                        |
| --- | ---------- | ------------------------------------------- |
| 0   | `Hello`    | `Hello`                                     |
| 1   | `Missing`  | `[hash]`                                    |
| 2   | `Ack`      | seq `uint`                                  |
| 3   | `Conflict` | has head `bool`, head `hash` if has head    |
| 4   | `Feed`     | `[bytes]`, each an `Item`; next `uint`      |
| 5   | `Refused`  | again `uint`, why `str`                     |
| 6   | `Job`      | `JobState`                                  |
| 7   | `Tiers`    | `[TierState]`                               |
| 8   | `Hits`     | `[Hit]`                                     |
| 11  | `Grant`    | token `str`, proof `hash`                   |
| 12  | `Doing`    | seconds `uint`, step `str`                  |
| 13  | `Agent`    | has `bool`, `AgentState` if has             |
| 14  | `News`     | `[bytes]`, each an `Item`; has last `bool`, |
|     |            | last `raw 16` if has                        |
| 15  | `Versions` | a count, then each version's `hash`, `Head` |

`Doing` is how long ago the server took the question, and the step it is on
in a few words, such as "Comparing the two papers": 0 and empty if no such
job runs. `Agent` has no state if the server has no agent.

A refusal says why, in a sentence the device may show, and when the
request is worth sending again:

| Again | Name      | The request is worth sending again                 |
| ----- | --------- | -------------------------------------------------- |
| 0     | `Later`   | later, as it is: the server lacked or failed       |
| 1     | `Never`   | never as it is                                     |
| 2     | `Allowed` | once the device is allowed again; until then the   |
|       |           | server takes nothing it sends                      |

Any other value reads as `Later`.

### Item

The news frames each item with its length. An item whose tag this build
does not know is skipped. One it knows must fill its frame exactly: one
that does not, as a newer build's may not, is passed over and counted, and
the device does not count it as taken in, to read it again once updated.

| Tag | Item      | Fields after the tag           |
| --- | --------- | ------------------------------ |
| 0   | `Head`    | doc `raw 16`, head `hash`      |
| 1   | `Deleted` | doc `raw 16`                   |
| 2   | `Card`    | doc `raw 16`, `Card`           |
| 3   | `Mints`   | doc `raw 16`, `[Mint]`         |
| 4   | reserved  | once a job's state             |
| 5   | `Moved`   | `Line`, version `hash`         |
| 6   | `Ran`     | device `raw 16`, `Asked`       |

A move of a document's content is told as its `Head` or as `Deleted`.

### Hit

| Field   | Type     | Meaning                                         |
| ------- | -------- | ----------------------------------------------- |
| path    | `Path`   | the glyph found (its selector is `Whole`)       |
| snippet | `str`    | a part of its text, up to 16 words              |
| marks   | `[mark]` | the matched words: from and to, each a `uint`,  |
|         |          | as character positions in the snippet           |

### TierState

| Field  | Type   | Meaning                                         |
| ------ | ------ | ----------------------------------------------- |
| tier   | `uint` | 0 fast, 1 balanced, 2 strongest                 |
| model  | `str`  | the model behind it                             |
| tokens | `uint` | tokens read and written over the period asked   |
| up     | `bool` | whether its last answer came (true if none yet) |

`Tiers` lists every tier, fastest first, or none if the server has no
agent. Whether a tier is up is kept in memory, and is true again after a
restart.

### AgentState

| Field   | Type          | Meaning                                       |
| ------- | ------------- | --------------------------------------------- |
| program | `str`         | what answers, such as "Claude Code 2.1.354"   |
| reach   | `uint`        | 0 it runs nothing, 1 it runs commands in a    |
|         |               | sandbox, 2 it runs them as the server's user  |
| powers  | `[str]`       | what it may do, each in a few words           |
| tiers   | `[TierCost]`  | every tier, fastest first                     |
| daily   | has `bool`,   | the most tokens the tiers may cost in a day   |
|         | `uint` if has | (UTC), all told, if there is a limit          |
| priced  | `str`         | the day the server's prices were read         |
| ext     | `ext`         | none yet                                      |

### TierCost

| Field   | Type          | Meaning                                       |
| ------- | ------------- | --------------------------------------------- |
| tier    | `uint`        | 0 fast, 1 balanced, 2 strongest               |
| model   | `str`         | its model as the API names it                 |
| name    | `str`         | its model as a person does, "Sonnet 5.5"      |
| allowed | has `bool`,   | whether the server's key may use it, if the   |
|         | `bool` if has | API said                                      |
| price   | has `bool`,   | a million tokens read, and a million written, |
|         | two `uint`    | in millionths of a dollar, if known           |
| today   | `Spent`       | what it cost since midnight (UTC)             |
| month   | `Spent`       | what it cost since the month began (UTC)      |
| up      | `bool`        | as in `TierState`                             |
| ext     | `ext`         | none yet                                      |

`Spent` is tokens `uint`, read and written, and what they cost in
millionths of a dollar, `uint`.

### JobState

| Tag | State       | Fields after the tag                     |
| --- | ----------- | ---------------------------------------- |
| 0   | `Running`   |                                          |
| 1   | `Done`      | `Answer`: `Reply`, label `str`, context  |
|     |             | `hash`                                   |
| 2   | `Failed`    | why `str`                                |
| 3   | `Cancelled` |                                          |
| 4   | `Done`      | as tag 1, then its `[Applet]`, if it has |
|     |             | any; one without is tag 1                |

An `Answer`'s label is the grey line put under the reply: the model that
answered, and the tier and effort asked ("Sonnet 5.5 · balanced ·
medium"); then " · N earlier turns left out" if the session was too
long for the server's token budget and its earliest turns were left out
of what the model read; then " · cut short" if the model stopped at its
length limit, an answer kept as far as it went. Its context
names the question as the model read it (Server store, Contexts).

### Hello

| Field   | Encoding             | Notes                          |
| ------- | -------------------- | ------------------------------ |
| device  | `raw 16`             | the sender's `DeviceID`        |
| low     | `uint16`             | oldest protocol spoken         |
| high    | `uint16`             | newest protocol spoken         |
| schemas | `[uint, uint]`       | written empty, passed over     |
| source  | `str`                | where the sender's source is   |
| ext     | `ext`                | tag 2: the build's version;    |
|         |                      | tag 4: a server's feed's last  |
|         |                      | sequence, `u64`, little-endian |
|         |                      | tag 6: an item of the server's |
|         |                      | news, `raw 16`; tag 8: when    |
|         |                      | its vault last had all, `i64`, |
|         |                      | little-endian; tag 10: it      |
|         |                      | holds no document, empty       |

The version (tag 2, UTF-8, such as `0.1.0`) is the saying build's; it is
not critical, so a build that does not know it drops it, and a hello
without it reads as saying none. The device shows the server's under
Settings, Server.

A device says the last item of the server's news it was told of (tag 6): by
an answer, each of which names the last item as it is given (Message, tag 2),
or by the news it read. The server says the same item back if its news holds
it. News is only ever added to, so a server that does holds all it ever told
the device it had taken. If it does not, it is another server, or the same put
back to an earlier state, as from a backup, however far it went on since: the
device then counts nothing as acknowledged, reads the news from the start and
pushes every document. It does so too if it was told of none. A server says
its feed's last sequence (tag 4) for devices that speak no protocol newer than
6, which compare it with their own.

A server that holds no document says so (tag 10), to a stranger too: a tablet
about to pair with it may then give it the library it has. One that does not
say it counts as holding some.

`wire::PROTOCOL` is (3, 10), and the device speaks none older than 9 (`LEAST` in
`crates/device/src/sync.rs`), the first that answers with the bubbles it shows.
Its newest protocol is bumped with each new request, response, item or refusal,
and a side sends one only if the protocol both speak has it. Protocol 6 added
no message but the `Work` in a `Card`, which older builds drop: a device that
comes to speak it reads the feed again from the start, and so has what it
dropped. Protocol 3 paired by a code sent, and protocol 4 replaced it with one
proved (`Pair`, `Grant`; response tags 9 and 10 are not used again). The
server's device id is its identity: 16 random bytes it makes the first time it
opens its directory and keeps there in a file `id`. Two hellos agree on the
highest protocol in both ranges, if any; the device stops when there is none.
The device keeps the protocol agreed for the requests that follow, and refuses
itself, before sending, any request newer than it (`Request::since`), telling
the person the server is too old for it. Every exchange starts with a hello, a
pass's and each query's (pairing, a search, the tiers) alike.

### Exchanges

Each device pass starts with `Hello`. Then, per command:

- push: `Have` with the hashes the server may need; `PUT` of each missing
  object; `Move` of the content if the base is not the head; `Move` of the
  entry if its card is not the one acknowledged; then `Mint` for each version
  not yet sent, in order. If the server's content is not one the device's is
  known to follow, both are kept: `GET` of the server's checkpoint, which is
  filed on the server as a new document, named by that checkpoint's first 16
  bytes, its title followed by "(other copy)"; then the device's content is
  made to follow it, and pushed again. If the server's entry moved, `GET` of
  its card: each field the device changed is the device's, the others are
  the server's, and that is pushed, following it. If the document is deleted
  there and written in here, all of it is pushed as if new;
- how the device is set, in every pass that pulls, and once there is a new
  version of it: `Versions` of its line if the server lacks any. If the latest
  the server holds is not one the device knows, as after either was put back
  to an earlier state, or for a new device, `GET` of that and its profile, and
  the versions the server lacks are made to follow it; then as a push, without
  a card or versions;
- delete: `Move` of the content to none, from a checkpoint listed in
  `deleting`;
- pull: `News`; then, for each document of the device's whose content is not
  what the news says, `Versions` of its content, for news may be older than
  what the device has: a deletion takes the document from the device unless
  something was written in it here since; a checkpoint is taken if nothing
  was, and else is what a push finds. A document that is open keeps what it
  holds, and is not counted as taken in, until it is closed. Of versions named
  on both sides, the server's stay as they are, and the device's follow,
  numbered on from them;
- for what a pull takes, `GET` of each object the device lacks: a checkpoint
  counts as held only with its tree and the files that names. They are
  stored with each checkpoint after all it names. A new document whose
  latest checkpoint cannot be had whole, or read, is entered with `HOME` 2:
  its content on the server alone, to come once wanted. A pass that pushed
  or deleted anything ends with a pull;
- documents on the server alone, in every pass: `Have` with the latest
  checkpoint and the versions of each, or, if its content is still on the
  device, with all they name; `PUT` of what the server lacks of that; and
  the person is told of a document it does not hold.

A command refused `Later`, or answered with a status from 500 on, is kept
and tried again, the gap doubling up to 15 minutes, while the pass goes on
with the others; a pull that could not take a document for now is not
counted as taken in. A lost connection, `Allowed` and 507 end the pass.

The server answers:

| Request  | Response                                                  |
| -------- | --------------------------------------------------------- |
| `Hello`  | `Hello`, its own, naming the item heard if it holds it    |
| `Have`   | `Missing`, the hashes it does not hold                    |
| `Move`,  | `Ack`, `Conflict` or `Refused`, below                     |
| `Commit` |                                                           |
| `Versions` | `Versions`, up to 32, as far as they are held           |
| `Feed`   | `Feed`: items after `since`, oldest first                 |
| `News`   | `News`: items after the one named, or all, oldest first;  |
|          | `Refused`, `Later`, if the news does not hold that one    |
| `Delete` | `Ack`                                                     |
| `Card`   | `Ack`, or `Refused`, `Later`, if the document has no head |
| `Mint`   | `Ack` or `Refused`, below                                 |

Any error is `Refused`, `Later`, with its message.

- `Move`, and `Commit`, whose base is the version moved from and whose head the
  one moved to: `Ack` with the head's sequence if the head is already the
  server's; else `Conflict` with the server's head (none if it has none) if
  that is not the base; else, moved to none, `Ack` once the document is
  deleted, or `Refused`, `Never`, for how a device is set; else `Refused`,
  `Later`, unless the server holds the head and its tree; else `Refused`,
  `Never`, unless the head descends from the base; else `Ack` with the new
  sequence. Without a base there is nothing to descend from. With one,
  following `Head.parent` through heads the server holds must reach it, or end
  at one that names it, itself not held. A gap is never taken on the device's
  word: the head may follow an older checkpoint, and what was written since
  would be replaced. A device whose content is known to follow the base
  (`Refs`, `PAST`) makes a checkpoint that names it. The device answers
  `Conflict` by moving once more from the head it names, or from none.
- `Versions`: of how a device is set, asked from its latest by one that has
  none here yet, the versions of the device whose settings moved last, which
  its own are to follow.
- `Feed`, `News`: of the rows after `since`, the latest of each document and
  item tag, or of each line, which says all that those before did. `next` is
  the sequence of the last item, or `since` if there are none; `last` is the
  name of the last row, if there is any.
- `Card`: the server's card takes the fields the bits name, or the whole
  card if it has none. `Ack` carries the new sequence, or the card's
  sequence if nothing changed.
- `Mint`: a version whose number the server holds is `Ack` with its
  sequence if the head matches, else `Refused`, `Never`. A new version is
  `Ack`ed only if its number is greater than the latest's, the document has
  a head, and the server holds the version's head and its tree. It is
  refused `Never` if its number is not, and `Later` otherwise.

## Test vectors

`crates/core/tests/vectors.txt` pins one sealed sample per line as
`name | hex | blake3 hash`. `said.txt` beside it has what each says, as Rust's
`Debug` tells it, and is told anew as names in the code change. Lines starting
with `#` are comments. A new sample is an older one with something changed,
listed in `crates/core/tests/vectors.rs`.

- Vectors are appended, never re-blessed in place.
- `PINNED`, the revision the vectors are written at, must equal
  `REVISION`. A revision bump adds vectors for it and an entry in the
  device store's `READS`. Before it, what the last build of the revision
  that tablets have leaves behind is put away in
  `crates/device/src/sync/older`, for every later build to be tried on:
  two tablets and a server, as `sync::trial::upgrade` fills them.
- A change to any encoder changes a vector and bumps `REVISION`, with a
  converter or a `READS` entry. So does a new reference to stored objects
  that an older build would not keep, even with unchanged bytes.
- The tests check that each pinned vector says what `said.txt` has it say, has
  its hash, and seals back to the same bytes; that every request, response and
  kind of glyph has one; and that each sample made of an older one is pinned.

`crates/core/tests/vectors.txt` names each pinned sample. Three of them,
byte by byte:

```
remove   03 01 01 01 00
         kind 3, schema 1, Remove, id 1, empty map

profile  06 01 01 02 02 01 01 04 01 00
         kind 6, schema 1, clock 1, map of 2 entries:
         THUMBS (2) length 1 value 1, OPEN (4) length 1 value 0

meta     ... 07 02 00 06 01 03 08 09 ... 7e 01 01 80 01 01 02
         80 02 01 04 fe 01 01 03
         the map of 7 entries, in order 2, 6, 8, 126, 128, 256, 254
```

## Open points

- `Ext`'s doc comment says unknown tags round-trip, but only `Meta` and
  `Profile` keep them; every other record drops tags it does not know.
- `Error::Critical` reads "unknown critical extension", but the decoder
  refuses every odd tag. There is no list of known critical tags.
- A bad `PLACE` refuses the whole tree, and a bad `OWNER` the link, while any
  other tag's value that does not read counts as absent.
- A non-empty `HIDDEN` or `LOCKED` value of a `Meta` is rewritten empty.
- The `REVISION` history does not name `Mint` tag `PRINT`, nor the earlier
  `LAST` value without a page, which `meta.rs` says is not read.
- The vectors' header says an encoder change changes a vector, but vectors
  are never re-blessed and every sample must still encode as pinned. The
  code does not say how a change to an existing sample's bytes is pinned.

### Before the format freezes (arch runs 8 and 9)

- **Kinds added after the freeze.** Decided: a new kind of glyph, block,
  run or selector is written in its enum's frame (`Body` 11, `Block` 8,
  `Inline` 5, `Selector` 2), which older builds keep as it came. A known
  kind allowed in a new place still changes what older builds load, and
  needs a `Tree` schema bump, server first.
- **Long sessions.** A checkpoint seals one tree holding every reply
  inline, so each checkpoint of a long session rewrites every answer.
  Options: a subtree object per turn, or replies stored by hash. Decide
  after measuring a session on the device.
- **Card.** It drops unknown tags, and its fields are duplicated in `Meta`.
- **Server store.** The tables carry a layout (`PRAGMA user_version`); a
  library from before they did is refused, and values are still stored
  unsealed.
- **Figures.** A formula's picture stays one path, as tablets that speak a
  protocol before 3.8 read no more of one; those are sent the code of an
  answer's drawing in its place. Whether figure sizes are relative to the em
  is open.
- **Residency.** A restore fetches everything; decide on a residency tag
  and whether a card alone carries the document's kind.
- **PDF region text for the agent.** Captures hold only rasters; carry the
  text in the capture, or read the PDF on the server.
- **Answers newer than the caller.** The server learns a device's
  protocols only from its hello, which each request does not carry. Before
  the server answers with a newer `Response` or `JobState`, decide how it
  learns the caller's (a header, or an envelope field). Until then, a new
  answer rides only a new request, which the device sends only to a
  server that speaks it.
