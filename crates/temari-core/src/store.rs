//! Per-user SQLite records and the per-Workspace Run lock (ADR 0005).

use std::fs::{self, File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OptionalExtension, params};

use crate::identity::{FileId, Stamp};
use crate::structure::{Destination, Structure, Subdivision, place, split_place};

/// The state directory: `$TEMARI_STATE_DIR`, else `$XDG_STATE_HOME/temari` on
/// Linux or `~/Library/Application Support/temari` on macOS.
pub fn state_dir() -> Result<PathBuf> {
    if let Some(p) = std::env::var_os("TEMARI_STATE_DIR") {
        return Ok(PathBuf::from(p));
    }
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .context("HOME is not set")?;
    if cfg!(target_os = "macos") {
        return Ok(home.join("Library/Application Support/temari"));
    }
    Ok(std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(".local/state"))
        .join("temari"))
}

pub struct Store {
    conn: Connection,
    dir: PathBuf,
}

#[derive(Clone, Debug)]
pub struct WorkspaceRecord {
    pub id: i64,
    pub path: PathBuf,
    pub id_on_disk: FileId,
    /// The identifier of the file system holding the Workspace, if it has one
    /// (see [`crate::identity::volume_of`]).
    pub volume: Option<u64>,
    pub library: String,
    pub handed_over_at: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveState {
    /// Approved and not started yet; a Stopped Run keeps these to continue.
    Planned,
    Intended,
    Done,
    Skipped,
    Undone,
}

impl MoveState {
    fn as_str(self) -> &'static str {
        match self {
            MoveState::Planned => "planned",
            MoveState::Intended => "intended",
            MoveState::Done => "done",
            MoveState::Skipped => "skipped",
            MoveState::Undone => "undone",
        }
    }
    fn parse(s: &str) -> Result<Self> {
        Ok(match s {
            "planned" => MoveState::Planned,
            "intended" => MoveState::Intended,
            "done" => MoveState::Done,
            "skipped" => MoveState::Skipped,
            "undone" => MoveState::Undone,
            other => bail!("unknown move state {other:?}"),
        })
    }
}

#[derive(Clone, Debug)]
pub struct MoveRecord {
    pub id: i64,
    pub run_id: i64,
    pub file: FileId,
    pub stamp: Stamp,
    /// Paths relative to the Workspace.
    pub src: String,
    pub dst: String,
    pub destination: String,
    pub state: MoveState,
    pub reason: Option<String>,
    pub fingerprint: Option<[u8; 32]>,
}

#[derive(Clone, Debug)]
pub struct RunRecord {
    pub id: i64,
    pub started_at: i64,
    pub state: String,
}

/// An open Question about an Item.
#[derive(Clone, Debug)]
pub struct QuestionRecord {
    pub id: i64,
    pub file: FileId,
    /// The Item's name directly under the Workspace when last seen.
    pub name: String,
    pub opened_at: i64,
    /// What the latest Run that judged the Item leaned toward, if anything.
    pub suggestion: Option<Suggestion>,
}

/// The judgement a Run made about a Held Item, kept with its Question as a
/// starting answer for the user. Nothing is moved on a Suggestion alone
/// (ADR 0012).
#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion {
    /// The Destination chosen.
    pub destination: String,
    /// Confidence of the choice.
    pub confidence: f64,
    /// Probability that the name (and the excerpt, if any) settles a single
    /// Destination.
    pub scope: f64,
    /// The judgement was made with an excerpt of the contents.
    pub by_content: bool,
}

/// The answer a user gave to a Question.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Moved to an existing Destination.
    Move,
    /// Never organize the Item (an Exclusion).
    Exclude,
    /// Moved to a Destination added for it.
    NewDestination,
}

impl Answer {
    fn as_str(self) -> &'static str {
        match self {
            Answer::Move => "move",
            Answer::Exclude => "exclude",
            Answer::NewDestination => "new_destination",
        }
    }
}

/// An open Question about a Destination in Structure Drift.
#[derive(Clone, Debug)]
pub struct DriftQuestionRecord {
    pub id: i64,
    pub destination: String,
    pub opened_at: i64,
}

/// The recorded permission for Automatic Organization of a Workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AutomaticRecord {
    pub granted: bool,
    /// Why the permission was withdrawn, if it was.
    pub reason: Option<String>,
    /// The permission may be granted again only after a manual Run with a
    /// higher id has finished.
    pub manual_run_after: Option<i64>,
}

/// The answer a user gave to a Question about Structure Drift.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriftAnswer {
    /// The folder's new name became the Destination's name.
    Adopt,
    /// A folder with the Destination's name was made again.
    Recreate,
    /// The Destination was removed from the Structure.
    Remove,
}

impl DriftAnswer {
    fn as_str(self) -> &'static str {
        match self {
            DriftAnswer::Adopt => "adopt",
            DriftAnswer::Recreate => "recreate",
            DriftAnswer::Remove => "remove",
        }
    }
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS workspaces (
  id INTEGER PRIMARY KEY,
  path TEXT NOT NULL,
  dev INTEGER NOT NULL,
  ino INTEGER NOT NULL,
  library TEXT NOT NULL,
  handed_over_at INTEGER NOT NULL,
  UNIQUE (dev, ino)
);
CREATE TABLE IF NOT EXISTS baseline (
  workspace_id INTEGER NOT NULL REFERENCES workspaces(id),
  dev INTEGER NOT NULL,
  ino INTEGER NOT NULL,
  kind TEXT NOT NULL CHECK (kind IN ('folder', 'file')),
  PRIMARY KEY (workspace_id, dev, ino)
);
CREATE TABLE IF NOT EXISTS sightings (
  workspace_id INTEGER NOT NULL REFERENCES workspaces(id),
  dev INTEGER NOT NULL,
  ino INTEGER NOT NULL,
  first_seen INTEGER NOT NULL,
  PRIMARY KEY (workspace_id, dev, ino)
);
CREATE TABLE IF NOT EXISTS destinations (
  workspace_id INTEGER NOT NULL REFERENCES workspaces(id),
  position INTEGER NOT NULL,
  name TEXT NOT NULL,
  description TEXT NOT NULL,
  PRIMARY KEY (workspace_id, name)
);
CREATE TABLE IF NOT EXISTS subdivisions (
  workspace_id INTEGER NOT NULL REFERENCES workspaces(id),
  destination TEXT NOT NULL,
  position INTEGER NOT NULL,
  name TEXT NOT NULL,
  description TEXT NOT NULL,
  PRIMARY KEY (workspace_id, destination, name)
);
CREATE TABLE IF NOT EXISTS exclusions (
  workspace_id INTEGER NOT NULL REFERENCES workspaces(id),
  dev INTEGER NOT NULL,
  ino INTEGER NOT NULL,
  PRIMARY KEY (workspace_id, dev, ino)
);
CREATE TABLE IF NOT EXISTS runs (
  id INTEGER PRIMARY KEY,
  workspace_id INTEGER NOT NULL REFERENCES workspaces(id),
  kind TEXT NOT NULL,
  started_at INTEGER NOT NULL,
  finished_at INTEGER,
  state TEXT NOT NULL CHECK (state IN ('running', 'finished', 'stopped'))
);
CREATE TABLE IF NOT EXISTS run_dirs (
  run_id INTEGER NOT NULL REFERENCES runs(id),
  path TEXT NOT NULL,
  PRIMARY KEY (run_id, path)
);
CREATE TABLE IF NOT EXISTS moves (
  id INTEGER PRIMARY KEY,
  run_id INTEGER NOT NULL REFERENCES runs(id),
  dev INTEGER NOT NULL,
  ino INTEGER NOT NULL,
  size INTEGER NOT NULL,
  mtime_ns INTEGER NOT NULL,
  src TEXT NOT NULL,
  dst TEXT NOT NULL,
  destination TEXT NOT NULL,
  state TEXT NOT NULL,
  reason TEXT,
  fingerprint BLOB
);
CREATE INDEX IF NOT EXISTS moves_by_src ON moves(src);
CREATE TABLE IF NOT EXISTS questions (
  id INTEGER PRIMARY KEY,
  workspace_id INTEGER NOT NULL REFERENCES workspaces(id),
  dev INTEGER NOT NULL,
  ino INTEGER NOT NULL,
  name TEXT NOT NULL,
  opened_at INTEGER NOT NULL,
  state TEXT NOT NULL CHECK (state IN ('open', 'answered', 'closed')),
  answer TEXT CHECK (answer IN ('move', 'exclude', 'new_destination')),
  destination TEXT,
  run_id INTEGER REFERENCES runs(id),
  settled_at INTEGER,
  reason TEXT
);
CREATE UNIQUE INDEX IF NOT EXISTS one_open_question_per_item
  ON questions(workspace_id, dev, ino) WHERE state = 'open';
