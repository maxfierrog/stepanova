//! # DB Module
//!
//! The server's tables, in SQLite with a write-ahead log and full syncs, so a
//! write is durable before it is acknowledged. Each document has one head, its
//! entry's latest version and the card that has, and its versions in order;
//! each device, the latest version of how it is set; each question asked, its
//! job. Every change to any of them is a row of the feed, the server's news,
//! numbered in the order the server took it and named at random, which devices
//! read from wherever they left off. A change and its feed row are written as
//! one step. An entry's change is told twice, as devices from before entries
//! had versions are told of its card. Apart from them, what each tier cost, in
//! tokens and in money, is counted by day, unfed.

use std::collections::HashMap;
use std::collections::HashSet;
use std::path::Path;

use anyhow::Result;
use anyhow::bail;
use rusqlite::Connection;
use rusqlite::OpenFlags;
use rusqlite::Params;
use rusqlite::Row;
use rusqlite::Transaction;
use rusqlite::backup::Backup;
use rusqlite::backup::StepResult;
use rusqlite::params;
use serde_json::Value;
use stepanova_core::codec::bytes;
use stepanova_core::codec::whole;
use stepanova_core::glyph::GlyphID;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::hash::NewsID;
use stepanova_core::meta::Card;
use stepanova_core::session::Asked;
use stepanova_core::session::Tier;
use stepanova_core::version::Line;
use stepanova_core::version::Mint;
use stepanova_core::version::Stamp;
use stepanova_core::wire::Item;
use stepanova_core::wire::JobState;
use stepanova_core::wire::Spent;
use stepanova_core::words::read;

use crate::folder::TABLES;
use crate::import::stamp;
use crate::log;
use crate::search::CLOSE;
use crate::search::OPEN;

/* CONSTANTS */

/// The layout of the tables, which `PRAGMA user_version` records.
const LAYOUT: i64 = 1;

const SCHEMA: &str = "
    PRAGMA journal_mode = WAL;
    PRAGMA synchronous = FULL;
    CREATE TABLE IF NOT EXISTS docs (
        doc BLOB PRIMARY KEY,
        head BLOB NOT NULL,
        seq INTEGER NOT NULL
    );
    CREATE TABLE IF NOT EXISTS lines (
        line BLOB PRIMARY KEY,
        head BLOB NOT NULL,
        seq INTEGER NOT NULL
    );
    CREATE TABLE IF NOT EXISTS cards (
        doc BLOB PRIMARY KEY,
        card BLOB NOT NULL,
        seq INTEGER NOT NULL
    );
    CREATE TABLE IF NOT EXISTS mints (
        doc BLOB NOT NULL,
        n INTEGER NOT NULL,
        mint BLOB NOT NULL,
        seq INTEGER NOT NULL,
        PRIMARY KEY (doc, n)
    );
    CREATE TABLE IF NOT EXISTS jobs (
        ticket BLOB PRIMARY KEY,
        session BLOB NOT NULL,
        state BLOB NOT NULL,
        tries INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE IF NOT EXISTS usage (
        day INTEGER NOT NULL,
        tier INTEGER NOT NULL,
        tokens INTEGER NOT NULL,
        PRIMARY KEY (day, tier)
    );
    CREATE TABLE IF NOT EXISTS costs (
        day INTEGER NOT NULL,
        tier INTEGER NOT NULL,
        micros INTEGER NOT NULL,
        PRIMARY KEY (day, tier)
    );
    CREATE TABLE IF NOT EXISTS indexed (
        doc BLOB PRIMARY KEY,
        head BLOB NOT NULL
    );
    CREATE TABLE IF NOT EXISTS scheme (
        version INTEGER NOT NULL
    );
    CREATE TABLE IF NOT EXISTS feed (
        seq INTEGER PRIMARY KEY AUTOINCREMENT,
        doc BLOB NOT NULL,
        item BLOB NOT NULL,
        name BLOB
    );
    CREATE UNIQUE INDEX IF NOT EXISTS named ON feed (name);
    CREATE TABLE IF NOT EXISTS devices (
        device BLOB PRIMARY KEY,
        token BLOB NOT NULL
    );
    CREATE TABLE IF NOT EXISTS codes (
        secret BLOB NOT NULL,
        until INTEGER NOT NULL
    );
    CREATE TABLE IF NOT EXISTS offers (
        device BLOB PRIMARY KEY,
        spent INTEGER NOT NULL
    );
    CREATE TABLE IF NOT EXISTS gone (
        doc BLOB PRIMARY KEY,
        head BLOB NOT NULL,
        time INTEGER NOT NULL
    );
    CREATE TABLE IF NOT EXISTS doomed (
        hash BLOB PRIMARY KEY,
        since INTEGER NOT NULL
    );
    CREATE TABLE IF NOT EXISTS erased (
        times INTEGER NOT NULL
    );
";

/// What documents say, by glyph: as it is there, and as it reads if that is
/// otherwise.
const WORDS: &str = "
    CREATE VIRTUAL TABLE IF NOT EXISTS words USING fts5(
        text,
        read,
        doc UNINDEXED,
        chain UNINDEXED,
        tokenize = 'unicode61 remove_diacritics 2'
    );
";

/* TYPE ALIASES */

/// A new document: with its first head, and its entry's first version, which
/// has a card.
pub type Fresh = (DocID, Hash, (Hash, Card));

/* API STRUCTURES */

/// The tables.
pub struct Db {
    sql: Connection,
}

/// A look at the tables from beside the server that writes to them.
pub(crate) struct Watch {
    sql: Connection,
}

/// All that the objects are kept for, as the tables have it at one moment.
#[derive(Default)]
pub(crate) struct Ledger {
    /// The numbered versions of each document.
    pub(crate) mints: HashMap<DocID, Vec<Hash>>,
    /// What each document is called.
    pub(crate) titles: HashMap<DocID, String>,
    /// The entries, by document, and how the devices are set.
    pub(crate) lines: Vec<(Line, Hash)>,
    pub(crate) gone: Vec<Gone>,
    /// What the answers there are show.
    pub(crate) figures: Vec<Hash>,
    /// What a person let go of for good, whether or not something needs it.
    pub(crate) doomed: HashSet<Hash>,
    /// The documents there are, each with its head.
    pub(crate) docs: Vec<(DocID, Hash)>,
    /// What tells that the tables changed since.
    pub(crate) state: (u64, i64),
}

/// A document deleted: the head it had, and when it was, if that was noted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Gone {
    pub(crate) time: Option<Stamp>,
    pub(crate) head: Hash,
    pub(crate) doc: DocID,
}

