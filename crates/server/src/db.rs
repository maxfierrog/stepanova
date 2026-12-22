//! # DB Module
//!
//! The server's tables, in SQLite with a write-ahead log and full syncs, so
//! a write is durable before it is acknowledged. Each document has one head,
//! one card, and its versions in order; each question asked, its job. Every
//! change to any of them is a row of the feed, numbered in the order the
//! server took it, which devices read from wherever they left off. A change
//! and its feed row are written as one step. Apart from them, the tokens
//! each tier cost are counted by day, unfed.

use std::path::Path;

use anyhow::Result;
use anyhow::anyhow;
use anyhow::bail;
use rusqlite::Connection;
use rusqlite::OptionalExtension;
use rusqlite::Transaction;
use rusqlite::params;
use stepanova_core::codec::Decode;
use stepanova_core::codec::Encode;
use stepanova_core::codec::Reader;
use stepanova_core::codec::Writer;
use stepanova_core::glyph::GlyphID;
use stepanova_core::hash::DeviceID;
use stepanova_core::hash::DocID;
use stepanova_core::hash::Hash;
use stepanova_core::meta::Card;
use stepanova_core::session::Tier;
use stepanova_core::version::Mint;
use stepanova_core::wire::Item;
use stepanova_core::wire::JobState;

use crate::search::CLOSE;
use crate::search::OPEN;

/* CONSTANTS */

/// The file holding the tables, in the library's folder.
pub const TABLES: &str = "server.db";
/// The layout of the tables, which `PRAGMA user_version` records: 1, jobs
/// counted in tries and no longer fed. A store without one is from before.
const LAYOUT: i64 = 1;
/// The step from the first layout to the next: jobs lose their feed
/// sequence and gain their tries, and the job rows of the feed go (an
/// item's first byte is its tag; 4 was a job's). It records the layout it
/// leads to, [`LAYOUT`] 1, in the same transaction, so that a crash never
/// leaves the step taken but not recorded, to be taken again.
const FIRST: &str = "
    BEGIN;
    ALTER TABLE jobs DROP COLUMN seq;
    ALTER TABLE jobs ADD COLUMN tries INTEGER NOT NULL DEFAULT 0;
    DELETE FROM feed WHERE substr(item, 1, 1) = x'04';
    PRAGMA user_version = 1;
    COMMIT;