CREATE TABLE IF NOT EXISTS destination_folders (
  workspace_id INTEGER NOT NULL REFERENCES workspaces(id),
  name TEXT NOT NULL,
  dev INTEGER,
  ino INTEGER,
  PRIMARY KEY (workspace_id, name)
);
CREATE TABLE IF NOT EXISTS drift_questions (
  id INTEGER PRIMARY KEY,
  workspace_id INTEGER NOT NULL REFERENCES workspaces(id),
  destination TEXT NOT NULL,
  opened_at INTEGER NOT NULL,
  state TEXT NOT NULL CHECK (state IN ('open', 'answered', 'closed')),
  answer TEXT CHECK (answer IN ('adopt', 'recreate', 'remove')),
  new_name TEXT,
  settled_at INTEGER,
  reason TEXT
);
CREATE UNIQUE INDEX IF NOT EXISTS one_open_question_per_destination
  ON drift_questions(workspace_id, destination) WHERE state = 'open';
CREATE TABLE IF NOT EXISTS content_reading (
  workspace_id INTEGER PRIMARY KEY REFERENCES workspaces(id),
  enabled_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS automatic_organization (
  workspace_id INTEGER PRIMARY KEY REFERENCES workspaces(id),
  granted INTEGER NOT NULL CHECK (granted IN (0, 1)),
  reason TEXT,
  manual_run_after INTEGER,
  changed_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS reconnections (
  id INTEGER PRIMARY KEY,
  workspace_id INTEGER NOT NULL REFERENCES workspaces(id),
  at INTEGER NOT NULL,
  from_path TEXT NOT NULL,
  to_path TEXT NOT NULL,
  last_run_id INTEGER NOT NULL
);
";

/// Records rebuilt for a Workspace's new identity when it is reconnected
/// (ADR 0008).
pub struct RebuiltRecords<'a> {
    /// The handover baseline: folders now directly under the Workspace.
    pub folders: &'a [FileId],
    /// Exclusions carried over by name.
    pub exclusions: &'a [FileId],
    /// Each remembered Destination folder, found by name in the new Library.
    pub destination_folders: &'a [(String, Option<FileId>)],
}

impl Store {
    pub fn open_default() -> Result<Self> {
        Self::open(&state_dir()?)
    }

    pub fn open(dir: &Path) -> Result<Self> {
        fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        let conn = Connection::open(dir.join("temari.db"))?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA synchronous = FULL; PRAGMA foreign_keys = ON;",
        )?;
        conn.execute_batch(SCHEMA)?;
        let has_volume = conn
            .prepare("SELECT 1 FROM pragma_table_info('workspaces') WHERE name = 'volume'")?
            .exists([])?;
        if !has_volume {
            conn.execute_batch("ALTER TABLE workspaces ADD COLUMN volume INTEGER")?;
        }
        let has_suggestion = conn
            .prepare("SELECT 1 FROM pragma_table_info('questions') WHERE name = 'suggestion'")?
            .exists([])?;
        if !has_suggestion {
            conn.execute_batch(
                "ALTER TABLE questions ADD COLUMN suggestion TEXT;
                 ALTER TABLE questions ADD COLUMN suggestion_confidence REAL;
                 ALTER TABLE questions ADD COLUMN suggestion_scope REAL;
                 ALTER TABLE questions ADD COLUMN suggestion_by_content INTEGER;",
            )?;
        }
        Ok(Self {
            conn,
            dir: dir.to_path_buf(),
        })
    }

    /// Takes the Run lock for a Workspace. The lock is released when the
    /// returned guard is dropped or the process exits.
    pub fn lock(&self, ws: &WorkspaceRecord) -> Result<RunLock> {
        match self.try_lock(ws)? {
            Some(lock) => Ok(lock),
            None => bail!("another Run is active for {}", ws.path.display()),
        }
    }

    /// Takes the Run lock for a Workspace, or returns `None` if another Run
    /// holds it.
    pub fn try_lock(&self, ws: &WorkspaceRecord) -> Result<Option<RunLock>> {
        let path = self.dir.join(format!("workspace-{}.lock", ws.id));
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(RunLock { _file: file })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(e)) => Err(e.into()),
        }
    }

    // ----- Workspaces -----

    pub fn add_workspace(
        &mut self,
        path: &Path,
        id: FileId,
        volume: Option<u64>,
        library: &str,
        now: i64,
    ) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO workspaces (path, dev, ino, volume, library, handed_over_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                path.to_string_lossy(),
                id.dev as i64,
                id.ino as i64,
                volume.map(|v| v as i64),
                library,
                now
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn workspace_by_id(&self, id: FileId) -> Result<Option<WorkspaceRecord>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, path, dev, ino, library, handed_over_at, volume FROM workspaces WHERE dev = ?1 AND ino = ?2",
                params![id.dev as i64, id.ino as i64],
                ws_row,
            )
            .optional()?)
    }

    /// Workspaces recorded on the file system `volume` whose folder has the
    /// inode number `ino`, whatever device number was recorded.
    pub fn workspaces_on_volume(&self, volume: u64, ino: u64) -> Result<Vec<WorkspaceRecord>> {
        let mut st = self.conn.prepare(
            "SELECT id, path, dev, ino, library, handed_over_at, volume FROM workspaces
             WHERE volume = ?1 AND ino = ?2 ORDER BY id",
        )?;
        let rows = st
            .query_map(params![volume as i64, ino as i64], ws_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Records the identifier of the file system holding the Workspace.
    pub fn set_workspace_volume(&self, ws: i64, volume: u64) -> Result<()> {
        self.conn.execute(
            "UPDATE workspaces SET volume = ?2 WHERE id = ?1",
            params![ws, volume as i64],
        )?;
        Ok(())
    }

    /// Replaces the device number `old` with `new` in every identity recorded
    /// for the Workspace, in one transaction. Identities on other devices,
    /// such as a file system mounted inside the Workspace, are left as they are.
    pub fn renumber_device(&self, ws: i64, old: u64, new: u64) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        let p = params![ws, old as i64, new as i64];
        tx.execute(
            "UPDATE workspaces SET dev = ?3 WHERE id = ?1 AND dev = ?2",
            p,
        )?;
        for table in [
            "baseline",
            "sightings",
            "exclusions",
            "questions",
            "destination_folders",
        ] {
            tx.execute(
                &format!("UPDATE {table} SET dev = ?3 WHERE workspace_id = ?1 AND dev = ?2"),
                p,
            )?;
        }
        tx.execute(
            "UPDATE moves SET dev = ?3
             WHERE dev = ?2 AND run_id IN (SELECT id FROM runs WHERE workspace_id = ?1)",
            p,
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Every Workspace, in the order they were handed over.
    pub fn workspaces(&self) -> Result<Vec<WorkspaceRecord>> {
        let mut st = self.conn.prepare(
            "SELECT id, path, dev, ino, library, handed_over_at, volume FROM workspaces ORDER BY id",
        )?;
        let rows = st
            .query_map([], ws_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Every Workspace recorded at `path`, in the order they were handed over.
    /// A path has more than one when a Workspace moved away without being
    /// opened and another folder was handed over at its old path.
    pub fn workspaces_by_path(&self, path: &Path) -> Result<Vec<WorkspaceRecord>> {
        let mut st = self.conn.prepare(
            "SELECT id, path, dev, ino, library, handed_over_at, volume FROM workspaces WHERE path = ?1 ORDER BY id",
        )?;
        let rows = st
            .query_map(params![path.to_string_lossy()], ws_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Records the Workspace's current path after it was moved or renamed.
    pub fn update_workspace_path(&self, ws: i64, path: &Path) -> Result<()> {
        self.conn.execute(
            "UPDATE workspaces SET path = ?1 WHERE id = ?2",
            params![path.to_string_lossy(), ws],
        )?;
        Ok(())
    }

    /// Allows or forbids Content Reading in a Workspace (ADR 0010). Returns
    /// whether the setting changed.
    pub fn set_content_reading(&self, ws: i64, enabled: bool, now: i64) -> Result<bool> {
        let n = if enabled {
            self.conn.execute(
                "INSERT OR IGNORE INTO content_reading (workspace_id, enabled_at) VALUES (?1, ?2)",
                params![ws, now],
            )?
        } else {
            self.conn.execute(
                "DELETE FROM content_reading WHERE workspace_id = ?1",
                params![ws],
            )?
        };
        Ok(n > 0)
    }

    /// Whether the user allowed Content Reading in a Workspace.
    pub fn content_reading(&self, ws: i64) -> Result<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM content_reading WHERE workspace_id = ?1)",
            params![ws],
            |r| r.get(0),
        )?)
    }

    /// Every Exclusion of a Workspace.
    pub fn exclusions(&self, ws: i64) -> Result<Vec<FileId>> {
        let mut st = self
            .conn
            .prepare("SELECT dev, ino FROM exclusions WHERE workspace_id = ?1")?;
        let rows = st
            .query_map(params![ws], file_id_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// The highest Run id recorded before the Workspace was last reconnected,
    /// or `None` if it never was. Runs up to it refer to the old identity.
    pub fn reconnected_after_run(&self, ws: i64) -> Result<Option<i64>> {
        Ok(self.conn.query_row(
            "SELECT MAX(last_run_id) FROM reconnections WHERE workspace_id = ?1",
            params![ws],
            |r| r.get(0),
        )?)
    }

    /// Rebinds a Workspace's records to a folder whose identity changed, in one
    /// transaction (ADR 0008). Records of the old identity that could match
    /// unrelated Items are replaced: the handover baseline, the Exclusions,
    /// and the remembered Destination folders by `rebuilt`, and the sightings
    /// by nothing. A Destination folder given as `None` keeps a lost identity.
    /// Open Questions, including those about Structure Drift, are closed, moves
    /// still `planned` are skipped so no Stopped Run can be continued, and
    /// moves still `intended` are settled as `done` so their fingerprints keep
    /// protecting Items that may have been moved.
    pub fn reconnect(
        &mut self,
        ws: &WorkspaceRecord,
        path: &Path,
        id: FileId,
        rebuilt: &RebuiltRecords<'_>,
        now: i64,
    ) -> Result<()> {
        let RebuiltRecords {
            folders,
            exclusions,
            destination_folders,
        } = *rebuilt;
        let tx = self.conn.transaction()?;
        let last_run: i64 = tx.query_row(
            "SELECT COALESCE(MAX(id), 0) FROM runs WHERE workspace_id = ?1",
            params![ws.id],
            |r| r.get(0),
        )?;
        tx.execute(
            "UPDATE moves SET state = 'done', reason = 'not confirmed; the Workspace was reconnected'
             WHERE state = 'intended' AND run_id IN (SELECT id FROM runs WHERE workspace_id = ?1)",
            params![ws.id],
        )?;
        tx.execute(
            "UPDATE moves SET state = 'skipped', reason = 'the Workspace was reconnected before this move'
             WHERE state = 'planned' AND run_id IN (SELECT id FROM runs WHERE workspace_id = ?1)",
            params![ws.id],
        )?;
        tx.execute(
            "UPDATE runs SET state = 'stopped', finished_at = ?2 WHERE workspace_id = ?1 AND state = 'running'",
            params![ws.id, now],
        )?;
        tx.execute(
            "UPDATE questions SET state = 'closed', settled_at = ?2, reason = 'the Workspace was reconnected'
             WHERE workspace_id = ?1 AND state = 'open'",
            params![ws.id, now],
        )?;
        tx.execute(
            "DELETE FROM baseline WHERE workspace_id = ?1",
            params![ws.id],
        )?;
        tx.execute(
            "DELETE FROM sightings WHERE workspace_id = ?1",
            params![ws.id],
        )?;
        tx.execute(
            "DELETE FROM exclusions WHERE workspace_id = ?1",
            params![ws.id],
        )?;
        tx.execute(
            "UPDATE drift_questions SET state = 'closed', settled_at = ?2, reason = 'the Workspace was reconnected'
             WHERE workspace_id = ?1 AND state = 'open'",
            params![ws.id, now],
        )?;
        for (name, id) in destination_folders {
            tx.execute(
                "UPDATE destination_folders SET dev = ?3, ino = ?4 WHERE workspace_id = ?1 AND name = ?2",
                params![
                    ws.id,
                    name,
                    id.map(|i| i.dev as i64),
                    id.map(|i| i.ino as i64)
                ],
            )?;
        }
        for f in folders {
            tx.execute(
                "INSERT OR IGNORE INTO baseline (workspace_id, dev, ino, kind) VALUES (?1, ?2, ?3, 'folder')",
                params![ws.id, f.dev as i64, f.ino as i64],
            )?;
        }
        for f in exclusions {
            tx.execute(
                "INSERT OR IGNORE INTO exclusions (workspace_id, dev, ino) VALUES (?1, ?2, ?3)",
                params![ws.id, f.dev as i64, f.ino as i64],
            )?;
        }
        tx.execute(
            // The volume is recorded again when the Workspace is next opened.
            "UPDATE workspaces SET path = ?2, dev = ?3, ino = ?4, volume = NULL WHERE id = ?1",
            params![ws.id, path.to_string_lossy(), id.dev as i64, id.ino as i64],
        )?;
        tx.execute(
            "INSERT INTO reconnections (workspace_id, at, from_path, to_path, last_run_id)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                ws.id,
                now,
                ws.path.to_string_lossy(),
                path.to_string_lossy(),
                last_run
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn add_baseline(&mut self, ws: i64, entries: &[(FileId, bool)]) -> Result<()> {
        let tx = self.conn.transaction()?;
        for (id, is_dir) in entries {
            tx.execute(
                "INSERT OR IGNORE INTO baseline (workspace_id, dev, ino, kind) VALUES (?1, ?2, ?3, ?4)",
                params![ws, id.dev as i64, id.ino as i64, if *is_dir { "folder" } else { "file" }],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// `Some(true)` for a Pre-existing Folder, `Some(false)` for a file that was
    /// loose at handover, `None` if the Item appeared later.
    pub fn baseline_kind(&self, ws: i64, id: FileId) -> Result<Option<bool>> {
        Ok(self
            .conn
            .query_row(
                "SELECT kind FROM baseline WHERE workspace_id = ?1 AND dev = ?2 AND ino = ?3",
                params![ws, id.dev as i64, id.ino as i64],
                |r| r.get::<_, String>(0),
            )
            .optional()?
            .map(|k| k == "folder"))
    }

    /// Returns when the Item was first seen, recording `now` if it is new.
    pub fn first_seen(&self, ws: i64, id: FileId, now: i64) -> Result<i64> {
        self.conn.execute(
            "INSERT OR IGNORE INTO sightings (workspace_id, dev, ino, first_seen) VALUES (?1, ?2, ?3, ?4)",
            params![ws, id.dev as i64, id.ino as i64, now],
        )?;
        Ok(self.conn.query_row(
            "SELECT first_seen FROM sightings WHERE workspace_id = ?1 AND dev = ?2 AND ino = ?3",
            params![ws, id.dev as i64, id.ino as i64],
            |r| r.get(0),
        )?)
    }

    // ----- Exclusions -----

    /// Records an Exclusion. Returns `false` if the Item was already excluded.
    pub fn add_exclusion(&self, ws: i64, id: FileId) -> Result<bool> {
        let n = self.conn.execute(
            "INSERT OR IGNORE INTO exclusions (workspace_id, dev, ino) VALUES (?1, ?2, ?3)",
            params![ws, id.dev as i64, id.ino as i64],
        )?;
        Ok(n > 0)
    }

    /// Removes an Exclusion. Returns `false` if the Item was not excluded.
    pub fn remove_exclusion(&self, ws: i64, id: FileId) -> Result<bool> {
        let n = self.conn.execute(
            "DELETE FROM exclusions WHERE workspace_id = ?1 AND dev = ?2 AND ino = ?3",
            params![ws, id.dev as i64, id.ino as i64],
        )?;
        Ok(n > 0)
    }

    pub fn is_excluded(&self, ws: i64, id: FileId) -> Result<bool> {
        Ok(self
            .conn
            .query_row(
                "SELECT 1 FROM exclusions WHERE workspace_id = ?1 AND dev = ?2 AND ino = ?3",
                params![ws, id.dev as i64, id.ino as i64],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    // ----- Structure -----

    pub fn set_structure(&mut self, ws: i64, s: &Structure) -> Result<()> {
        s.validate()?;
        let tx = self.conn.transaction()?;
        replace_structure_in(&tx, ws, s)?;
        tx.commit()?;
        Ok(())
    }

    /// Replaces the Subdivisions of one Destination (ADR 0011). The Structure
    /// is left as it was if the result is invalid.
    pub fn set_subdivisions(
        &mut self,
        ws: i64,
        destination: &str,
        subdivisions: Vec<Subdivision>,
    ) -> Result<()> {
        let tx = self.conn.transaction()?;
        let mut s = structure_in(&tx, ws)?;
        let Some(d) = s.destinations.iter_mut().find(|d| d.name == destination) else {
            bail!("there is no Destination named {destination:?}");
        };
        d.subdivisions = subdivisions;
        s.validate()?;
        replace_structure_in(&tx, ws, &s)?;
        tx.commit()?;
        Ok(())
    }

    /// Adds a Destination to the end of an accepted Structure. Nothing else
    /// changes, and the Structure is left as it was if the result is invalid.
    pub fn add_destination(&mut self, ws: i64, d: Destination) -> Result<()> {
        let tx = self.conn.transaction()?;
        let mut s = structure_in(&tx, ws)?;
        if s.destinations.is_empty() {
            bail!("this Workspace has no accepted Structure yet");
        }
        s.destinations.push(d);
        s.validate()?;
        let d = s.destinations.last().expect("just pushed");
        tx.execute(
            "INSERT INTO destinations (workspace_id, position, name, description)
             VALUES (?1, (SELECT COALESCE(MAX(position), -1) + 1 FROM destinations WHERE workspace_id = ?1), ?2, ?3)",
            params![ws, d.name, d.description],
        )?;
        insert_subdivisions_in(&tx, ws, d)?;
        tx.commit()?;
        Ok(())
    }

    pub fn structure(&self, ws: i64) -> Result<Structure> {
        structure_in(&self.conn, ws)
    }

    /// Renames a Destination, or a Subdivision when `old` is a place
    /// ("Destination/Subdivision"), and rewrites the records of moves into it
    /// and of folders made for it, so Undo finds Items under the new name.
    /// The Structure is left as it was if the new name is invalid.
    pub fn rename_destination(&mut self, ws: i64, old: &str, new: &str) -> Result<()> {
        let tx = self.conn.transaction()?;
        let mut s = structure_in(&tx, ws)?;
        let (dest, sub) = split_place(old);
        let Some(d) = s.destinations.iter_mut().find(|d| d.name == dest) else {
            bail!("there is no Destination named {dest:?}");
        };
        let new_place = match sub {
            None => {
                d.name = new.to_string();
                new.to_string()
            }
            Some(sub) => {
                let Some(x) = d.subdivisions.iter_mut().find(|x| x.name == sub) else {
                    bail!("there is no Subdivision named {sub:?} in {dest:?}");
                };
                x.name = new.to_string();
                place(dest, new)
            }
        };
        s.validate()?;
        match sub {
            None => {
                tx.execute(
                    "UPDATE destinations SET name = ?3 WHERE workspace_id = ?1 AND name = ?2",
                    params![ws, old, new],
                )?;
                tx.execute(
                    "UPDATE subdivisions SET destination = ?3 WHERE workspace_id = ?1 AND destination = ?2",
                    params![ws, old, new],
                )?;
            }
            Some(sub) => {
                tx.execute(
                    "UPDATE subdivisions SET name = ?4
                     WHERE workspace_id = ?1 AND destination = ?2 AND name = ?3",
                    params![ws, dest, sub, new],
                )?;
            }
        }
        let what = if sub.is_some() {
            "Subdivision"
        } else {
            "Destination"
        };
        withdraw_automatic_in(
            &tx,
            ws,
            &format!("{what} {old:?} was renamed to {new_place:?}"),
            true,
        )?;
        rewrite_place_in(&tx, ws, old, &new_place)?;
        tx.commit()?;
        Ok(())
    }

    /// Removes a Destination, with its Subdivisions, or a single Subdivision
    /// when `name` is a place, from the Structure and forgets their folders.
    /// The folders and the Items in them are left on disk.
    pub fn remove_destination(&mut self, ws: i64, name: &str) -> Result<()> {
        let tx = self.conn.transaction()?;
        let n = match split_place(name) {
            (dest, None) => {
                tx.execute(
                    "DELETE FROM subdivisions WHERE workspace_id = ?1 AND destination = ?2",
                    params![ws, dest],
                )?;
                tx.execute(
                    "DELETE FROM destinations WHERE workspace_id = ?1 AND name = ?2",
                    params![ws, dest],
                )?
            }
            (dest, Some(sub)) => tx.execute(
                "DELETE FROM subdivisions WHERE workspace_id = ?1 AND destination = ?2 AND name = ?3",
                params![ws, dest, sub],
            )?,
        };
        if n == 0 {
            bail!("there is no Destination or Subdivision named {name:?}");
        }
        withdraw_automatic_in(&tx, ws, &format!("{name:?} was removed"), true)?;
        // A Suggestion names a Destination, never a Subdivision.
        tx.execute(
            "UPDATE questions SET suggestion = NULL, suggestion_confidence = NULL,
               suggestion_scope = NULL, suggestion_by_content = NULL
             WHERE workspace_id = ?1 AND state = 'open' AND suggestion = ?2",
            params![ws, name],
        )?;
        tx.execute(
            &format!(
                "DELETE FROM destination_folders WHERE workspace_id = ?1 AND {}",
                within("name")
            ),
            params![ws, name],
        )?;
        tx.commit()?;
        Ok(())
    }

    // ----- Destination folders -----

    /// Remembers the identity of the folder that holds a Destination.
    pub fn record_destination_folder(&self, ws: i64, name: &str, id: FileId) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO destination_folders (workspace_id, name, dev, ino) VALUES (?1, ?2, ?3, ?4)",
            params![ws, name, id.dev as i64, id.ino as i64],
        )?;
        Ok(())
    }

    pub fn forget_destination_folder(&self, ws: i64, name: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM destination_folders WHERE workspace_id = ?1 AND name = ?2",
            params![ws, name],
        )?;
        Ok(())
    }

    /// The folder Temari remembers for a Destination: `None` if it remembers
    /// none, `Some(None)` if its identity was lost when the Workspace was
    /// reconnected without a folder under the Destination's name (ADR 0008).
    pub fn destination_folder(&self, ws: i64, name: &str) -> Result<Option<Option<FileId>>> {
        Ok(self
            .conn
            .query_row(
                "SELECT dev, ino FROM destination_folders WHERE workspace_id = ?1 AND name = ?2",
                params![ws, name],
                maybe_file_id_row,
            )
            .optional()?)
    }

    /// Every remembered Destination folder, by Destination name. `None` is an
    /// identity lost when the Workspace was reconnected.
    pub fn destination_folders(&self, ws: i64) -> Result<Vec<(String, Option<FileId>)>> {
        let mut st = self.conn.prepare(
            "SELECT name, dev, ino FROM destination_folders WHERE workspace_id = ?1 ORDER BY name",
        )?;
        let rows = st
            .query_map(params![ws], |r| {
                let dev: Option<i64> = r.get(1)?;
                let ino: Option<i64> = r.get(2)?;
                Ok((
                    r.get(0)?,
                    dev.zip(ino).map(|(dev, ino)| FileId {
                        dev: dev as u64,
                        ino: ino as u64,
                    }),
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// The Destination whose remembered folder has this identity, if any.
    pub fn destination_of_folder(&self, ws: i64, id: FileId) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT name FROM destination_folders WHERE workspace_id = ?1 AND dev = ?2 AND ino = ?3",
                params![ws, id.dev as i64, id.ino as i64],
                |r| r.get(0),
            )
            .optional()?)
    }

    // ----- Questions about Structure Drift -----

    /// Opens a Question about a drifted Destination unless one is already
    /// open. Returns `true` if a new Question was opened.
    pub fn open_drift_question(&self, ws: i64, destination: &str, now: i64) -> Result<bool> {
        let n = self.conn.execute(
            "INSERT OR IGNORE INTO drift_questions (workspace_id, destination, opened_at, state)
             VALUES (?1, ?2, ?3, 'open')",
            params![ws, destination, now],
        )?;
        Ok(n > 0)
    }

    /// Open Questions about Structure Drift, oldest first.
    pub fn open_drift_questions(&self, ws: i64) -> Result<Vec<DriftQuestionRecord>> {
        let mut st = self.conn.prepare(
            "SELECT id, destination, opened_at FROM drift_questions
             WHERE workspace_id = ?1 AND state = 'open' ORDER BY id",
        )?;
        let rows = st
            .query_map(params![ws], |r| {
                Ok(DriftQuestionRecord {
                    id: r.get(0)?,
                    destination: r.get(1)?,
                    opened_at: r.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn answer_drift_question(
        &self,
        question: i64,
        answer: DriftAnswer,
        new_name: Option<&str>,
        now: i64,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE drift_questions SET state = 'answered', answer = ?2, new_name = ?3,
               settled_at = ?4, reason = NULL
             WHERE id = ?1",
            params![question, answer.as_str(), new_name, now],
        )?;
        Ok(())
    }

    /// Closes the open Question about a Destination, if any, without an answer.
    pub fn close_drift_question(
        &self,
        ws: i64,
        destination: &str,
        reason: &str,
        now: i64,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE drift_questions SET state = 'closed', settled_at = ?3, reason = ?4
             WHERE workspace_id = ?1 AND destination = ?2 AND state = 'open'",
            params![ws, destination, now, reason],
        )?;
        Ok(())
    }

    // ----- Questions -----

    /// Opens a Question about an Item unless one is already open, and records
    /// its current name. Returns `true` if a new Question was opened.
    pub fn open_question(&self, ws: i64, id: FileId, name: &str, now: i64) -> Result<bool> {
        let n = self.conn.execute(
            "INSERT OR IGNORE INTO questions (workspace_id, dev, ino, name, opened_at, state)
             VALUES (?1, ?2, ?3, ?4, ?5, 'open')",
            params![ws, id.dev as i64, id.ino as i64, name, now],
        )?;
        if n == 0 {
            self.conn.execute(
                "UPDATE questions SET name = ?4
                 WHERE workspace_id = ?1 AND dev = ?2 AND ino = ?3 AND state = 'open'",
                params![ws, id.dev as i64, id.ino as i64, name],
            )?;
        }
        Ok(n > 0)
    }

    /// Open Questions, oldest first.
    pub fn open_questions(&self, ws: i64) -> Result<Vec<QuestionRecord>> {
        let mut st = self.conn.prepare(
            "SELECT id, dev, ino, name, opened_at, suggestion, suggestion_confidence,
                    suggestion_scope, suggestion_by_content
             FROM questions
             WHERE workspace_id = ?1 AND state = 'open' ORDER BY id",
        )?;
        let rows = st
            .query_map(params![ws], |r| {
                let suggestion = match r.get::<_, Option<String>>(5)? {
                    Some(destination) => Some(Suggestion {
                        destination,
                        confidence: r.get(6)?,
                        scope: r.get(7)?,
                        by_content: r.get::<_, i64>(8)? != 0,
                    }),
                    None => None,
                };
                Ok(QuestionRecord {
                    id: r.get(0)?,
                    file: FileId {
                        dev: r.get::<_, i64>(1)? as u64,
                        ino: r.get::<_, i64>(2)? as u64,
                    },
                    name: r.get(3)?,
                    opened_at: r.get(4)?,
                    suggestion,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Replaces the Suggestion of the open Question about an Item; `None`
    /// drops it.
    pub fn set_suggestion(&self, ws: i64, id: FileId, s: Option<&Suggestion>) -> Result<()> {
        self.conn.execute(
            "UPDATE questions SET suggestion = ?4, suggestion_confidence = ?5,
               suggestion_scope = ?6, suggestion_by_content = ?7
             WHERE workspace_id = ?1 AND dev = ?2 AND ino = ?3 AND state = 'open'",
            params![
                ws,
                id.dev as i64,
                id.ino as i64,
                s.map(|s| &s.destination),
                s.map(|s| s.confidence),
                s.map(|s| s.scope),
                s.map(|s| s.by_content as i64),
            ],
        )?;
        Ok(())
    }

    /// Open Questions about Items and about Structure Drift together.
    pub fn open_question_count(&self, ws: i64) -> Result<usize> {
        let n: i64 = self.conn.query_row(
            "SELECT (SELECT COUNT(*) FROM questions WHERE workspace_id = ?1 AND state = 'open')
                  + (SELECT COUNT(*) FROM drift_questions WHERE workspace_id = ?1 AND state = 'open')",
            params![ws],
            |r| r.get(0),
        )?;
        Ok(n as usize)
    }

    /// Keeps the user's answer to a Question. An answered Question is never
    /// asked again.
    pub fn answer_question(
        &self,
        question: i64,
        answer: Answer,
        destination: Option<&str>,
        run: Option<i64>,
        now: i64,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE questions SET state = 'answered', answer = ?2, destination = ?3, run_id = ?4,
               settled_at = ?5, reason = NULL
             WHERE id = ?1",
            params![question, answer.as_str(), destination, run, now],
        )?;
        Ok(())
    }

    /// Closes the open Question about an Item, if any, without an answer.
    pub fn close_question(&self, ws: i64, id: FileId, reason: &str, now: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE questions SET state = 'closed', settled_at = ?4, reason = ?5
             WHERE workspace_id = ?1 AND dev = ?2 AND ino = ?3 AND state = 'open'",
            params![ws, id.dev as i64, id.ino as i64, now, reason],
        )?;
        Ok(())
    }

    // ----- Automatic Organization -----

    /// The recorded permission, or `None` if it was never granted or withdrawn.
    pub fn automatic(&self, ws: i64) -> Result<Option<AutomaticRecord>> {
        Ok(self
            .conn
            .query_row(
                "SELECT granted, reason, manual_run_after FROM automatic_organization
                 WHERE workspace_id = ?1",
                params![ws],
                |r| {
                    Ok(AutomaticRecord {
                        granted: r.get(0)?,
                        reason: r.get(1)?,
                        manual_run_after: r.get(2)?,
                    })
                },
            )
            .optional()?)
    }

    /// Grants the permission. A pending need for a manual Run is kept.
    pub fn grant_automatic(&self, ws: i64) -> Result<()> {
        self.conn.execute(
            "INSERT INTO automatic_organization (workspace_id, granted, changed_at)
             VALUES (?1, 1, unixepoch())
             ON CONFLICT (workspace_id) DO UPDATE
               SET granted = 1, reason = NULL, changed_at = unixepoch()",
            params![ws],
        )?;
        Ok(())
    }

    /// Withdraws the permission, giving the reason. With `needs_manual_run`,
    /// it cannot be granted again until a manual Run started after now has
    /// finished (ADR 0002).
    pub fn withdraw_automatic(&self, ws: i64, reason: &str, needs_manual_run: bool) -> Result<()> {
        withdraw_automatic_in(&self.conn, ws, reason, needs_manual_run)
    }

    /// The id of the latest finished manual Run.
    pub fn last_finished_manual_run(&self, ws: i64) -> Result<Option<i64>> {
        Ok(self.conn.query_row(
            "SELECT MAX(id) FROM runs
             WHERE workspace_id = ?1 AND kind = 'manual' AND state = 'finished'",
            params![ws],
            |r| r.get(0),
        )?)
    }

    // ----- Runs and moves -----

    pub fn begin_run(&self, ws: i64, kind: &str, now: i64) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO runs (workspace_id, kind, started_at, state) VALUES (?1, ?2, ?3, 'running')",
            params![ws, kind, now],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn finish_run(&self, run: i64, state: &str, now: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE runs SET state = ?1, finished_at = ?2 WHERE id = ?3",
            params![state, now, run],
        )?;
        Ok(())
    }

    pub fn set_run_state(&self, run: i64, state: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE runs SET state = ?1 WHERE id = ?2",
            params![state, run],
        )?;
        Ok(())
    }

    pub fn runs(&self, ws: i64) -> Result<Vec<RunRecord>> {
        let mut st = self.conn.prepare(
            "SELECT id, started_at, state FROM runs WHERE workspace_id = ?1 ORDER BY id",
        )?;
        let rows = st
            .query_map(params![ws], |r| {
                Ok(RunRecord {
                    id: r.get(0)?,
                    started_at: r.get(1)?,
                    state: r.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn add_run_dir(&self, run: i64, rel: &str) -> Result<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO run_dirs (run_id, path) VALUES (?1, ?2)",
            params![run, rel],
        )?;
        Ok(())
    }

    pub fn run_dirs(&self, run: i64) -> Result<Vec<String>> {
        let mut st = self
            .conn
            .prepare("SELECT path FROM run_dirs WHERE run_id = ?1 ORDER BY length(path) DESC")?;
        let rows = st
            .query_map(params![run], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Records every approved move of a Run as planned, in one transaction,
    /// before the first move happens. Returns the new ids in order.
    pub fn record_planned(&self, moves: &[MoveRecord]) -> Result<Vec<i64>> {
        let tx = self.conn.unchecked_transaction()?;
        let mut ids = Vec::with_capacity(moves.len());
        for m in moves {
            tx.execute(
                "INSERT INTO moves (run_id, dev, ino, size, mtime_ns, src, dst, destination, state, reason, fingerprint)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'planned', NULL, NULL)",
                params![
                    m.run_id,
                    m.file.dev as i64,
                    m.file.ino as i64,
                    m.stamp.size as i64,
                    m.stamp.mtime_ns,
                    m.src,
                    m.dst,
                    m.destination,
                ],
            )?;
            ids.push(tx.last_insert_rowid());
        }
        tx.commit()?;
        Ok(ids)
    }

    /// Marks a planned move as intended with the Item's fingerprint. The update
    /// is committed before this returns, so it survives a crash during the move
    /// that follows (ADR 0003).
    pub fn mark_intended(&self, id: i64, fingerprint: [u8; 32]) -> Result<()> {
        self.conn.execute(
            "UPDATE moves SET state = 'intended', reason = NULL, fingerprint = ?1 WHERE id = ?2",
            params![fingerprint.to_vec(), id],
        )?;
        Ok(())
    }

    pub fn set_move_state(&self, id: i64, state: MoveState, reason: Option<&str>) -> Result<()> {
        self.conn.execute(
            "UPDATE moves SET state = ?1, reason = ?2 WHERE id = ?3",
            params![state.as_str(), reason, id],
        )?;
        Ok(())
    }

    pub fn moves_of_run(&self, run: i64) -> Result<Vec<MoveRecord>> {
        self.query_moves("WHERE run_id = ?1 ORDER BY id", params![run])
    }

    /// A move of this Workspace, by id.
    pub fn move_by_id(&self, ws: i64, id: i64) -> Result<Option<MoveRecord>> {
        Ok(self
            .query_moves(
                "WHERE id = ?1 AND run_id IN (SELECT id FROM runs WHERE workspace_id = ?2)",
                params![id, ws],
            )?
            .into_iter()
            .next())
    }

    /// Moves in this Workspace that are still in effect and came from `src`.
    pub fn done_moves_from(&self, ws: i64, src: &str) -> Result<Vec<MoveRecord>> {
        self.query_moves(
            "WHERE src = ?1 AND state = 'done' AND run_id IN (SELECT id FROM runs WHERE workspace_id = ?2) ORDER BY id",
            params![src, ws],
        )
    }

    /// Moves left `intended` by an interrupted Run.
    pub fn intended_moves(&self, ws: i64) -> Result<Vec<MoveRecord>> {
        self.query_moves(
            "WHERE state = 'intended' AND run_id IN (SELECT id FROM runs WHERE workspace_id = ?1) ORDER BY id",
            params![ws],
        )
    }

    pub fn running_runs(&self, ws: i64) -> Result<Vec<i64>> {
        let mut st = self
            .conn
            .prepare("SELECT id FROM runs WHERE workspace_id = ?1 AND state = 'running'")?;
        let rows = st
            .query_map(params![ws], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    fn query_moves(&self, tail: &str, p: impl rusqlite::Params) -> Result<Vec<MoveRecord>> {
        let sql = format!(
            "SELECT id, run_id, dev, ino, size, mtime_ns, src, dst, destination, state, reason, fingerprint FROM moves {tail}"
        );
        let mut st = self.conn.prepare(&sql)?;
        let rows = st
            .query_map(p, |r| {
                let fp: Option<Vec<u8>> = r.get(11)?;
                Ok((
                    MoveRecord {
                        id: r.get(0)?,
                        run_id: r.get(1)?,
                        file: FileId {
                            dev: r.get::<_, i64>(2)? as u64,
                            ino: r.get::<_, i64>(3)? as u64,
                        },
                        stamp: Stamp {
                            size: r.get::<_, i64>(4)? as u64,
                            mtime_ns: r.get(5)?,
                        },
                        src: r.get(6)?,
                        dst: r.get(7)?,
                        destination: r.get(8)?,
                        state: MoveState::Intended,
                        reason: r.get(10)?,
                        fingerprint: fp.and_then(|v| v.try_into().ok()),
                    },
                    r.get::<_, String>(9)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter()
            .map(|(mut m, s)| {
                m.state = MoveState::parse(&s)?;
                Ok(m)
            })
            .collect()
    }
}

fn withdraw_automatic_in(
    conn: &Connection,
    ws: i64,
    reason: &str,
    needs_manual_run: bool,
) -> Result<()> {
    conn.execute(
        "INSERT INTO automatic_organization (workspace_id, granted, reason, manual_run_after, changed_at)
         VALUES (?1, 0, ?2,
                 CASE WHEN ?3 THEN (SELECT COALESCE(MAX(id), 0) FROM runs WHERE workspace_id = ?1) END,
                 unixepoch())
         ON CONFLICT (workspace_id) DO UPDATE
           SET granted = 0, reason = excluded.reason, changed_at = excluded.changed_at,
               manual_run_after = COALESCE(excluded.manual_run_after, manual_run_after)",
        params![ws, reason, needs_manual_run],
    )?;
    Ok(())
}

fn structure_in(conn: &Connection, ws: i64) -> Result<Structure> {
    let mut st = conn.prepare(
        "SELECT name, description FROM destinations WHERE workspace_id = ?1 ORDER BY position",
    )?;
    let mut destinations = st
        .query_map(params![ws], |r| {
            Ok(Destination::new(
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut st = conn.prepare(
        "SELECT name, description FROM subdivisions
         WHERE workspace_id = ?1 AND destination = ?2 ORDER BY position",
    )?;
    for d in &mut destinations {
        d.subdivisions = st
            .query_map(params![ws, d.name], |r| {
                Ok(Subdivision::new(
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
    }
    Ok(Structure { destinations })
}

/// SQL matching `column` against a place (?2) or any place inside it.
fn within(column: &str) -> String {
    format!("({column} = ?2 OR substr({column}, 1, length(?2) + 1) = ?2 || '/')")
}

/// Replaces the whole Structure, forgetting the folders of places it no
/// longer has. Dropping a place withdraws Automatic Organization (ADR 0002).
fn replace_structure_in(tx: &Connection, ws: i64, s: &Structure) -> Result<()> {
    let places = s.places();
    let dropped: Vec<String> = structure_in(tx, ws)?
        .places()
        .into_iter()
        .filter(|p| !places.contains(p))
        .collect();
    if !dropped.is_empty() {
        withdraw_automatic_in(
            tx,
            ws,
            &format!("the Structure no longer has {}", dropped.join(", ")),
            true,
        )?;
    }
    tx.execute(
        "DELETE FROM destinations WHERE workspace_id = ?1",
        params![ws],
    )?;
    tx.execute(
        "DELETE FROM subdivisions WHERE workspace_id = ?1",
        params![ws],
    )?;
    for (i, d) in s.destinations.iter().enumerate() {
        tx.execute(
            "INSERT INTO destinations (workspace_id, position, name, description) VALUES (?1, ?2, ?3, ?4)",
            params![ws, i as i64, d.name, d.description],
        )?;
        insert_subdivisions_in(tx, ws, d)?;
    }
    let remembered: Vec<String> = tx
        .prepare("SELECT name FROM destination_folders WHERE workspace_id = ?1")?
        .query_map(params![ws], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for name in remembered.iter().filter(|n| !places.contains(n)) {
        tx.execute(
            "DELETE FROM destination_folders WHERE workspace_id = ?1 AND name = ?2",
            params![ws, name],
        )?;
    }
    Ok(())
}

fn insert_subdivisions_in(tx: &Connection, ws: i64, d: &Destination) -> Result<()> {
    for (i, sub) in d.subdivisions.iter().enumerate() {
        tx.execute(
            "INSERT INTO subdivisions (workspace_id, destination, position, name, description)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![ws, d.name, i as i64, sub.name, sub.description],
        )?;
    }
    Ok(())
}

/// Rewrites the records naming `old` or a place inside it to name `new`:
/// moves and their paths, folders Runs made, remembered folders, open
/// Questions about Structure Drift inside it, and Suggestions naming it.
fn rewrite_place_in(tx: &Connection, ws: i64, old: &str, new: &str) -> Result<()> {
    tx.execute(
        "UPDATE questions SET suggestion = ?3
         WHERE workspace_id = ?1 AND state = 'open' AND suggestion = ?2",
        params![ws, old, new],
    )?;
    tx.execute(
        &format!(
            "UPDATE destination_folders SET name = ?3 || substr(name, length(?2) + 1)
             WHERE workspace_id = ?1 AND {}",
            within("name")
        ),
        params![ws, old, new],
    )?;
    tx.execute(
        "UPDATE drift_questions SET destination = ?3 || substr(destination, length(?2) + 1)
         WHERE workspace_id = ?1 AND state = 'open'
           AND substr(destination, 1, length(?2) + 1) = ?2 || '/'",
        params![ws, old, new],
    )?;
    let library: String = tx.query_row(
        "SELECT library FROM workspaces WHERE id = ?1",
        params![ws],
        |r| r.get(0),
    )?;
    let (old_dir, new_dir) = (format!("{library}/{old}"), format!("{library}/{new}"));
    let runs = "run_id IN (SELECT id FROM runs WHERE workspace_id = ?1)";
    tx.execute(
        &format!(
            "UPDATE moves SET destination = ?3 || substr(destination, length(?2) + 1),
                              dst = ?5 || substr(dst, length(?4) + 1)
             WHERE {runs} AND {} AND substr(dst, 1, length(?4) + 1) = ?4 || '/'",
            within("destination")
        ),
        params![ws, old, new, old_dir, new_dir],
    )?;
    // Moves out of the place, into one of its Subdivisions, return there.
    tx.execute(
        &format!(
            "UPDATE moves SET src = ?3 || substr(src, length(?2) + 1)
             WHERE {runs} AND substr(src, 1, length(?2) + 1) = ?2 || '/'"
        ),
        params![ws, old_dir, new_dir],
    )?;
    tx.execute(
        &format!(
            "UPDATE run_dirs SET path = ?3 || substr(path, length(?2) + 1)
             WHERE {runs} AND (path = ?2 OR substr(path, 1, length(?2) + 1) = ?2 || '/')"
        ),
        params![ws, old_dir, new_dir],
    )?;
    Ok(())
}

fn maybe_file_id_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Option<FileId>> {
    let dev: Option<i64> = r.get(0)?;
    let ino: Option<i64> = r.get(1)?;
    Ok(dev.zip(ino).map(|(dev, ino)| FileId {
        dev: dev as u64,
        ino: ino as u64,
    }))
}

fn file_id_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<FileId> {
    Ok(FileId {
        dev: r.get::<_, i64>(0)? as u64,
        ino: r.get::<_, i64>(1)? as u64,
    })
}

fn ws_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<WorkspaceRecord> {
    Ok(WorkspaceRecord {
        id: r.get(0)?,
        path: PathBuf::from(r.get::<_, String>(1)?),
        id_on_disk: FileId {
            dev: r.get::<_, i64>(2)? as u64,
            ino: r.get::<_, i64>(3)? as u64,
        },
        library: r.get(4)?,
        handed_over_at: r.get(5)?,
        volume: r.get::<_, Option<i64>>(6)?.map(|v| v as u64),
    })
}

/// Held while a Run is active on a Workspace.
pub struct RunLock {
    _file: File,
}