/* IMPLEMENTATIONS */

impl Watch {
    /// A look at the tables in `path`.
    pub(crate) fn over(path: &Path) -> Result<Watch> {
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY;
        let sql = Connection::open_with_flags(path, flags)?;
        Ok(Watch { sql })
    }

    /// A number that another takes the place of once anything in the tables
    /// changes; it means nothing to another look.
    pub(crate) fn state(&self) -> Result<i64> {
        let state = "PRAGMA data_version";
        Ok(self
            .sql
            .query_row(state, [], |row| row.get(0))?)
    }

    /// How many times something was let go of for good.
    pub(crate) fn erased(&self) -> Result<u64> {
        let times = "SELECT coalesce(max(times), 0) FROM erased";
        Ok(self
            .sql
            .query_row(times, [], |row| row.get(0))?)
    }

    /// Copies the tables to `path`, all as they are at one moment, whoever
    /// writes to them meanwhile.
    pub(crate) fn copy(&self, path: &Path) -> Result<()> {
        let mut to = Connection::open(path)?;
        let copied = Backup::new(&self.sql, &mut to)?.step(-1)?;
        match copied {
            StepResult::Done => Ok(()),
            _ => bail!("The tables are in use."),
        }
    }
}

impl Db {
    /// The tables in `path`, created if missing.
    pub fn open(path: &Path) -> Result<Db> {
        let sql = Connection::open(path)?;
        let layout: i64 =
            sql.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if layout > LAYOUT {
            bail!("The tables are laid out by a newer server.");
        }
        let tables: i64 = sql.query_row(
            "SELECT count(*) FROM sqlite_master WHERE name = 'jobs'",
            [],
            |row| row.get(0),
        )?;
        if layout == 0 && tables > 0 {
            bail!("The tables are from before servers told their layout.");
        }
        sql.execute_batch(SCHEMA)?;
        sql.execute_batch(WORDS)?;
        sql.pragma_update(None, "user_version", LAYOUT)?;
        let db = Db { sql };
        db.note()?;
        Ok(db)
    }

    /// The tables of the library kept in `dir`, which must hold one: a
    /// folder mistyped is no library without devices.
    pub fn held(dir: &Path) -> Result<Db> {
        let path = dir.join(TABLES);
        if !path.is_file() {
            bail!("There is no library in {}.", dir.display());
        }
        Db::open(&path)
    }

    /// The tables of the library kept in `dir`, all as they are now, to be
    /// read alone, whether a server is running on it or not.
    pub(crate) fn seen(dir: &Path) -> Result<Db> {
        let path = dir.join(TABLES);
        if !path.is_file() {
            bail!("There is no library in {}.", dir.display());
        }
        let Watch { sql } = Watch::over(&path)?;
        let layout: i64 =
            sql.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if layout != LAYOUT {
            bail!("The tables are laid out by another version of the server.");
        }
        sql.execute_batch("BEGIN")?;
        Ok(Db { sql })
    }

    /// The version `line` is at, if it has any, and the feed sequence it
    /// was moved there at.
    pub fn at(&self, line: Line) -> Result<Option<(Hash, u64)>> {
        if let Line::Content(doc) = line {
            return self.head(doc);
        }
        self.one(
            "SELECT head, seq FROM lines WHERE line = ?1",
            [bytes(&line)],
            |row| Ok((Hash::new(row.get(0)?), row.get(1)?)),
        )
    }

    /// The device whose configuration moved last, if there is any, and the
    /// version that is at.
    pub fn configured(&self) -> Result<Option<(DeviceID, Hash)>> {
        Ok(self.tablets()?.into_iter().next())
    }

    /// The highest id a preset or job offered to `device` was given: 0 if
    /// none was.
    pub fn spent(&self, device: DeviceID) -> Result<u16> {
        let spent = self.one(
            "SELECT spent FROM offers WHERE device = ?1",
            [device.bytes()],
            |row| Ok(row.get(0)?),
        )?;
        Ok(spent.unwrap_or_default())
    }

    /// Says that all ids up to `to` were given to what was offered to
    /// `device`, if those up to `from` were until now: another, in this
    /// process or not, may have given some since.
    pub fn spend(
        &self,
        device: DeviceID,
        (from, to): (u16, u16),
    ) -> Result<bool> {
        let changed = self.sql.execute(
            "INSERT INTO offers VALUES (?1, ?3) ON CONFLICT (device)
             DO UPDATE SET spent = excluded.spent WHERE spent = ?2",
            params![device.bytes(), from, to.max(from)],
        )?;
        Ok(changed > 0)
    }

    /// The version each device's configuration is at, the one that moved last
    /// first.
    pub fn tablets(&self) -> Result<Vec<(DeviceID, Hash)>> {
        let mut kind = bytes(&Line::Config(DeviceID::new([0; 16])));
        kind.truncate(1);
        let lines = self
            .sql
            .prepare(
                "SELECT line, head FROM lines WHERE substr(line, 1, 1) = ?1
                 ORDER BY seq DESC",
            )?
            .query_and_then([kind], |row| {
                let line: Line = whole(&row.get::<_, Vec<u8>>(0)?)?;
                Ok((line, Hash::new(row.get(1)?)))
            })?
            .collect::<Result<Vec<(Line, Hash)>>>()?;
        Ok(lines
            .into_iter()
            .filter_map(|(line, head)| match line {
                Line::Config(device) => Some((device, head)),
                Line::Content(_) | Line::Entry(_) => None,
            })
            .collect())
    }

    /// Makes `to` the latest version of how `device` is set. Returns the feed
    /// sequence.
    pub fn turned(&mut self, device: DeviceID, to: Hash) -> Result<u64> {
        let step = self.sql.transaction()?;
        let seq = moved(&step, Line::Config(device), to)?;
        step.commit()?;
        Ok(seq)
    }

    /// The head of `doc`, if it has one, and the feed sequence it was set
    /// at.
    pub fn head(&self, doc: DocID) -> Result<Option<(Hash, u64)>> {
        self.one(
            "SELECT head, seq FROM docs WHERE doc = ?1",
            [doc.bytes()],
            |row| Ok((Hash::new(row.get(0)?), row.get(1)?)),
        )
    }

