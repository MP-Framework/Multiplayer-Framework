fn authorize(context: AuthContext<'_>) -> Authorization {
    let allowed = match context.action {
        Action::Select | Action::Recursive => true,
        Action::CreateTable { .. }
        | Action::DropTable { .. }
        | Action::CreateIndex { .. }
        | Action::DropIndex { .. }
        | Action::Insert { .. }
        | Action::Update { .. }
        | Action::Delete { .. }
        | Action::Read { .. }
        | Action::Reindex { .. } => {
            context.database_name == Some("main")
                || (context.database_name == Some("temp")
                    && matches!(
                        context.action,
                        Action::Read {
                            table_name: "sqlite_temp_master",
                            ..
                        } | Action::Update {
                            table_name: "sqlite_temp_master",
                            ..
                        }
                    ))
        }
        Action::AlterTable { database_name, .. } => database_name == "main",
        Action::Pragma { pragma_name, .. } => matches!(
            pragma_name.to_ascii_lowercase().as_str(),
            "table_info" | "index_list"
        ),
        Action::Function { function_name } => !matches!(
            function_name.to_ascii_lowercase().as_str(),
            "load_extension" | "readfile" | "writefile" | "fts3_tokenizer"
        ),
        _ => false,
    };
    if allowed {
        Authorization::Allow
    } else {
        Authorization::Deny
    }
}
struct Query {
    mysql: bool,
    kind: String,
    sql: String,
    params: BTreeMap<String, SqlValue>,
}
enum Answer {
    Committed,
    Count(i64),
    Rows(Vec<Vec<(String, SqlValue)>>),
    One(Option<Vec<(String, SqlValue)>>),
    Scalar(SqlValue),
}
struct Ticket {
    _admission: Option<Arc<Admission>>,
    _write: Option<WriteCount>,
    owner: String,
    transaction: bool,
    at: Instant,
    file: String,
    queries: Vec<Query>,
    reply: mpsc::Sender<DatabaseResult<Answer>>,
}
fn no_link(p: &Path) -> DatabaseResult<()> {
    match p.symlink_metadata() {
        Ok(m) => {
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                if m.file_attributes()&0x400 /* FILE_ATTRIBUTE_REPARSE_POINT */!=0 {
                    return Err("database reparse point".into());
                }
            }
            if m.file_type().is_symlink() {
                return Err("database link".into());
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        _ => Err("database metadata unavailable".into()),
    }
}
fn err(e: rusqlite::Error) -> String {
    match e.sqlite_extended_error_code().map(|n| n & 255) {
        Some(11 | 26) => "database corrupt: preserve file and journal for owner".into(),
        Some(13) => "database disk or quota full".into(),
        Some(23) => "database action not permitted".into(),
        Some(10 | 14) => "database storage unavailable".into(),
        Some(9) => "database interrupted".into(),
        _ => match e {
            rusqlite::Error::SqlInputError { msg, .. } => msg,
            other => other.to_string(),
        }
        .chars()
        .take(240)
        .filter(|ch| !ch.is_control())
        .collect(),
    }
}
fn harden(db: &Connection) -> DatabaseResult<()> {
    // SAFETY: owned handle on this worker, no prepared statements or concurrent calls.
    let mut enabled: i32 = 1;
    if unsafe {
        rusqlite::ffi::sqlite3_db_config(
            db.handle(),
            1005, /* SQLITE_DBCONFIG_ENABLE_LOAD_EXTENSION */
            0i32,
            &mut enabled as *mut i32,
        )
    } != rusqlite::ffi::SQLITE_OK
        || enabled != 0
    {
        return Err("extension lock unavailable".into());
    }
    db.set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)
        .map_err(err)?;
    Ok(())
}
fn open(root: &Path, settings: &Settings, ticket: &Ticket) -> DatabaseResult<Connection> {
    let dir = root.join("db");
    no_link(root)?;
    no_link(&dir)?;
    std::fs::create_dir_all(&dir).map_err(|_| "cannot create database folder")?;
    for suffix in ["", "-journal", "-wal", "-shm"] {
        no_link(&dir.join(format!("{}{suffix}", ticket.file)))?;
    }
    use rusqlite::OpenFlags;
    let db = Connection::open_with_flags(
        dir.join(&ticket.file),
        OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .map_err(|_| "database storage unavailable")?;
    harden(&db)?;
    db.busy_timeout(Duration::ZERO).map_err(err)?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA temp_store=MEMORY; PRAGMA foreign_keys=ON; PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL").map_err(err)?;
    let mode: String = db
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .map_err(err)?;
    if !mode.eq_ignore_ascii_case("wal") {
        return Err("database WAL unavailable".into());
    }
    let page: u64 = db
        .query_row("PRAGMA page_size", [], |r| r.get(0))
        .map_err(err)?;
    let max = settings.file_bytes / page;
    let actual: u64 = db
        .query_row(&format!("PRAGMA max_page_count={max}"), [], |r| r.get(0))
        .map_err(err)?;
    if actual > max || actual == 0 {
        return Err("database file limit".into());
    }
    use rusqlite::limits::Limit::*;
    db.set_limit(
        SQLITE_LIMIT_VARIABLE_NUMBER,
        settings.values.min(32766) as i32,
    )
    .map_err(err)?;
    db.set_limit(SQLITE_LIMIT_LENGTH, settings.bytes.min(16 << 20) as i32)
        .map_err(err)?;
    db.set_limit(SQLITE_LIMIT_COLUMN, 128).map_err(err)?;
    db.set_limit(SQLITE_LIMIT_EXPR_DEPTH, 64).map_err(err)?;
    db.set_limit(SQLITE_LIMIT_ATTACHED, 0).map_err(err)?;
    db.set_prepared_statement_cache_capacity(16);
    Ok(db)
}
fn perform(db: &mut Connection, settings: &Settings, ticket: &Ticket) -> DatabaseResult<Answer> {
    db.execute_batch("BEGIN").map_err(err)?;
    db.authorizer(Some(authorize)).map_err(err)?;
    let mut result = Answer::Count(0);
    let mut budget = Expansion::new(settings);
    for query in &ticket.queries {
        let start = Instant::now();
        let run = Duration::from_millis(settings.run_ms);
        db.progress_handler(500, Some(move || start.elapsed() >= run))
            .map_err(err)?;
        let expired =
            !ticket.transaction && ticket.at.elapsed() > Duration::from_millis(settings.wait_ms);
        result = run_query(db, settings, query, expired, &mut budget).map_err(|why| {
            format!(
                "{} [{}]",
                why,
                query
                    .sql
                    .chars()
                    .take(80)
                    .map(|x| if x.is_control() { ' ' } else { x })
                    .collect::<String>()
            )
        })?;
        if start.elapsed() >= run {
            return Err("database query timeout".into());
        }
    }
    db.progress_handler(0, None::<fn() -> bool>).map_err(err)?;
    db.authorizer(None::<fn(AuthContext<'_>) -> Authorization>)
        .map_err(err)?;

    if let Err(failure) = db.execute_batch("COMMIT") {
        // A deferred constraint can fail COMMIT without ending the transaction.
        // SQLite still gives us the choice of rolling it back in this case.
        if db.is_autocommit() {
            return Err("database commit outcome unknown; reconcile before retry".into());
        }
        let reason = err(failure);
        let _ = db.execute_batch("ROLLBACK"); // The worker also closes this connection.
        let prefix = ticket.queries.last().map_or_else(String::new, |last| {
            last.sql
                .chars()
                .take(80)
                .filter(|ch| !ch.is_control())
                .collect()
        });
        return Err(format!("{reason} [{prefix}]"));
    }
    Ok(if ticket.transaction {
        Answer::Committed
    } else {
        result
    })
}
struct Expansion {
    count: usize,
    bytes: usize,
}
impl Expansion {
    fn new(settings: &Settings) -> Self {
        Self {
            count: settings.statements,
            bytes: settings.bytes,
        }
    }
    fn charge(&mut self, sql: &str) -> DatabaseResult<()> {
        self.count = self
            .count
            .checked_sub(1)
            .ok_or("too many translated statements")?;
        self.bytes = self
            .bytes
            .checked_sub(sql.len())
            .ok_or("translated SQL too large")?;
        Ok(())
    }
}
fn run_query(
    db: &Connection,
    settings: &Settings,
    query: &Query,
    expired: bool,
    budget: &mut Expansion,
) -> DatabaseResult<Answer> {
    if !query.mysql {
        budget.charge(&query.sql)?;
        return execute(db, settings, query, expired);
    }
    // Every generated index is part of the same worker transaction as its table.
    // Never pass a translated string to execute_batch or reuse the original binds on indexes.
    let generated = translate::translate(&query.sql)?;
    for sql in &generated {
        budget.charge(sql)?;
    }
    // IF NOT EXISTS must not retrofit indexes on a pre-existing table.
    let existing = if generated.len() > 1
        && let Some(name) = translate::conditional_table(&query.sql)?
    {
        db.query_row("SELECT EXISTS(SELECT 1 FROM main.sqlite_master WHERE type IN ('table','view') AND name=? COLLATE NOCASE)",[name],|row|row.get::<_,bool>(0)).map_err(err)?
    } else {
        false
    };
    let mut statements = generated.into_iter();
    let sql = statements.next().ok_or("empty translation")?;
    let first = Query {
        sql,
        params: query.params.clone(),
        mysql: true,
        kind: query.kind.clone(),
    };
    let answer = execute(db, settings, &first, expired)?;
    if existing {
        return Ok(answer);
    }
    for sql in statements {
        let index = Query {
            sql,
            params: Default::default(),
            mysql: false,
            kind: "run".into(),
        };
        execute(db, settings, &index, false)?;
    }
    Ok(answer)
}
fn execute(
    db: &Connection,
    settings: &Settings,
    query: &Query,
    expired: bool,
) -> DatabaseResult<Answer> {
    // 0.43 prepare_with_flags itself rejects nonempty statement tails.
    drop(
        db.prepare_with_flags(&query.sql, rusqlite::PrepFlags::SQLITE_PREPARE_NO_VTAB)
            .map_err(err)?,
    );
    // Validate before cache lookup: an earlier schema is not authority.
    let mut stmt = db.prepare_cached(&query.sql).map_err(err)?;
    // MySQL query, prepare and rawExecute can be either reads or writes.
    if expired && stmt.readonly() {
        return Err("read queue expired".into());
    }
    // SAFETY: this connection belongs to this worker, reset before every operation.
    unsafe { rusqlite::ffi::sqlite3_set_last_insert_rowid(db.handle(), 0) };
    let n = stmt.parameter_count();
    if !query.mysql && n != query.params.len() {
        return Err("database parameter count".into());
    }
    for i in 1..=n {
        let key = stmt.parameter_name(i).map_or_else(
            || i.to_string(),
            |s| s.trim_start_matches(['@', ':']).to_owned(),
        );
        stmt.raw_bind_parameter(
            i,
            query
                .params
                .get(&key)
                .or_else(|| query.mysql.then_some(&SqlValue::Null))
                .ok_or("missing database parameter")?,
        )
        .map_err(err)?;
    }
    let flexible = matches!(query.kind.as_str(), "query" | "prepare" | "rawExecute");
    if matches!(query.kind.as_str(), "run" | "insert") || (flexible && stmt.column_count() == 0) {
        let changed = stmt.raw_execute().map_err(err)?;
        if flexible {
            return Ok(Answer::One(Some(vec![
                ("affectedRows".into(), SqlValue::Integer(changed as i64)),
                ("insertId".into(), SqlValue::Integer(db.last_insert_rowid())),
            ])));
        }
        return Ok(Answer::Count(if query.kind == "insert" && changed == 1 {
            db.last_insert_rowid()
        } else {
            changed as i64
        }));
    }
    if !stmt.readonly() || stmt.column_count() == 0 {
        return Err("use db.run for writes".into());
    }
    let names: Vec<_> = stmt.column_names().into_iter().map(String::from).collect();
    if !(query.mysql && query.kind == "scalar")
        && names
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len()
            != names.len()
    {
        return Err("use distinct column aliases".into());
    }
    if !query.mysql && query.kind == "scalar" && names.len() != 1 {
        return Err("scalar expects one column".into());
    }
    let mut rows = stmt.raw_query();
    let mut out = vec![];
    let mut left = settings.bytes;
    while let Some(row) = rows.next().map_err(err)? {
        if out.len() >= settings.rows || (!out.is_empty() && query.kind != "all" && !flexible) {
            return Err("too many rows".into());
        }
        let mut line = vec![];
        for (i, name) in names.iter().enumerate() {
            let v: SqlValue = row.get(i).map_err(err)?;
            let len = match &v {
                SqlValue::Blob(_) => return Err("no blobs".into()),
                SqlValue::Text(s) => s.len(),
                _ => 8,
            };
            left = left
                .checked_sub(len + name.len() + 8)
                .ok_or("answer too large")?;
            line.push((name.clone(), v));
            if query.mysql && query.kind == "scalar" {
                break;
            }
        }
        out.push(line);
        if query.mysql && matches!(query.kind.as_str(), "scalar" | "one") {
            break;
        }
    }
    Ok(match query.kind.as_str() {
        "scalar" => Answer::Scalar(
            out.pop()
                .and_then(|mut r| r.pop())
                .map_or(SqlValue::Null, |(_, v)| v),
        ),
        "prepare" if out.len() == 1 && names.len() == 1 => {
            Answer::Scalar(out.pop().unwrap().pop().unwrap().1)
        }
        "prepare" if out.len() <= 1 => Answer::One(out.pop()),
        "one" => Answer::One(out.pop()),
        _ => Answer::Rows(out),
    })
}
