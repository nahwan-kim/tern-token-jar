//! Only open known usage stores below the host home. Never follow directory aliases.
use crate::Failure;
use rusqlite::{Connection, OpenFlags};
use std::io::ErrorKind;
use std::path::{Component, Path};
use std::time::{Duration, Instant};

pub(super) type Reader = fn(&Path, i64) -> Result<serde_json::Value, Failure>;

pub(super) fn directory(meta: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    meta.is_dir()
}

pub(super) fn check(home: &Path, path: &Path) -> Result<(), Failure> {
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    #[cfg(unix)]
    let owner = home.metadata()?.uid();
    let relative = path
        .strip_prefix(home)
        .map_err(|_| Failure::ProfilePermissions)?;
    if relative.as_os_str().is_empty() {
        return Err(Failure::ProfilePermissions);
    }
    let mut current = home.to_path_buf();
    let mut parts = relative.components().peekable();
    while let Some(component) = parts.next() {
        let Component::Normal(name) = component else {
            return Err(Failure::ProfilePermissions);
        };
        current.push(name);
        let meta = current.symlink_metadata().map_err(|e| match e.kind() {
            ErrorKind::NotFound => Failure::MissingData,
            ErrorKind::PermissionDenied => Failure::ProfilePermissions,
            _ => Failure::Failed,
        })?;
        if meta.is_symlink()
            || (if parts.peek().is_none() {
                !meta.is_file()
            } else {
                !meta.is_dir()
            })
        {
            return Err(Failure::ProfilePermissions);
        }
        #[cfg(unix)]
        if meta.uid() != owner || meta.mode() & 0o002 != 0 || (meta.is_file() && meta.nlink() != 1)
        {
            return Err(Failure::ProfilePermissions);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 {
                return Err(Failure::ProfilePermissions);
            }
        }
    }
    Ok(())
}

pub(super) fn database(home: &Path, path: &Path) -> Result<Connection, Failure> {
    check(home, path)?;
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut file = path.as_os_str().to_owned();
        file.push(suffix);
        match check(home, Path::new(&file)) {
            Err(Failure::MissingData) | Ok(()) => (),
            Err(err) => return Err(err),
        }
    }
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_NOFOLLOW
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|_| Failure::ProfilePermissions)?;
    db.busy_timeout(Duration::from_millis(250))
        .map_err(|_| Failure::Failed)?;
    db.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF; PRAGMA temp_store=MEMORY;")
        .map_err(|_| Failure::InvalidResponse)?;
    let start = Instant::now();
    db.progress_handler(
        10_000,
        Some(move || start.elapsed() > Duration::from_secs(6)),
    );
    Ok(db)
}

impl From<rusqlite::Error> for Failure {
    fn from(error: rusqlite::Error) -> Self {
        use rusqlite::ErrorCode;
        if matches!(&error, rusqlite::Error::QueryReturnedNoRows) {
            return Self::Unavailable;
        }
        match error.sqlite_error_code() {
            Some(
                ErrorCode::DatabaseBusy
                | ErrorCode::DatabaseLocked
                | ErrorCode::OperationInterrupted,
            ) => Self::TimedOut,
            Some(ErrorCode::PermissionDenied) => Self::ProfilePermissions,
            Some(ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt | ErrorCode::Unknown) => {
                Self::InvalidResponse
            }
            _ => Self::Failed,
        }
    }
}

pub(super) fn has_table(db: &Connection, name: &str) -> Result<bool, Failure> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_list
          WHERE schema='main' AND type='table' AND name=?1 COLLATE NOCASE)",
        [name],
        |row| row.get(0),
    )
    .map_err(Failure::from)
}