    /// The card of `doc`, if it has one, and the feed sequence it was set
    /// at.
    pub fn card(&self, doc: DocID) -> Result<Option<(Card, u64)>> {
        self.one(
            "SELECT card, seq FROM cards WHERE doc = ?1",
            [doc.bytes()],
            |row| Ok((whole(&row.get::<_, Vec<u8>>(0)?)?, row.get(1)?)),
        )
    }

    /// The versions of `doc`, oldest first, each with the feed sequence it
    /// was added at.
    pub fn mints(&self, doc: DocID) -> Result<Vec<(Mint, u64)>> {
        self.sql
            .prepare("SELECT mint, seq FROM mints WHERE doc = ?1 ORDER BY n")?
            .query_and_then([doc.bytes()], |row| {
                Ok((whole(&row.get::<_, Vec<u8>>(0)?)?, row.get(1)?))
            })?
            .collect()
    }

    /// Makes `head` the head of `doc`. If it had none, as when it comes back
    /// after it was deleted, what stayed of it is news again too. Returns
    /// the feed sequence.
    pub fn set(&mut self, doc: DocID, head: Hash) -> Result<u64> {
        let (entry, mints) = match self.head(doc)? {
            None => (self.entry(doc)?, self.mints(doc)?),
            Some(_) => (None, Vec::new()),
        };
        let mints: Vec<Mint> = mints
            .into_iter()
            .map(|(mint, _)| mint)
            .collect();
        let step = self.sql.transaction()?;
        let seq = headed(&step, doc, head)?;
        if let Some(entry) = entry {
            entered(&step, doc, entry)?;
        }
        if !mints.is_empty() {
            record(&step, &Item::Mints { mints, doc })?;
        }
        step.commit()?;
        Ok(seq)
    }

    /// The latest version of `doc`'s entry and the card it has, if it has
    /// one.
    fn entry(&self, doc: DocID) -> Result<Option<(Hash, Card)>> {
        let version = self.at(Line::Entry(doc))?;
        let card = self.card(doc)?;
        Ok(version
            .zip(card)
            .map(|((version, _), (card, _))| (version, card)))
    }

    /// Adds `docs`, all of them or none.
    pub fn add(&mut self, docs: Vec<Fresh>) -> Result<()> {
        let step = self.sql.transaction()?;
        docs.into_iter()
            .try_for_each(|(doc, head, entry)| {
                headed(&step, doc, head)?;
                entered(&step, doc, entry).map(drop)
            })?;
        step.commit()?;
        Ok(())
    }

    /// Makes `entry`, a version and the card it has, the latest of `doc`'s
    /// entry. Returns the feed sequence.
    pub fn entered(&mut self, doc: DocID, entry: (Hash, Card)) -> Result<u64> {
        let step = self.sql.transaction()?;
        let seq = entered(&step, doc, entry)?;
        step.commit()?;
        Ok(seq)
    }

    /// Adds `mint` after the versions of `doc`. Returns the feed sequence.
    pub fn minted(&mut self, doc: DocID, mint: Mint) -> Result<u64> {
        let mut mints: Vec<Mint> = self
            .mints(doc)?
            .into_iter()
            .map(|(mint, _)| mint)
            .collect();
        let (n, bytes) = (mints.len() as i64, bytes(&mint));
        mints.push(mint);
        let step = self.sql.transaction()?;
        let seq = record(&step, &Item::Mints { mints, doc })?;
        step.execute(
            "INSERT INTO mints (doc, n, mint, seq) VALUES (?1, ?2, ?3, ?4)",
            params![doc.bytes(), n, bytes, seq],
        )?;
        step.commit()?;
        Ok(seq)
    }

    /// The state of the job under `ticket`, if there is one, and the
    /// session it was asked from. One that does not read, left by another
    /// build, counts as running, and so is asked anew.
    pub fn job(&self, ticket: &Hash) -> Result<Option<(JobState, DocID)>> {
        self.one(
            "SELECT state, session FROM jobs WHERE ticket = ?1",
            [ticket.bytes()],
            |row| {
                let state = whole(&row.get::<_, Vec<u8>>(0)?);
                let state = state.unwrap_or(JobState::Running);
                Ok((state, DocID::new(row.get(1)?)))
            },
        )
    }

    /// Has no device paired, nor about to be.
    pub fn part(&self) -> Result<()> {
        self.sql
            .execute_batch("DELETE FROM devices; DELETE FROM codes;")?;
        Ok(())
    }

    /// Whether no document has a head.
    pub fn bare(&self) -> Result<bool> {
        Ok(self.sql.query_row(
            "SELECT NOT EXISTS (SELECT 1 FROM docs)",
            [],
            |row| row.get(0),
        )?)
    }

    /// Every document with a head, with that head.
    pub fn docs(&self) -> Result<Vec<(DocID, Hash)>> {
        self.sql
            .prepare("SELECT doc, head FROM docs ORDER BY seq DESC")?
            .query_and_then([], |row| {
                Ok((DocID::new(row.get(0)?), Hash::new(row.get(1)?)))
            })?
            .collect()
    }

    /// Adds `spent` to what tier `tier` cost on `day`, counted in days
    /// since 1970 (UTC).
    pub fn used(&mut self, day: u64, tier: Tier, spent: Spent) -> Result<()> {
        let step = self.sql.transaction()?;
        step.execute(
            "INSERT INTO usage (day, tier, tokens) VALUES (?1, ?2, ?3)
             ON CONFLICT (day, tier) DO UPDATE SET tokens = tokens + ?3",
            params![day, tier.byte(), spent.tokens],
        )?;
        step.execute(
            "INSERT INTO costs (day, tier, micros) VALUES (?1, ?2, ?3)
             ON CONFLICT (day, tier) DO UPDATE SET micros = micros + ?3",
            params![day, tier.byte(), spent.micros],
        )?;
        step.commit()?;
        Ok(())
    }

    /// What each tier cost from day `since` on, every tier listed. Money
    /// is counted only since the server first knew the prices.
    pub fn usage(&self, since: u64) -> Result<Vec<(Tier, Spent)>> {
        let sum = |sql: &str, tier: Tier| {
            self.sql
                .query_row(sql, [since, tier.byte()], |row| row.get(0))
        };
        Tier::ALL
            .into_iter()
            .map(|tier| {
                let spent = Spent {
                    tokens: sum(
                        "SELECT COALESCE(SUM(tokens), 0) FROM usage
                         WHERE day >= ?1 AND tier = ?2",
                        tier,
                    )?,
                    micros: sum(
                        "SELECT COALESCE(SUM(micros), 0) FROM costs
                         WHERE day >= ?1 AND tier = ?2",
                        tier,
                    )?,
                };
                Ok((tier, spent))
            })
            .collect()
    }

