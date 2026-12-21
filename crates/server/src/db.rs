//! # DB Module
//!
//! The server's tables, in SQLite with a write-ahead log and full syncs, so
//! a write is durable before it is acknowledged. Each document has one head,
//! one card, and its versions in order; each question asked, its job; every change to any of them is a
//! row of the feed, numbered in the order the server took it, which devices
//! read from wherever they left off. A change and its feed row are written
//! as one step.

use std::path::Path;

use anyhow::Result;
use anyhow::anyhow;
use rusqlite::Connection;
use rusqlite::OptionalExtension;
use rusqlite::Transaction;
use rusqlite::params;
use stepanova_core::codec::Decode;
use stepanova_core::codec::Encode;
use stepanova_core::codec::Reader;
use stepanova_core::codec::Writer;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::meta::Card;
use stepanova_core::version::Mint;
use stepanova_core::wire::Item;
use stepanova_core::wire::JobState;

/* CONSTANTS */

const SCHEMA: &str = "
    PRAGMA journal_mode = WAL;
    PRAGMA synchronous = FULL;
    CREATE TABLE IF NOT EXISTS docs (
        doc BLOB PRIMARY KEY,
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
        seq INTEGER NOT NULL
    );
    CREATE TABLE IF NOT EXISTS feed (
        seq INTEGER PRIMARY KEY AUTOINCREMENT,
        doc BLOB NOT NULL,
        item BLOB NOT NULL
    );
";

/* API STRUCTURES */

/// The tables.
pub struct Db {
    sql: Connection,
}

/* IMPLEMENTATIONS */

impl Db {
    /// The tables in `path`, created if missing.
    pub fn open(path: &Path) -> Result<Db> {
        let sql = Connection::open(path)?;
        sql.execute_batch(SCHEMA)?;
        Ok(Db { sql })
    }

    /// The head of `doc`, if it has one, and the feed sequence it was set
    /// at.
    pub fn head(&self, doc: DocID) -> Result<Option<(Hash, u64)>> {
        let row = self
            .sql
            .query_row(
                "SELECT head, seq FROM docs WHERE doc = ?1",
                params![doc.bytes().as_slice()],
                |row| Ok((row.get::<_, Vec<u8>>(0)?, row.get::<_, i64>(1)?)),
            )
            .optional()?;
        Ok(row.and_then(|(head, seq)| Some((hash(&head)?, seq as u64))))
    }

    /// The card of `doc`, if it has one, and the feed sequence it was set
    /// at.
    pub fn card(&self, doc: DocID) -> Result<Option<(Card, u64)>> {
        let row = self
            .sql
            .query_row(
                "SELECT card, seq FROM cards WHERE doc = ?1",
                params![doc.bytes().as_slice()],
                |row| Ok((row.get::<_, Vec<u8>>(0)?, row.get::<_, i64>(1)?)),
            )
            .optional()?;
        row.map(|(card, seq)| Ok((value(&card)?, seq as u64)))
            .transpose()
    }

