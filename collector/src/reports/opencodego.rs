//! Local recorded spend for the `opencode-go` provider.

use std::path::Path;

use rusqlite::{Connection, params};
use serde_json::Value;

use super::local::has_table;
use crate::Failure;

const WINDOW_MS: i64 = 30 * 24 * 60 * 60 * 1000;

const MESSAGES: &str = r"
SELECT
  id AS message_id,
  CAST(COALESCE(json_extract(data, '$.time.created'), time_created) AS INTEGER) AS created_ms,
  CAST(json_extract(data, '$.cost') AS REAL) AS cost
FROM message
WHERE json_valid(data)
  AND json_extract(data, '$.providerID') = 'opencode-go'
  AND json_extract(data, '$.role') = 'assistant'
  AND json_type(data, '$.cost') IN ('integer', 'real')
";

const MESSAGES_AND_PARTS: &str = r#"
SELECT
  m.message_id AS message_id,
  CASE WHEN p.message_id IS NULL THEN m.created_ms
    ELSE CAST(COALESCE(json_extract(p.data, '$.time.created'), p.time_created, m.created_ms)
      AS INTEGER)
  END AS created_ms,
  CASE WHEN p.message_id IS NULL THEN m.cost
    ELSE CAST(json_extract(p.data, '$.cost') AS REAL)
  END AS cost
FROM (
  SELECT
    id AS message_id,
    CAST(COALESCE(json_extract(data, '$.time.created'), time_created) AS INTEGER) AS created_ms,
    CAST(json_extract(data, '$.cost') AS REAL) AS cost,
    json_type(data, '$.cost') IN ('integer', 'real') AS has_cost
  FROM message
  WHERE json_valid(data)
    AND json_extract(data, '$.providerID') = 'opencode-go'
    AND json_extract(data, '$.role') = 'assistant'
) m
LEFT JOIN part p ON m.message_id = p.message_id
  AND CASE
    WHEN substr(p.data, 1, 15) IN ('{"type":"tool",', '{"type":"text",') THEN 0
    WHEN json_valid(p.data) THEN
      json_extract(p.data, '$.type') = 'step-finish'
      AND json_type(p.data, '$.cost') IN ('integer', 'real')
    ELSE 0
  END
WHERE p.message_id IS NOT NULL OR m.has_cost
"#;

const EMPTY: &str = "SELECT NULL AS message_id, NULL AS created_ms, NULL AS cost WHERE 0";

const SESSION_MESSAGES: &str = r"
SELECT
  s.id AS message_id,
  CAST(COALESCE(json_extract(s.data, '$.time.created'), s.time_created) AS INTEGER) AS created_ms,
  CAST(json_extract(s.data, '$.cost') AS REAL) AS cost
FROM session_message s
WHERE s.type IN ('assistant', 'compaction')
  AND json_valid(s.data)
  AND json_extract(s.data, '$.model.providerID') = 'opencode-go'
  AND json_type(s.data, '$.cost') IN ('integer', 'real')
";

fn aggregate(
    db: &Connection,
    legacy: &str,
    has_v2: bool,
    start_ms: i64,
    now_ms: i64,
) -> Result<(i64, f64), Failure> {
    let sql = if has_v2 {
        format!(
            r"
WITH legacy_all AS NOT MATERIALIZED ({legacy}),
usable_legacy AS (
  SELECT DISTINCT message_id
  FROM legacy_all
  WHERE message_id IS NOT NULL
    AND created_ms > 0
    AND cost BETWEEN 0 AND ?3
)
SELECT COUNT(*), COALESCE(SUM(cost), 0.0)
FROM (
  SELECT created_ms, cost
  FROM legacy_all
  WHERE created_ms > 0
    AND created_ms BETWEEN ?1 AND ?2
    AND cost BETWEEN 0 AND ?3
  UNION ALL
  SELECT s.created_ms, s.cost
  FROM ({SESSION_MESSAGES}) s
  WHERE s.created_ms > 0
    AND s.created_ms BETWEEN ?1 AND ?2
    AND s.cost BETWEEN 0 AND ?3
    AND (s.message_id IS NULL OR s.message_id NOT IN (SELECT message_id FROM usable_legacy))
)
"
        )
    } else {
        format!(
            r"
SELECT COUNT(*), COALESCE(SUM(cost), 0.0)
FROM ({legacy}) l
WHERE l.created_ms > 0
  AND l.created_ms BETWEEN ?1 AND ?2
  AND l.cost BETWEEN 0 AND ?3
"
        )
    };
    db.query_row(&sql, params![start_ms, now_ms, f64::MAX], |row| {
        Ok((row.get::<_, i64>(0)?, row.get::<_, f64>(1)?))
    })
    .map_err(Failure::from)
}

pub(super) fn read(home: &Path, now_ms: i64) -> Result<Value, Failure> {
    let path = home
        .join(".local")
        .join("share")
        .join("opencode")
        .join("opencode.db");
    let db = super::local::database(home, &path)?;
    let has_message = has_table(&db, "message")?;
    let has_part = has_message && has_table(&db, "part")?;
    let has_v2 = has_table(&db, "session_message")?;
    if !has_message && !has_v2 {
        return Err(Failure::InvalidResponse);
    }
    let legacy = if has_message {
        if has_part {
            MESSAGES_AND_PARTS
        } else {
            MESSAGES
        }
    } else {
        EMPTY
    };
    let start_ms = now_ms
        .checked_sub(WINDOW_MS)
        .ok_or(Failure::InvalidResponse)?;
    let (count, total) = aggregate(&db, legacy, has_v2, start_ms, now_ms)?;
    if count == 0 {
        return Err(Failure::Unavailable);
    }
    super::amount("usd30", total)
}
