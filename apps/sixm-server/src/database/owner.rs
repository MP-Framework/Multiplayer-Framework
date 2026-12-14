//! Only stdin constructs a job. The same FIFO owns maintenance and script traffic.
use super::*;
use rusqlite::{
    OpenFlags as Flags,
    backup::{Backup, StepResult},
};
use std::{
    fs,
    io::Read,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone)]
pub(super) struct Job {
    verb: String,
    file: Option<String>,
    arg: String,
    _permit: Option<Arc<WriteCount>>,
}
pub(super) fn shard(file: &str) -> usize {
    file.bytes()
        .fold(0usize, |h, b| h.wrapping_mul(31).wrapping_add(b as usize))
        % 4
}
fn valid(file: &str) -> bool {
    file.strip_suffix(".db")
        .is_some_and(|n| name_ok(n.strip_prefix("group.").unwrap_or(n)))
}
impl Engine {
    pub fn owner_console(&self) -> impl Fn(&str) -> String + use<> {
        let tx = self.tx.clone();
        let config = self.settings.clone();
        let closing = self.closing.clone();
        let outstanding = Arc::new(AtomicUsize::new(0));
        move |line| {
            if !config.enabled || closing.load(Ordering::Acquire) {
                return "database unavailable".into();
            }
            let w: Vec<_> = line.split_whitespace().collect();
            let (file,arg)=match w.as_slice(){
                ["db","list"|"backup"] => (None,""),
                ["db","backup"|"export",n] => (Some(*n),""),
                ["db","import",n,a] if name_ok(n)&&a.strip_suffix(".sql").is_some_and(name_ok)=>(Some(*n),*a),
                ["db","restore",n,a] if a.strip_suffix(".db").is_some_and(name_ok)=>(Some(*n),*a),
                _=>return "db list | backup [name] | export <name> | restore <name> <snapshot.db> | import <resource> <dump.sql>".into()
            };
            let file = match file {
                Some(n) if n.starts_with("group.") && valid(&format!("{n}.db")) => Some(format!("{n}.db")),
                Some(n) => match config.file(n) {
                    Ok(f) => Some(f),
                    Err(e) => return e,
                },
                None => None,
            };
            if !reserve(&outstanding, 4) {
                return "database maintenance busy".into();
            }
            let job = Job {
                verb: w[1].into(),
                file,
                arg: arg.into(),
                _permit: Some(Arc::new(WriteCount(outstanding.clone()))),
            };
            for (i, lane) in tx.iter().enumerate() {
                if job.file.as_ref().is_none_or(|name| shard(name) == i)
                    && lane.send(Work::Owner(job.clone())).is_err()
                {
                    return "maintenance worker unavailable".into();
                }
            }
            "database job queued; see server log".into()
        }
    }
}
fn io<T>(res: std::io::Result<T>) -> DatabaseResult<T> {
    res.map_err(|e| format!("database storage: {}", e.kind()))
}
fn entries(dir: &Path) -> DatabaseResult<Vec<String>> {
    no_link(dir)?;
    io(fs::read_dir(dir))?
        .map(|r| Ok(io(r)?.file_name().to_str().unwrap_or("").to_owned()))
        .collect()
}
fn check(db: &Connection) -> DatabaseResult<()> {
    if db
        .query_row("PRAGMA integrity_check(1)", [], |r| r.get::<_, String>(0))
        .map_err(err)?
        != "ok"
        || db
            .query_row("PRAGMA foreign_key_check", [], |_| Ok(()))
            .optional()
            .map_err(err)?
            .is_some()
    {
        return Err("integrity check failed".into());
    }
    Ok(())
}
use rusqlite::OptionalExtension;
fn transfer(from: &Connection, to: &mut Connection) -> DatabaseResult<()> {
    let b = Backup::new(from, to).map_err(|e|format!("backup refused: {}",err(e)))?;
    if !matches!(b.step(-1).map_err(err)?, StepResult::Done) {
        return Err("backup busy".into());
    }
    Ok(())
}
fn standalone(p: &Path) -> DatabaseResult<()> {
    no_link(p)?;
    for ext in ["db-wal", "db-shm", "db-journal"] {
        let sibling = p.with_extension(ext);
        no_link(&sibling)?;
        if io(sibling.try_exists())? {
            return Err("snapshot has sidecar".into());
        }
    }
    Ok(())
}
fn read_snapshot(path: &Path, limit: u64) -> DatabaseResult<Connection> {
    standalone(path)?;
    let m = io(path.metadata())?;
    if !m.is_file() || m.len() < 512 || m.len() > limit {
        return Err("snapshot size".into());
    }
    let src = Connection::open_with_flags(path, Flags::SQLITE_OPEN_READ_ONLY | Flags::SQLITE_OPEN_NOFOLLOW)
        .map_err(err)?;
    harden(&src)?;
    src.execute_batch("PRAGMA trusted_schema=OFF; BEGIN").map_err(err)?;
    check(&src)?;
    Ok(src)
}
fn save(db: &Connection, dir: &Path, name: &str, limit: u64) -> DatabaseResult<()> {
    let final_path = dir.join(name);
    let tmp = dir.join(format!(
        "partial-{}-{name}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| "clock error")?
            .as_nanos()
    ));
    standalone(&tmp)?;
    standalone(&final_path)?;
    io(fs::File::create_new(&tmp))?;
    let mut dst = Connection::open_with_flags(&tmp, Flags::SQLITE_OPEN_READ_WRITE | Flags::SQLITE_OPEN_NOFOLLOW)
        .map_err(err)?;
    dst.execute_batch("PRAGMA synchronous=FULL").map_err(err)?;
    transfer(db, &mut dst).map_err(|e|format!("backup copy failed: {e}"))?;
    dst.execute_batch("PRAGMA journal_mode=DELETE").map_err(err)?;
    dst.close().map_err(|(_, e)| err(e))?;
    drop(read_snapshot(&tmp, limit).map_err(|e|format!("new snapshot check: {e}"))?);
    io(fs::hard_link(&tmp, &final_path))?;
    io(fs::remove_file(&tmp))?;
    #[cfg(unix)]
    io(io(fs::File::open(dir))?.sync_all())?;
    println!(
        "db snapshot {}/{}",
        dir.file_name().unwrap_or_default().to_string_lossy(),
        name
    );
    Ok(())
}
fn dump(sql: &str, cfg: &Settings) -> DatabaseResult<Vec<Query>> {
    let words = translate::tokenize(sql, true)?;
    let mut queries = vec![];
    for q in words.split(|w| *w == ";").filter(|part| !part.is_empty()) {
        if !matches!(q[0].to_ascii_lowercase().as_str(), "create" | "insert" | "replace")
            || q.iter().any(|s| s.starts_with(['?', ':', '@', '$']))
        {
            return Err("only literal CREATE, INSERT and REPLACE statements".into());
        }
        let start = q[0].as_ptr() as usize - sql.as_ptr() as usize;
        let last = q.last().unwrap();
        let end = last.as_ptr() as usize - sql.as_ptr() as usize + last.len();
        let text = sql[start..end].to_owned();
        if queries.len() >= cfg.statements || text.len() > cfg.sql {
            return Err("dump statement limit".into());
        }
        queries.push(Query {
            kind: "run".into(),
            mysql: true,
            sql: text,
            params: Default::default(),
        })
    }
    if queries.is_empty() {
        return Err("empty dump".into());
    }
    Ok(queries)
}
impl Job {
    pub(super) fn daily() -> Self {
        Self {
            verb: "daily".into(),
            file: None,
            arg: String::new(),
            _permit: None,
        }
    }
    pub(super) fn run(
        &self,
        i: usize,
        root: &Path,
        cfg: &Settings,
        pool: &mut BTreeMap<String, (Instant, Connection)>,
        bad: &mut std::collections::HashSet<String>,
        mut yield_now: impl FnMut() -> bool,
    ) {
        let list = || -> DatabaseResult<Vec<String>> {
            no_link(root)?;
            if let Some(f) = &self.file {
                return Ok(vec![f.clone()]);
            }
            let dir = root.join("db");
            if !io(dir.try_exists())? {
                return Ok(vec![]);
            }
            Ok(entries(&dir)?
                .into_iter()
                .filter(|f| valid(f) && shard(f) == i)
                .collect())
        };
        let names = match list() {
            Ok(v) => v,
            Err(e) => {
                eprintln!("db list: {e}");
                return;
            }
        };
        for f in names {
            if yield_now(){break}
            if bad.contains(&f) {
                eprintln!("db {f} quarantined");
                continue;
            }
            if self.verb=="daily" {
                let Ok(now)=SystemTime::now().duration_since(UNIX_EPOCH) else {continue};
                let folder=root.join("backups");
                if no_link(&folder).is_err()||no_link(&folder.join(&f)).is_err(){eprintln!("db backup folder refused");continue}
                if folder.join(&f).join(format!("day-{}.db",now.as_secs()/86400)).exists(){continue}
            }
            pool.remove(&f);
            if let Err(e) = self.one(root, cfg, &f) {
                if e.starts_with("database commit") || e.starts_with("database corrupt") {
                    bad.insert(f.clone());
                }
                eprintln!("db {} {f}: {e}", self.verb);
            }
        }
        if self.verb != "daily" {
            println!("db {} worker {i} finished", self.verb)
        }
    }
    pub(super) fn one(&self, root: &Path, cfg: &Settings, file: &str) -> DatabaseResult<()> {
        let mut t = Ticket {
            _admission: None,
            _write: None,
            owner: "console".into(),
            transaction: true,
            at: Instant::now(),
            file: file.into(),
            queries: vec![],
            reply: mpsc::channel().0,
        };
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| "clock error")?;
        let path = root.join("db").join(file);
        no_link(&root.join("db"))?;
        no_link(&path)?;
        let exists = io(path.try_exists())?;
        if exists && !io(path.metadata())?.is_file() {
            return Err("not a regular file".into());
        }
        if self.verb == "import" {
            let folder = root.join("import");
            no_link(&folder)?;
            let src = folder.join(&self.arg);
            no_link(&src)?;
            let cap = cfg.bytes.min(1 << 20);
            if !io(src.metadata())?.is_file() {
                return Err("invalid dump".into());
            }
            let mut sql = String::new();
            io(io(fs::File::open(src))?.take(cap as u64 + 1).read_to_string(&mut sql))?;
            if sql.len() > cap {
                return Err("dump too large".into());
            }
            t.queries = dump(&sql, cfg)?;
        } else if !exists {
            return Err("database missing".into());
        }
        let mut db = open(root, cfg, &t)?;
        if self.verb == "list" {
            let size: i64 = db
                .query_row(
                    "SELECT page_count * page_size FROM pragma_page_count(),pragma_page_size()",
                    [],
                    |r| r.get(0),
                )
                .map_err(err)?;
            let mut stmt = db
                .prepare("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")
                .map_err(err)?;
            println!("db {file} {size} bytes");
            for name in stmt.query_map([], |r| r.get::<_, String>(0)).map_err(err)? {
                println!("  {:?}", name.map_err(err)?)
            }
            return Ok(());
        }
        let base = root.join(if self.verb == "export" { "export" } else { "backups" });
        let dir = base.join(file);
        no_link(&base)?;
        no_link(&dir)?;
        io(fs::create_dir_all(&dir))?;
        let backup = |source: &Connection, name: &str| save(source, &dir, name, cfg.file_bytes);
        let id = now.as_nanos();
        match self.verb.as_str() {
            "daily" => {
                let day = now.as_secs() / 86400;
                let name = format!("day-{day}.db");
                if io(dir.join(&name).try_exists())? {
                    return Ok(());
                }
                backup(&db, &name)?;
                let mut days: Vec<_> = entries(&dir)?
                    .into_iter()
                    .filter_map(|s| {
                        let n = s.strip_prefix("day-")?.strip_suffix(".db")?.parse::<u64>().ok()?;
                        (s == format!("day-{n}.db") && n <= day).then_some(n)
                    })
                    .collect();
                days.sort_unstable();
                let mut verified = 0;
                for old in days.iter().rev() {
                    let stale = dir.join(format!("day-{old}.db"));
                    if read_snapshot(&stale,cfg.file_bytes).is_err(){
                        eprintln!("db {file}: keeping unverified daily snapshot {old} for inspection");continue
                    }
                    verified+=1;
                    if verified<=7{continue}
                    standalone(&stale)?;
                    io(fs::remove_file(stale))?;
                }
            }
            "restore" => {
                if !["day-", "before-", "manual-"].iter().any(|p| {
                    self.arg.strip_prefix(*p).and_then(|s|s.strip_suffix(".db"))
                        .and_then(|s|s.parse::<u128>().ok()).is_some_and(|n|self.arg==format!("{p}{n}.db")&&(*p!="day-"||n<=u64::MAX as u128))
                }) {
                    return Err("not a published backup".into());
                }
                let src = read_snapshot(&dir.join(&self.arg), cfg.file_bytes).map_err(|e|format!("invalid snapshot: {e}"))?;
                backup(&db, &format!("before-{id}.db"))?;
                transfer(&src, &mut db).map_err(|e| {
                    if e=="backup busy"||e.starts_with("backup refused:"){e}
                    else {"database commit: restore not confirmed; preimage retained".into()}
                })?;
                check(&db).map_err(|_| "database commit: restored file check failed; preimage retained")?;
                println!("db {file} restored")
            }
            "import" => {
                if exists {
                    backup(&db, &format!("before-{id}.db"))?
                }
                perform(&mut db, cfg, &t).map_err(|e| {
                    if e.starts_with("database commit") || e.starts_with("database corrupt") {
                        e
                    } else {
                        "import refused; check SQL subset, limits and constraints".into()
                    }
                })?;
                println!("db {file} imported {} statements", t.queries.len())
            }
            _ => backup(&db, &format!("manual-{id}.db"))?,
        }
        Ok(())
    }
}