";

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
        tries INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE IF NOT EXISTS usage (
        day INTEGER NOT NULL,
        tier INTEGER NOT NULL,
        tokens INTEGER NOT NULL,
        PRIMARY KEY (day, tier)
    );
    CREATE VIRTUAL TABLE IF NOT EXISTS words USING fts5(
        text,
        doc UNINDEXED,
        chain UNINDEXED,
        tokenize = 'unicode61 remove_diacritics 2'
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
        item BLOB NOT NULL
    );
    CREATE TABLE IF NOT EXISTS devices (
        device BLOB PRIMARY KEY,
        token BLOB NOT NULL
    );
    CREATE TABLE IF NOT EXISTS codes (
        secret BLOB NOT NULL,
        until INTEGER NOT NULL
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
        sql.execute_batch(SCHEMA)?;
        if layout == 0 && tables > 0 {
            sql.execute_batch(FIRST)?;
        }
        sql.pragma_update(None, "user_version", LAYOUT)?;
        Ok(Db { sql })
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

    /// Adds `tokens` to what tier `tier` cost on `day`, counted in days
    /// since 1970 (UTC).
    pub fn used(&mut self, day: u64, tier: Tier, tokens: u64) -> Result<()> {
        self.sql.execute(
            "INSERT INTO usage (day, tier, tokens) VALUES (?1, ?2, ?3)
             ON CONFLICT (day, tier) DO UPDATE SET tokens = tokens + ?3",
            params![day as i64, tier.byte() as i64, tokens as i64],
        )?;
        Ok(())
    }

    /// What each tier cost from day `since` on, in tokens, every tier
    /// listed.
    pub fn usage(&self, since: u64) -> Result<Vec<(Tier, u64)>> {
        Tier::ALL
            .into_iter()
            .map(|tier| {
                let tokens: i64 = self.sql.query_row(
                    "SELECT COALESCE(SUM(tokens), 0) FROM usage
                     WHERE day >= ?1 AND tier = ?2",
                    params![since as i64, tier.byte() as i64],
                    |row| row.get(0),
                )?;
                Ok((tier, tokens as u64))
            })
            .collect()
    }

    /// Records the job under `ticket`, asked from session `session`, as
    /// `state`.
    pub fn work(
        &mut self,
        ticket: Hash,
        session: DocID,
        state: JobState,
    ) -> Result<()> {
        self.sql.execute(
            "INSERT INTO jobs (ticket, session, state) VALUES (?1, ?2, ?3)
             ON CONFLICT (ticket) DO UPDATE SET state = ?3",
            params![
                ticket.bytes().as_slice(),
                session.bytes().as_slice(),
                bytes(&state),
            ],
        )?;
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
            params![
                key.as_slice(),
                session.bytes().as_slice(),
                bytes(&JobState::Running),
            ],
        )?;
        let tries: i64 = self.sql.query_row(
            "SELECT tries FROM jobs WHERE ticket = ?1",
            params![key.as_slice()],
            |row| row.get(0),
        )?;
        Ok(tries as u64)
    }

    /// Records that the index is made by the indexer's `version`,
    /// forgetting what it holds if it was made by another, so that every
    /// document is indexed again. Returns whether it was.
    pub fn scheme(&mut self, version: i64) -> Result<bool> {
        let kept: Option<i64> = self
            .sql
            .query_row("SELECT version FROM scheme", [], |row| row.get(0))
            .optional()?;
        if kept == Some(version) {
            return Ok(false);
        }
        let step = self.sql.transaction()?;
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
        let mut rows = self.sql.prepare(
            "SELECT docs.doc, docs.head FROM docs
             LEFT JOIN indexed ON docs.doc = indexed.doc
             WHERE indexed.head IS NULL OR indexed.head != docs.head",
        )?;
        let rows = rows
            .query_map([], |row| {
                Ok((
                    row.get::<_, Vec<u8>>(0)?,
                    row.get::<_, Vec<u8>>(1)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows
            .into_iter()
            .filter_map(|(doc, head)| {
                Some((DocID::new(doc.try_into().ok()?), hash(&head)?))
            })
            .collect())
    }

    /// Indexes head `head` of `doc` as saying `said`, each glyph's chain
    /// and text, in place of what the index held of it.
    pub fn index(
        &mut self,
        doc: DocID,
        head: Hash,
        said: &[(Vec<GlyphID>, String)],
    ) -> Result<()> {
        let key = doc.bytes();
        let step = self.sql.transaction()?;
        step.execute(
            "DELETE FROM words WHERE doc = ?1",
            params![key.as_slice()],
        )?;
        said.iter()
            .try_for_each(|(chain, text)| {
                step.execute(
                    "INSERT INTO words (text, doc, chain) VALUES (?1, ?2, ?3)",
                    params![text, key.as_slice(), chained(chain)],
                )
                .map(drop)
            })?;
        step.execute(
            "INSERT INTO indexed (doc, head) VALUES (?1, ?2)
             ON CONFLICT (doc) DO UPDATE SET head = ?2",
            params![key.as_slice(), head.bytes().as_slice()],
        )?;
        step.commit()?;
        Ok(())
    }

    /// The glyphs whose text matches `query`, best first, at most `limit`:
    /// each one's document and chain, and a snippet of its text with the
    /// matched words between [`OPEN`] and [`CLOSE`].
    pub fn search(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<(DocID, Vec<GlyphID>, String)>> {
        let mut rows = self.sql.prepare(
            "SELECT doc, chain, snippet(words, 0, ?2, ?3, '…', 16)
             FROM words WHERE words MATCH ?1 ORDER BY rank LIMIT ?4",
        )?;
        let (open, close) = (OPEN.to_string(), CLOSE.to_string());
        let rows = rows
            .query_map(params![query, open, close, limit as i64], |row| {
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
                let doc = DocID::new(doc.try_into().ok()?);
                Some((doc, unchained(&chain)?, snippet))
            })
            .collect())
    }

    /// Deletes `doc`'s head, and what the index holds of it; its card and
    /// versions stay. Returns the feed sequence.
    pub fn delete(&mut self, doc: DocID) -> Result<u64> {
        let step = self.sql.transaction()?;
        let seq = record(&step, doc, &Item::Deleted(doc))?;
        let key = doc.bytes();
        step.execute(
            "DELETE FROM words WHERE doc = ?1",
            params![key.as_slice()],
        )?;
        step.execute(
            "DELETE FROM indexed WHERE doc = ?1",
            params![key.as_slice()],
        )?;
        step.execute(
            "DELETE FROM docs WHERE doc = ?1",
            params![doc.bytes().as_slice()],
        )?;
        step.commit()?;
        Ok(seq as u64)
    }

    /// Offers to pair a device by the code whose secret is `secret`, until
    /// `until`, in seconds since 1970, and by no other.
    pub fn offer(&mut self, secret: Hash, until: u64) -> Result<()> {
        let work = self.sql.transaction()?;
        work.execute("DELETE FROM codes", [])?;
        work.execute(
            "INSERT INTO codes (secret, until) VALUES (?1, ?2)",
            params![secret.bytes().as_slice(), until as i64],
        )?;
        work.commit()?;
        Ok(())
    }

    /// The secret of the code that holds at `now`, if one does.
    pub fn offered(&self, now: u64) -> Result<Option<Hash>> {
        let secret = self
            .sql
            .query_row(
                "SELECT secret FROM codes WHERE until > ?1",
                params![now as i64],
                |row| row.get::<_, Vec<u8>>(0),
            )
            .optional()?;
        Ok(secret.and_then(|secret| hash(&secret)))
    }

    /// Answers `device` from now on, by the token whose hash is `token`,
    /// in place of any before, and spends the code offered.
    pub fn pair(&mut self, device: DeviceID, token: Hash) -> Result<()> {
        let work = self.sql.transaction()?;
        work.execute("DELETE FROM codes", [])?;
        work.execute(
            "INSERT OR REPLACE INTO devices (device, token) VALUES (?1, ?2)",
            params![
                device.bytes().as_slice(),
                token.bytes().as_slice()
            ],
        )?;
        work.commit()?;
        Ok(())
    }

    /// Every device paired with the server.
    pub fn devices(&self) -> Result<Vec<DeviceID>> {
        let mut rows = self
            .sql
            .prepare("SELECT device FROM devices ORDER BY device")?;
        let devices = rows
            .query_map([], |row| row.get::<_, Vec<u8>>(0))?
            .collect::<rusqlite::Result<Vec<Vec<u8>>>>()?;
        Ok(devices
            .into_iter()
            .filter_map(|bytes| Some(DeviceID::new(bytes.try_into().ok()?)))
            .collect())
    }

    /// Unpairs `device`: its token is refused from now on.
    pub fn revoke(&mut self, device: DeviceID) -> Result<()> {
        self.sql.execute(
            "DELETE FROM devices WHERE device = ?1",
            params![device.bytes().as_slice()],
        )?;
        Ok(())
    }

    /// Whether a device was given the token whose hash is `token`.
    pub fn paired(&self, token: Hash) -> Result<bool> {
        let found: i64 = self.sql.query_row(
            "SELECT count(*) FROM devices WHERE token = ?1",
            params![token.bytes().as_slice()],
            |row| row.get(0),
        )?;
        Ok(found > 0)
    }

    /// The changes after sequence `since`, oldest first, and the sequence
    /// to read from next. A change of a kind this build does not know is
    /// passed over, and one it cannot read is logged and passed over, so
    /// neither holds a device back.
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
                Item::read(item)
                    .inspect_err(|e| {
                        eprintln!(
                            "stepanova-server: feed row {seq}: {e:#}; \
                             passed over"
                        );
                    })
                    .ok()
                    .flatten()
            })
            .collect();
        Ok((items, next))
    }

    /// The last sequence the feed gave, whatever it holds still.
    pub fn tail(&self) -> Result<u64> {
        let tail = self
            .sql
            .query_row(
                "SELECT seq FROM sqlite_sequence WHERE name = 'feed'",
                [],
                |row| row.get::<_, i64>(0),
            )
            .optional()?;
        Ok(tail.unwrap_or_default() as u64)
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

/// `chain` as the index stores it: its count, then each id.
fn chained(chain: &[GlyphID]) -> Vec<u8> {
    let mut w = Writer::new();
    w.uint(chain.len() as u64);
    chain
        .iter()
        .for_each(|id| w.uint(id.0));
    w.finish()
}

/// The chain `bytes` hold, as [`chained`] writes it.
fn unchained(bytes: &[u8]) -> Option<Vec<GlyphID>> {
    let mut r = Reader::new(bytes);
    let count = r.count().ok()?;
    (0..count)
        .map(|_| r.uint().ok().map(GlyphID))
        .collect()
}

/// The hash stored as `bytes`, if they hold one.
fn hash(bytes: &[u8]) -> Option<Hash> {
    Some(Hash::new(bytes.try_into().ok()?))
}

#[cfg(test)]
mod test {
    use super::*;

    use std::env;
    use std::fs;
    use std::process;

    #[test]
    fn tables_from_before_layouts_are_laid_out_anew() {
        let dir = env::temp_dir().join(format!("layout-{}", process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("server.db");
        let old = Connection::open(&path).unwrap();
        old.execute_batch(
            "CREATE TABLE jobs (ticket BLOB PRIMARY KEY, session BLOB NOT NULL,
                 state BLOB NOT NULL, seq INTEGER NOT NULL);
             CREATE TABLE feed (seq INTEGER PRIMARY KEY AUTOINCREMENT,
                 doc BLOB NOT NULL, item BLOB NOT NULL);
             INSERT INTO jobs VALUES (x'01', x'02', x'00', 1);
             INSERT INTO feed (doc, item) VALUES (x'02', x'0400');
             INSERT INTO feed (doc, item) VALUES (x'02', x'0100');",
        )
        .unwrap();
        drop(old);
        let db = Db::open(&path).unwrap();
        let count = |sql: &str| -> i64 {
            db.sql
                .query_row(sql, [], |row| row.get(0))
                .unwrap()
        };
        assert_eq!(
            count("SELECT tries FROM jobs"),
            0,
            "tries counted"
        );
        assert_eq!(
            count("SELECT count(*) FROM feed"),
            1,
            "the job row gone"
        );
        assert_eq!(count("PRAGMA user_version"), LAYOUT);
        drop(db);
        assert!(
            Db::open(&path).is_ok(),
            "and opens again as it is"
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_head_is_stale_until_indexed() {
        let dir = env::temp_dir().join(format!("stale-{}", process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mut db = Db::open(&dir.join("server.db")).unwrap();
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
        let found = db.search("\"word\"*", 5).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, &found[0].1),
            (doc, &vec![GlyphID(1)])
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn usage_adds_up_by_tier_from_a_day_on() {
        let dir = env::temp_dir().join(format!("usage-{}", process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mut db = Db::open(&dir.join("server.db")).unwrap();
        db.used(10, Tier::Fast, 100)
            .unwrap();
        db.used(12, Tier::Fast, 20)
            .unwrap();
        db.used(12, Tier::Fast, 3).unwrap();
        db.used(12, Tier::Strongest, 7)
            .unwrap();
        let since = |day| db.usage(day).unwrap();
        assert_eq!(
            since(11),
            [
                (Tier::Fast, 23),
                (Tier::Balanced, 0),
                (Tier::Strongest, 7)
            ]
        );
        assert_eq!(
            since(0)[0],
            (Tier::Fast, 123),
            "the earlier day too"
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