    /// The versions of `doc`, oldest first, each with the feed sequence it
    /// was added at.
    pub fn mints(&self, doc: DocID) -> Result<Vec<(Mint, u64)>> {
        let mut rows = self
            .sql
            .prepare("SELECT mint, seq FROM mints WHERE doc = ?1 ORDER BY n")?;
        let rows = rows
            .query_map(params![doc.bytes().as_slice()], |row| {
                Ok((row.get::<_, Vec<u8>>(0)?, row.get::<_, i64>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter()
            .map(|(mint, seq)| Ok((value(&mint)?, seq as u64)))
            .collect()
    }

    /// Makes `head` the head of `doc`. Returns the feed sequence.
    pub fn set(&mut self, doc: DocID, head: Hash) -> Result<u64> {
        let step = self.sql.transaction()?;
        let seq = record(&step, doc, &Item::Head { doc, head })?;
        step.execute(
            "INSERT INTO docs (doc, head, seq) VALUES (?1, ?2, ?3)
             ON CONFLICT (doc) DO UPDATE SET head = ?2, seq = ?3",
            params![
                doc.bytes().as_slice(),
                head.bytes().as_slice(),
                seq
            ],
        )?;
        step.commit()?;
        Ok(seq as u64)
    }

    /// Makes `card` the card of `doc`. Returns the feed sequence.
    pub fn carded(&mut self, doc: DocID, card: Card) -> Result<u64> {
        let step = self.sql.transaction()?;
        let bytes = bytes(&card);
        let seq = record(&step, doc, &Item::Card { card, doc })?;
        step.execute(
            "INSERT INTO cards (doc, card, seq) VALUES (?1, ?2, ?3)
             ON CONFLICT (doc) DO UPDATE SET card = ?2, seq = ?3",
            params![doc.bytes().as_slice(), bytes, seq],
        )?;
        step.commit()?;
        Ok(seq as u64)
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
        let seq = record(&step, doc, &Item::Mints { mints, doc })?;
        step.execute(
            "INSERT INTO mints (doc, n, mint, seq) VALUES (?1, ?2, ?3, ?4)",
            params![doc.bytes().as_slice(), n, bytes, seq],
        )?;
        step.commit()?;
        Ok(seq as u64)
    }

    /// The state of the job under `ticket`, if there is one, and the
    /// session it was asked from.
    pub fn job(&self, ticket: &Hash) -> Result<Option<(JobState, DocID)>> {
        let row = self
            .sql
            .query_row(
                "SELECT state, session FROM jobs WHERE ticket = ?1",
                params![ticket.bytes().as_slice()],
                |row| {
                    Ok((
                        row.get::<_, Vec<u8>>(0)?,
                        row.get::<_, Vec<u8>>(1)?,
                    ))
                },
            )
            .optional()?;
        let Some((state, session)) = row else {
            return Ok(None);
        };
        let session = session
            .try_into()
            .map_err(|_| anyhow!("A job names no session."))?;
        Ok(Some((value(&state)?, DocID::new(session))))
    }

    /// Records the job under `ticket`, asked from session `session`, as
    /// `state`. Returns the feed sequence.
    pub fn work(
        &mut self,
        (ticket, session): (Hash, DocID),
        state: JobState,
    ) -> Result<u64> {
        let step = self.sql.transaction()?;
        let bytes = bytes(&state);
        let seq = record(&step, session, &Item::Job { state, ticket })?;
        step.execute(
            "INSERT INTO jobs (ticket, session, state, seq) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (ticket) DO UPDATE SET state = ?3, seq = ?4",
            params![
                ticket.bytes().as_slice(),
                session.bytes().as_slice(),
                bytes,
                seq
            ],
        )?;
        step.commit()?;
        Ok(seq as u64)
    }

    /// The jobs left running, with their sessions: none can still be, when
    /// the tables open.
    pub fn stranded(&self) -> Result<Vec<(Hash, DocID)>> {
        let running = bytes(&JobState::Running);
        let mut rows = self
            .sql
            .prepare("SELECT ticket, session FROM jobs WHERE state = ?1")?;
        let rows = rows
            .query_map(params![running], |row| {
                Ok((
                    row.get::<_, Vec<u8>>(0)?,
                    row.get::<_, Vec<u8>>(1)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows
            .into_iter()
            .filter_map(|(ticket, session)| {
                Some((
                    hash(&ticket)?,
                    DocID::new(session.try_into().ok()?),
                ))
            })
            .collect())
    }

    /// Deletes `doc`'s head; its card and versions stay. Returns the feed
    /// sequence.
    pub fn delete(&mut self, doc: DocID) -> Result<u64> {
        let step = self.sql.transaction()?;
        let seq = record(&step, doc, &Item::Deleted(doc))?;
        step.execute(
            "DELETE FROM docs WHERE doc = ?1",
            params![doc.bytes().as_slice()],
        )?;
        step.commit()?;
        Ok(seq as u64)
    }

    /// The changes after sequence `since`, oldest first, and the sequence
    /// to read from next. A change this build cannot read is logged and
    /// passed over, so it holds no device back.
    pub fn feed(&self, since: u64) -> Result<(Vec<Item>, u64)> {
        let mut rows = self.sql.prepare(
            "SELECT seq, item FROM feed WHERE seq > ?1 ORDER BY seq",
        )?;
        let rows = rows
            .query_map(params![since as i64], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, Vec<u8>>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let next = rows
            .last()
            .map_or(since, |(seq, _)| *seq as u64);
        let items = rows
            .iter()
            .filter_map(|(seq, item)| {
                value(item)
                    .inspect_err(|e| {
                        eprintln!("stepanova-server: feed row {seq}: {e:#}; passed over");
                    })
                    .ok()
            })
            .collect();
        Ok((items, next))
    }
}

/// Adds `item`, about `doc`, to the feed within `step`. Returns its
/// sequence.
fn record(step: &Transaction<'_>, doc: DocID, item: &Item) -> Result<i64> {
    step.execute(
        "INSERT INTO feed (doc, item) VALUES (?1, ?2)",
        params![doc.bytes().as_slice(), bytes(item)],
    )?;
    Ok(step.last_insert_rowid())
}

/// The bytes of `value`.
fn bytes(value: &impl Encode) -> Vec<u8> {
    let mut w = Writer::new();
    w.put(value);
    w.finish()
}

/// The value `bytes` hold.
fn value<T: Decode>(bytes: &[u8]) -> Result<T> {
    let mut r = Reader::new(bytes);
    let value = r.get()?;
    r.end()?;
    Ok(value)
}

/// The hash stored as `bytes`, if they hold one.
fn hash(bytes: &[u8]) -> Option<Hash> {
    Some(Hash::new(bytes.try_into().ok()?))
}