    /// The first day of the month `day` is in, both counted in days since
    /// 1970 (UTC).
    pub fn month(&self, day: u64) -> Result<u64> {
        let first = self.sql.query_row(
            "SELECT unixepoch(?1 * 86400, 'unixepoch', 'start of month')
             / 86400",
            [day],
            |row| row.get(0),
        )?;
        Ok(first)
    }

    /// Records `state` as what the job under `ticket` came to, if it runs, and
    /// tells the news of it if it is an answer to what `ran` by itself on a
    /// tablet, each run as a thing of its own.
    pub fn ended(
        &mut self,
        ticket: &Hash,
        state: &JobState,
        ran: Option<(DeviceID, Asked)>,
    ) -> Result<()> {
        let step = self.sql.transaction()?;
        let ended = step.execute(
            "UPDATE jobs SET state = ?2 WHERE ticket = ?1 AND state = ?3",
            params![
                ticket.bytes(),
                bytes(state),
                bytes(&JobState::Running)
            ],
        )?;
        if let (1, Some((device, ask)), JobState::Done(_)) = (ended, ran, state)
        {
            record(&step, &Item::Ran { device, ask })?;
        }
        step.commit()?;
        Ok(())
    }

    /// Records the job under `ticket`, asked from session `session`, as
    /// started once more, running. Returns how many times it has started.
    pub fn start(&mut self, ticket: Hash, session: DocID) -> Result<u64> {
        let key = ticket.bytes();
        self.sql.execute(
            "INSERT INTO jobs (ticket, session, state, tries)
             VALUES (?1, ?2, ?3, 1)
             ON CONFLICT (ticket) DO UPDATE SET state = ?3, tries = tries + 1",
            params![key, session.bytes(), bytes(&JobState::Running),],
        )?;
        let tries = self.sql.query_row(
            "SELECT tries FROM jobs WHERE ticket = ?1",
            [key],
            |row| row.get(0),
        )?;
        Ok(tries)
    }

    /// Has the last start of the job under `ticket` not count, if it runs, as
    /// it was stopped by a server that ended.
    pub fn spare(&mut self, ticket: &Hash) -> Result<()> {
        self.sql.execute(
            "UPDATE jobs SET tries = tries - 1
             WHERE ticket = ?1 AND state = ?2",
            params![ticket.bytes(), bytes(&JobState::Running)],
        )?;
        Ok(())
    }

    /// Records that the index is made by the indexer's `version`,
    /// forgetting what it holds if it was made by another, so that every
    /// document is indexed again. Returns whether it was.
    pub fn scheme(&mut self, version: i64) -> Result<bool> {
        let kept: Option<i64> =
            self.one("SELECT version FROM scheme", [], |row| {
                Ok(row.get(0)?)
            })?;
        if kept == Some(version) {
            return Ok(false);
        }
        let step = self.sql.transaction()?;
        step.execute("DROP TABLE words", [])?;
        step.execute_batch(WORDS)?;
        step.execute("DELETE FROM indexed", [])?;
        step.execute("DELETE FROM scheme", [])?;
        step.execute(
            "INSERT INTO scheme (version) VALUES (?1)",
            [version],
        )?;
        step.commit()?;
        Ok(true)
    }

    /// The documents whose latest head the index does not hold, with that
    /// head.
    pub fn stale(&self) -> Result<Vec<(DocID, Hash)>> {
        self.sql
            .prepare(
                "SELECT docs.doc, docs.head FROM docs
                 LEFT JOIN indexed ON docs.doc = indexed.doc
                 WHERE indexed.head IS NULL OR indexed.head != docs.head",
            )?
            .query_and_then([], |row| {
                Ok((DocID::new(row.get(0)?), Hash::new(row.get(1)?)))
            })?
            .collect()
    }

    /// Indexes head `head` of `doc` as saying `said`, each glyph's chain
    /// and text, in place of what the index held of it: unless that is not
    /// its latest any more, as when it was deleted meanwhile.
    pub fn index(
        &mut self,
        doc: DocID,
        head: Hash,
        said: &[(Vec<GlyphID>, String)],
    ) -> Result<()> {
        if self
            .head(doc)?
            .is_none_or(|(now, _)| now != head)
        {
            return Ok(());
        }
        let key = doc.bytes();
        let step = self.sql.transaction()?;
        step.execute("DELETE FROM words WHERE doc = ?1", [key])?;
        said.iter()
            .try_for_each(|(chain, text)| {
                let read = Some(read(text)).filter(|read| read != text);
                step.execute(
                    "INSERT INTO words (text, read, doc, chain)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![text, read, key.as_slice(), bytes(chain)],
                )
                .map(drop)
            })?;
        step.execute(
            "INSERT INTO indexed (doc, head) VALUES (?1, ?2)
             ON CONFLICT (doc) DO UPDATE SET head = ?2",
            params![key, head.bytes()],
        )?;
        step.commit()?;
        Ok(())
    }

