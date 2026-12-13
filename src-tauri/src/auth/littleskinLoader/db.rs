//! LittleSkin 账户数据库工具：建表、写入玩家信息。

use sqlite::Connection;

/// 确保表存在（幂等，不 DROP）
pub(super) fn ensure_tables(conn: &Connection) -> Result<(), String> {
    let queries = [
        "CREATE TABLE IF NOT EXISTS littleskin_user (
            uuid TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            access_token TEXT NOT NULL,
            refresh_token TEXT,
            tid_skin INTEGER,
            created_at INTEGER DEFAULT (strftime('%s','now'))
        );",
        "CREATE TABLE IF NOT EXISTS littleskin_token (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            access_token TEXT NOT NULL,
            refresh_token TEXT
        );",
    ];
    for q in queries {
        conn.execute(q).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// 保存/更新 LittleSkin 玩家信息（以 uuid 为主键，实现多账户）
pub(super) fn upsert_player(
    conn: &Connection,
    uuid: &str,
    name: &str,
    access_token: &str,
    refresh_token: Option<&str>,
    tid_skin: Option<i64>,
) -> Result<(), String> {
    let query = "INSERT INTO littleskin_user (uuid, name, access_token, refresh_token, tid_skin)
                 VALUES (?, ?, ?, ?, ?)
                 ON CONFLICT(uuid) DO UPDATE SET
                    name=excluded.name,
                    access_token=excluded.access_token,
                    refresh_token=excluded.refresh_token,
                    tid_skin=excluded.tid_skin;";
    let mut stmt = conn.prepare(query).map_err(|e| e.to_string())?;
    stmt.bind((1, uuid)).map_err(|e| e.to_string())?;
    stmt.bind((2, name)).map_err(|e| e.to_string())?;
    stmt.bind((3, access_token)).map_err(|e| e.to_string())?;
    stmt.bind((4, refresh_token.unwrap_or("")))
        .map_err(|e| e.to_string())?;
    stmt.bind((5, tid_skin.unwrap_or(0) as i64))
        .map_err(|e| e.to_string())?;
    stmt.next().map_err(|e| e.to_string())?;
    Ok(())
}