    /// The glyphs whose text matches `query`, of `docs` alone if any are
    /// given, best first, at most `limit`: each one's document and chain, and a
    /// snippet of its text with the matched words between [`OPEN`] and
    /// [`CLOSE`].
    pub fn search(
        &self,
        query: &str,
        docs: Option<&[DocID]>,
        limit: usize,
    ) -> Result<Vec<(DocID, Vec<GlyphID>, String)>> {
        let mut rows = self.sql.prepare(
            "SELECT doc, chain, snippet(words, -1, ?2, ?3, '…', 16)
             FROM words WHERE words MATCH ?1
             AND (?5 IS NULL
                 OR lower(hex(doc)) IN (SELECT value FROM json_each(?5)))
             ORDER BY rank LIMIT ?4",
        )?;
        let (open, close) = (OPEN.to_string(), CLOSE.to_string());
        let docs = docs.map(|docs| {
            let named = docs.iter().map(DocID::to_string);
            Value::from(named.collect::<Vec<_>>()).to_string()
        });
        let rows = rows
            .query_map(params![query, open, close, limit, docs], |row| {
                Ok((
                    row.get::<_, Vec<u8>>(0)?,
                    row.get::<_, Vec<u8>>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows
            .into_iter()
            .filter_map(|(doc, chain, snippet)| {
                Some((whole(&doc).ok()?, whole(&chain).ok()?, snippet))
            })
            .collect())
    }

    /// Deletes `doc`'s head, and what the index holds of it; its card and
    /// versions stay, and the head it had is noted. Returns the feed sequence.
    pub fn delete(&mut self, doc: DocID) -> Result<u64> {
        let step = self.sql.transaction()?;
        let seq = record(&step, &Item::Deleted(doc))?;
        let key = doc.bytes();
        step.execute(
            "INSERT OR REPLACE INTO gone (doc, head, time)
             SELECT doc, head, ?2 FROM docs WHERE doc = ?1",
            params![key, stamp().0],
        )?;
        step.execute("DELETE FROM words WHERE doc = ?1", [key])?;
        step.execute("DELETE FROM indexed WHERE doc = ?1", [key])?;
        step.execute("DELETE FROM docs WHERE doc = ?1", [doc.bytes()])?;
        step.commit()?;
        Ok(seq)
    }

    /// All that the objects are kept for, now.
    pub(crate) fn ledger(&self) -> Result<Ledger> {
        let mut ledger = Ledger {
            docs: self.docs()?,
            state: self.state()?,
            gone: self.gone()?,
            ..Ledger::default()
        };
        self.each("SELECT doc, mint FROM mints ORDER BY n", |row| {
            let mint: Mint = whole(&row.get::<_, Vec<u8>>(1)?)?;
            ledger
                .mints
                .entry(DocID::new(row.get(0)?))
                .or_default()
                .push(mint.head);
            Ok(())
        })?;
        self.each("SELECT doc, card FROM cards", |row| {
            let card: Card = whole(&row.get::<_, Vec<u8>>(1)?)?;
            ledger
                .titles
                .insert(DocID::new(row.get(0)?), card.title);
            Ok(())
        })?;
        self.each("SELECT line, head FROM lines", |row| {
            let line: Line = whole(&row.get::<_, Vec<u8>>(0)?)?;
            ledger
                .lines
                .push((line, Hash::new(row.get(1)?)));
            Ok(())
        })?;
        self.each("SELECT state FROM jobs", |row| {
            let state = whole(&row.get::<_, Vec<u8>>(0)?);
            if let Ok(JobState::Done(answer)) = state {
                ledger
                    .figures
                    .extend(answer.figures());
            }
            Ok(())
        })?;
        self.each("SELECT hash FROM doomed", |row| {
            ledger
                .doomed
                .insert(Hash::new(row.get(0)?));
            Ok(())
        })?;
        Ok(ledger)
    }

    /// What is another once anything in the tables changed, by whoever.
    pub(crate) fn state(&self) -> Result<(u64, i64)> {
        let others = self
            .sql
            .query_row("PRAGMA data_version", [], |row| row.get(0))?;
        Ok((self.sql.total_changes(), others))
    }

    /// Lets go for good of `what`, objects each of which goes once nothing
    /// needs it; and of all the tables say of `whole`, a document deleted, if
    /// one is given: the news of it says no more than that it is.
    pub(crate) fn doom(
        &mut self,
        what: impl IntoIterator<Item = Hash>,
        whole: Option<DocID>,
    ) -> Result<()> {
        self.sql
            .pragma_update(None, "secure_delete", true)?;
        let step = self.sql.transaction()?;
        let since = stamp().0;
        what.into_iter()
            .try_for_each(|hash| {
                step.execute(
                "INSERT OR REPLACE INTO doomed (hash, since) VALUES (?1, ?2)",
                params![hash.bytes(), since],
            )
            .map(drop)
            })?;
        if let Some(doc) = whole {
            let key = doc.bytes();
            step.execute(
                "UPDATE feed SET item = ?2 WHERE doc = ?1",
                params![bytes(&doc), bytes(&Item::Deleted(doc))],
            )?;
            step.execute(
                "DELETE FROM lines WHERE line = ?1",
                [bytes(&Line::Entry(doc))],
            )?;
            step.execute("DELETE FROM jobs WHERE session = ?1", [key])?;
            step.execute("DELETE FROM mints WHERE doc = ?1", [key])?;
            step.execute("DELETE FROM cards WHERE doc = ?1", [key])?;
            step.execute("DELETE FROM gone WHERE doc = ?1", [key])?;
            step.execute(
                "INSERT INTO words (words) VALUES ('optimize')",
                [],
            )?;
        }
        step.commit()?;
        Ok(())
    }

    /// Notes that something is about to need those of `hashes` that were let
    /// go of: they stay a while more.
    pub(crate) fn spared(&self, hashes: &[Hash]) -> Result<()> {
        let mut spares = self
            .sql
            .prepare("UPDATE doomed SET since = ?2 WHERE hash = ?1")?;
        let since = stamp().0;
        hashes
            .iter()
            .try_for_each(|hash| {
                spares
                    .execute(params![hash.bytes(), since])
                    .map(drop)
            })?;
        Ok(())
    }

    /// What was let go of before `time`, and is there still.
    pub(crate) fn ripe(&self, time: Stamp) -> Result<Vec<Hash>> {
        self.sql
            .prepare("SELECT hash FROM doomed WHERE since < ?1")?
            .query_and_then([time.0], |row| Ok(Hash::new(row.get(0)?)))?
            .collect()
    }

    /// Notes that `hashes`, let go of, are there no more.
    pub(crate) fn swept(&mut self, hashes: &[Hash]) -> Result<()> {
        let step = self.sql.transaction()?;
        hashes
            .iter()
            .try_for_each(|hash| {
                step.execute(
                    "DELETE FROM doomed WHERE hash = ?1",
                    [hash.bytes()],
                )
                .map(drop)
            })?;
        step.execute(
            "INSERT INTO erased (times)
             SELECT coalesce(max(times), 0) + 1 FROM erased",
            [],
        )?;
        step.commit()?;
        Ok(())
    }

    /// The documents deleted, the last one first.
    fn gone(&self) -> Result<Vec<Gone>> {
        self.sql
            .prepare("SELECT doc, head, time FROM gone ORDER BY time DESC")?
            .query_and_then([], |row| {
                let time: i64 = row.get(2)?;
                Ok(Gone {
                    time: (time > 0).then_some(Stamp(time)),
                    head: Hash::new(row.get(1)?),
                    doc: DocID::new(row.get(0)?),
                })
            })?
            .collect()
    }

    /// Notes the documents that a server from before it noted them deleted,
    /// each with the last head the news told of it.
    fn note(&self) -> Result<()> {
        let mut unnoted = Vec::new();
        self.each(
            "SELECT doc FROM cards WHERE doc NOT IN (SELECT doc FROM docs)
             AND doc NOT IN (SELECT doc FROM gone)",
            |row| {
                unnoted.push(DocID::new(row.get(0)?));
                Ok(())
            },
        )?;
        unnoted
            .into_iter()
            .try_for_each(|doc| {
                let mut last = None;
                let told = "SELECT item FROM feed WHERE doc = ?1 ORDER BY seq";
                self.sql
                    .prepare(told)?
                    .query_and_then([bytes(&doc)], |row| {
                        Ok(Item::read(&row.get::<_, Vec<u8>>(0)?)?)
                    })?
                    .collect::<Result<Vec<_>>>()?
                    .into_iter()
                    .flatten()
                    .for_each(|item| {
                        if let Item::Head { head, .. } = item {
                            last = Some(head);
                        }
                    });
                let Some(head) = last else {
                    return Ok(());
                };
                self.sql.execute(
                    "INSERT INTO gone (doc, head, time) VALUES (?1, ?2, 0)",
                    params![doc.bytes(), head.bytes()],
                )?;
                Ok(())
            })
    }

    /// Has `take` take each row that `sql` finds.
    fn each(
        &self,
        sql: &str,
        take: impl FnMut(&Row<'_>) -> Result<()>,
    ) -> Result<()> {
        self.sql
            .prepare(sql)?
            .query_and_then([], take)?
            .collect()
    }

    /// Offers to pair a device by the code whose secret is `secret`, until
    /// `until`, in seconds since 1970, and by no other.
    pub fn offer(&mut self, secret: Hash, until: u64) -> Result<()> {
        let work = self.sql.transaction()?;
        work.execute("DELETE FROM codes", [])?;
        work.execute(
            "INSERT INTO codes (secret, until) VALUES (?1, ?2)",
            params![secret.bytes(), until],
        )?;
        work.commit()?;
        Ok(())
    }

    /// The secret of the code that holds at `now`, if one does.
    pub fn offered(&self, now: u64) -> Result<Option<Hash>> {
        self.one(
            "SELECT secret FROM codes WHERE until > ?1",
            [now],
            |row| Ok(Hash::new(row.get(0)?)),
        )
    }

    /// Answers `device` from now on, by the token whose hash is `token`,
    /// in place of any before, and spends the code offered.
    pub fn pair(&mut self, device: DeviceID, token: Hash) -> Result<()> {
        let work = self.sql.transaction()?;
        work.execute("DELETE FROM codes", [])?;
        work.execute(
            "INSERT OR REPLACE INTO devices (device, token) VALUES (?1, ?2)",
            params![device.bytes(), token.bytes()],
        )?;
        work.commit()?;
        Ok(())
    }

    /// Every device paired with the server.
    pub fn devices(&self) -> Result<Vec<DeviceID>> {
        self.sql
            .prepare("SELECT device FROM devices ORDER BY device")?
            .query_and_then([], |row| Ok(DeviceID::new(row.get(0)?)))?
            .collect()
    }

    /// Unpairs `device`: its token is refused from now on.
    pub fn revoke(&mut self, device: DeviceID) -> Result<()> {
        self.sql.execute(
            "DELETE FROM devices WHERE device = ?1",
            [device.bytes()],
        )?;
        Ok(())
    }

    /// Whether a device was given the token whose hash is `token`.
    pub fn paired(&self, token: Hash) -> Result<bool> {
        let found: i64 = self.sql.query_row(
            "SELECT count(*) FROM devices WHERE token = ?1",
            [token.bytes()],
            |row| row.get(0),
        )?;
        Ok(found > 0)
    }

    /// The changes after sequence `since`, oldest first, and the sequence
    /// to read from next: the latest of each kind to each document, which
    /// says all that those before did, so that an answer stays as small as
    /// the library, however long it was written in, and not as large as its
    /// history. A change of a kind this build does not know is
    /// passed over, and one it cannot read is logged and passed over, so
    /// neither holds a device back.
    pub fn feed(&self, since: u64) -> Result<(Vec<Item>, u64)> {
        let mut rows = self.sql.prepare(
            "SELECT max(seq), item FROM feed WHERE seq > ?1
             GROUP BY doc, substr(item, 1, 1) ORDER BY 1",
        )?;
        let rows = rows
            .query_map([since], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<Vec<(u64, Vec<u8>)>>>()?;
        let next = rows
            .last()
            .map_or(since, |(seq, _)| *seq);
        let items = rows
            .iter()
            .filter_map(|(seq, item)| {
                Item::read(item)
                    .inspect_err(|e| {
                        log(format_args!(
                            "feed row {seq}: {e:#}; \
                             passed over"
                        ));
                    })
                    .ok()
                    .flatten()
            })
            .collect();
        Ok((items, next))
    }

    /// The last sequence the feed gave, whatever it holds still.
    pub fn tail(&self) -> Result<u64> {
        let tail = self.one(
            "SELECT seq FROM sqlite_sequence WHERE name = 'feed'",
            [],
            |row| Ok(row.get(0)?),
        )?;
        Ok(tail.unwrap_or_default())
    }

    /// The name of the last row of the feed, if it has any.
    pub fn last(&self) -> Result<Option<NewsID>> {
        let last = self.one(
            "SELECT name FROM feed ORDER BY seq DESC LIMIT 1",
            [],
            |row| Ok(row.get(0)?),
        )?;
        Ok(last.flatten().map(NewsID::new))
    }

    /// The sequence of the feed's row named `name`, if it has one.
    pub fn named(&self, name: NewsID) -> Result<Option<u64>> {
        self.one(
            "SELECT seq FROM feed WHERE name = ?1",
            [name.bytes()],
            |row| Ok(row.get(0)?),
        )
    }

    /// What `read` makes of the first row that `sql` finds for `given`, if it
    /// finds one.
    fn one<T>(
        &self,
        sql: &str,
        given: impl Params,
        read: impl Fn(&Row<'_>) -> Result<T>,
    ) -> Result<Option<T>> {
        self.sql
            .prepare(sql)?
            .query_and_then(given, read)?
            .next()
            .transpose()
    }
}

/// Makes `head` the head of `doc` within `step`. Returns the feed sequence.
fn headed(step: &Transaction<'_>, doc: DocID, head: Hash) -> Result<u64> {
    let seq = record(step, &Item::Head { doc, head })?;
    step.execute(
        "INSERT INTO docs (doc, head, seq) VALUES (?1, ?2, ?3)
         ON CONFLICT (doc) DO UPDATE SET head = ?2, seq = ?3",
        params![doc.bytes(), head.bytes(), seq],
    )?;
    step.execute("DELETE FROM gone WHERE doc = ?1", [doc.bytes()])?;
    Ok(seq)
}

/// Makes version `to`, which has `card`, the latest of `doc`'s entry within
/// `step`. Returns the feed sequence.
fn entered(
    step: &Transaction<'_>,
    doc: DocID,
    (to, card): (Hash, Card),
) -> Result<u64> {
    let bytes = bytes(&card);
    let card = Box::new(card);
    let seq = record(step, &Item::Card { card, doc })?;
    step.execute(
        "INSERT INTO cards (doc, card, seq) VALUES (?1, ?2, ?3)
         ON CONFLICT (doc) DO UPDATE SET card = ?2, seq = ?3",
        params![doc.bytes(), bytes, seq],
    )?;
    moved(step, Line::Entry(doc), to)
}

/// Makes `to` the latest version of `line`, any but what a document holds,
/// within `step`. Returns the feed sequence.
fn moved(step: &Transaction<'_>, line: Line, to: Hash) -> Result<u64> {
    let seq = record(step, &Item::Moved { line, to })?;
    step.execute(
        "INSERT INTO lines (line, head, seq) VALUES (?1, ?2, ?3)
         ON CONFLICT (line) DO UPDATE SET head = ?2, seq = ?3",
        params![bytes(&line), to.bytes(), seq],
    )?;
    Ok(seq)
}

/// Adds `item` to the feed within `step`, in place of the last of its kind
/// that told of the same thing. Returns its sequence.
fn record(step: &Transaction<'_>, item: &Item) -> Result<u64> {
    let about = match item {
        Item::Card { doc, .. }
        | Item::Head { doc, .. }
        | Item::Mints { doc, .. }
        | Item::Deleted(doc) => bytes(doc),
        Item::Ran { ask, .. } => bytes(&ask.ticket),
        Item::Moved { line, .. } => bytes(line),
    };
    step.execute(
        "INSERT INTO feed (doc, item, name)
         VALUES (?1, ?2, randomblob(16))",
        params![about, bytes(item)],
    )?;
    Ok(step.last_insert_rowid() as u64)
}

#[cfg(test)]
mod test {
    use super::*;

    use stepanova_core::meta::Meta;
    use stepanova_core::pack::saying;
    use stepanova_core::version::Bump;
    use stepanova_core::version::Semver;
    use stepanova_core::version::Stamp;
    use tempfile::tempdir;

    impl Db {
        /// Forgets which documents were deleted, as a server from before it
        /// noted them left it.
        pub(crate) fn unnote(&self) {
            self.sql
                .execute("DELETE FROM gone", [])
                .unwrap();
        }
    }

    #[test]
    fn a_document_that_comes_back_is_news_with_its_entry_and_versions() {
        let dir = tempdir().unwrap();
        let mut db = Db::open(&dir.path().join(TABLES)).unwrap();
        let doc = DocID::new([1; 16]);
        let head = Hash::of(b"head");
        let card = Meta::new("Note".into(), Stamp(1)).card();
        let entry = (Hash::of(b"entry"), card);
        let mint = Mint {
            number: Semver::next(None, Bump::Minor),
            message: "First".into(),
            time: Stamp(1),
            print: None,
            head,
        };
        db.add(vec![(doc, head, entry.clone())])
            .unwrap();
        db.minted(doc, mint.clone())
            .unwrap();
        let gone = db.delete(doc).unwrap();
        db.set(doc, head).unwrap();
        let (items, _) = db.feed(gone).unwrap();
        let (to, card) = entry;
        let line = Line::Entry(doc);
        let told = [
            Item::Head { doc, head },
            Item::Card {
                card: Box::new(card),
                doc,
            },
            Item::Moved { line, to },
            Item::Mints {
                mints: vec![mint],
                doc,
            },
        ];
        assert_eq!(items, told);
        let last = db
            .set(doc, Hash::of(b"next"))
            .unwrap();
        let (items, next) = db.feed(last - 1).unwrap();
        assert_eq!(
            (items.len(), next),
            (1, last),
            "only the head after"
        );
    }

    #[test]
    fn a_line_that_moves_hides_no_news_of_another() {
        let dir = tempdir().unwrap();
        let mut db = Db::open(&dir.path().join(TABLES)).unwrap();
        let (doc, device) = (DocID::new([1; 16]), DeviceID::new([1; 16]));
        let card = Meta::new("Note".into(), Stamp(1)).card();
        let to = Hash::of(b"entry");
        db.entered(doc, (to, card))
            .unwrap();
        db.turned(device, to).unwrap();
        let (items, _) = db.feed(0).unwrap();
        let moved = [Line::Entry(doc), Line::Config(device)];
        let told = moved.map(|line| Item::Moved { line, to });
        assert_eq!(items[1..], told);
    }

    #[test]
    fn tables_from_before_layouts_are_refused() {
        let dir = tempdir().unwrap();
        let path = dir.path().join(TABLES);
        assert!(Db::open(&path).is_ok() && Db::open(&path).is_ok());
        let old = Connection::open(&path).unwrap();
        old.pragma_update(None, "user_version", 0)
            .unwrap();
        assert!(Db::open(&path).is_err());
    }

    #[test]
    fn tables_of_a_newer_server_are_refused() {
        let dir = tempdir().unwrap();
        let path = dir.path().join(TABLES);
        drop(Db::open(&path).unwrap());
        let newer = Connection::open(&path).unwrap();
        newer
            .pragma_update(None, "user_version", LAYOUT + 1)
            .unwrap();
        assert!(Db::open(&path).is_err());
    }

    #[test]
    fn a_feed_row_that_does_not_read_holds_back_no_other() {
        let dir = tempdir().unwrap();
        let mut db = Db::open(&dir.path().join(TABLES)).unwrap();
        let (doc, head) = (DocID::new([1; 16]), Hash::of(b"head"));
        let mut cut = bytes(&Item::Deleted(DocID::new([2; 16])));
        cut.pop();
        assert!(Item::read(&cut).is_err());
        db.sql
            .execute(
                "INSERT INTO feed (doc, item) VALUES (?1, ?2)",
                params![[2u8; 16], cut],
            )
            .unwrap();
        let last = db.set(doc, head).unwrap();
        let read = vec![Item::Head { doc, head }];
        assert_eq!(db.feed(0).unwrap(), (read, last));
    }

    #[test]
    fn a_feed_holds_what_is_latest_of_each_document_alone() {
        let dir = tempdir().unwrap();
        let mut db = Db::open(&dir.path().join(TABLES)).unwrap();
        let docs = [1, 2, 3].map(|n| DocID::new([n; 16]));
        let head = |n: u8| Hash::of(&[n]);
        (0..50).for_each(|n| {
            db.set(docs[0], head(n)).unwrap();
            db.set(docs[1], head(n)).unwrap();
        });
        db.set(docs[2], head(1)).unwrap();
        db.delete(docs[2]).unwrap();
        db.delete(docs[1]).unwrap();
        let last = db.set(docs[1], head(9)).unwrap();
        let (items, next) = db.feed(0).unwrap();
        let points = |doc, head| Item::Head { doc, head };
        let expected = [
            points(docs[0], head(49)),
            points(docs[2], head(1)),
            Item::Deleted(docs[2]),
            Item::Deleted(docs[1]),
            points(docs[1], head(9)),
        ];
        assert_eq!(items, expected);
        assert_eq!(next, last, "and is read up to its end");
        assert_eq!(db.feed(last).unwrap(), (Vec::new(), last));
    }

    #[test]
    fn a_search_of_some_documents_has_as_many_of_them_as_there_are() {
        let dir = tempdir().unwrap();
        let mut db = Db::open(&dir.path().join("server.db")).unwrap();
        let docs: Vec<DocID> = (0..9)
            .map(|n| DocID::new([0xa0 | n; 16]))
            .collect();
        docs.iter().for_each(|doc| {
            let said = [(vec![GlyphID(1)], "words".into())];
            db.set(*doc, Hash::of(b"head"))
                .unwrap();
            db.index(*doc, Hash::of(b"head"), &said)
                .unwrap();
        });
        let found = |of: Option<&[DocID]>| -> Vec<DocID> {
            let found = db
                .search("\"word\"*", of, 5)
                .unwrap();
            found
                .into_iter()
                .map(|(doc, ..)| doc)
                .collect()
        };
        assert_eq!(found(None).len(), 5, "the most there may be");
        assert_eq!(found(Some(&docs[7..])), docs[7..]);
        assert_eq!(found(Some(&[])), []);
    }

    #[test]
    fn a_head_is_stale_until_indexed() {
        let dir = tempdir().unwrap();
        let mut db = Db::open(&dir.path().join("server.db")).unwrap();
        let (doc, head) = (DocID::new([1; 16]), Hash::of(b"head"));
        db.set(doc, head).unwrap();
        assert_eq!(db.stale().unwrap(), [(doc, head)]);
        db.index(doc, head, &[(vec![GlyphID(1)], "words".into())])
            .unwrap();
        assert!(db.stale().unwrap().is_empty());
        assert!(db.scheme(1).unwrap(), "the first scheme");
        assert_eq!(db.stale().unwrap(), [(doc, head)], "indexed anew");
        db.index(doc, head, &[(vec![GlyphID(1)], "words".into())])
            .unwrap();
        assert!(!db.scheme(1).unwrap(), "the same scheme");
        assert!(db.stale().unwrap().is_empty(), "and kept");
        let found = db
            .search("\"word\"*", None, 5)
            .unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, &found[0].1),
            (doc, &vec![GlyphID(1)])
        );
        db.delete(doc).unwrap();
        db.index(doc, head, &[(vec![GlyphID(1)], "words".into())])
            .unwrap();
        assert!(
            db.search("\"word\"*", None, 5)
                .unwrap()
                .is_empty(),
            "deleted while it was read"
        );
    }

    #[test]
    fn a_job_comes_to_one_end_and_is_told_of_once() {
        let dir = tempdir().unwrap();
        let mut db = Db::open(&dir.path().join(TABLES)).unwrap();
        let (device, doc) = (DeviceID::new([1; 16]), DocID::new([2; 16]));
        let ask = Asked {
            version: Hash::of(b"version"),
            ticket: Hash::of(b"ticket"),
            turn: GlyphID::ROOT,
            doc,
        };
        let answer = JobState::Done(saying("Yes."));
        let end = |db: &mut Db, state: &JobState| {
            db.ended(&ask.ticket, state, Some((device, ask)))
                .unwrap();
            db.job(&ask.ticket).unwrap()
        };
        assert_eq!(end(&mut db, &answer), None, "it never began");
        db.start(ask.ticket, doc).unwrap();
        let cancelled = JobState::Cancelled;
        assert_eq!(
            end(&mut db, &cancelled),
            Some((cancelled.clone(), doc))
        );
        assert_eq!(end(&mut db, &answer), Some((cancelled, doc)));
        assert_eq!(db.feed(0).unwrap().0, [], "taken back");
        db.start(ask.ticket, doc).unwrap();
        [&answer, &answer]
            .into_iter()
            .for_each(|state| {
                end(&mut db, state);
            });
        assert_eq!(db.feed(0).unwrap().0, [Item::Ran { device, ask }]);
    }

    #[test]
    fn what_tiers_cost_adds_up_from_a_day_on() {
        let dir = tempdir().unwrap();
        let mut db = Db::open(&dir.path().join(TABLES)).unwrap();
        let spent = |tokens, micros| Spent { micros, tokens };
        [
            (10, Tier::Fast, spent(100, 5)),
            (12, Tier::Fast, spent(20, 1)),
            (12, Tier::Fast, spent(3, 1)),
            (12, Tier::Strongest, spent(7, 90)),
        ]
        .into_iter()
        .for_each(|(day, tier, cost)| db.used(day, tier, cost).unwrap());
        let since = |day| db.usage(day).unwrap();
        assert_eq!(
            since(11),
            [
                (Tier::Fast, spent(23, 2)),
                (Tier::Balanced, Spent::default()),
                (Tier::Strongest, spent(7, 90)),
            ]
        );
        assert_eq!(
            since(0)[0],
            (Tier::Fast, spent(123, 7)),
            "earlier too"
        );
    }

    #[test]
    fn a_month_starts_on_its_first_day() {
        let dir = tempdir().unwrap();
        let db = Db::open(&dir.path().join(TABLES)).unwrap();
        let day = 20_809;
        assert_eq!(db.month(day).unwrap(), 20_788, "2026-12-22");
        assert_eq!(db.month(20_788).unwrap(), 20_788);
        assert_eq!(db.month(20_787).unwrap(), 20_758, "in November");
    }
}
