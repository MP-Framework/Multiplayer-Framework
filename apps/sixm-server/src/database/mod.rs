//! Workers own SQLite handles. The script thread owns all VM references.
use mlua::Function;
use mlua::Table;
use mlua::Value;
use rusqlite::Connection;
use rusqlite::hooks::AuthAction as Action;
use rusqlite::hooks::AuthContext;
use rusqlite::hooks::Authorization;
use rusqlite::types::Value as SqlValue;
use sixm_script::Vm;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::time::Duration;
use std::time::Instant;
type DatabaseResult<T> = Result<T, String>;
include!("settings.rs");
include!("sql.rs");
include!("worker.rs");
include!("script.rs");
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_and_groups() {
        let mut c = Settings::default();
        assert!(c.file("../a").is_err());
        assert_ne!(c.file("a"), c.file("b"));
        c.groups
            .insert("group".into(), vec!["a".into(), "b".into()]);
        assert_eq!(c.file("a"), c.file("b"));
        assert_ne!(c.file("a"), c.file("group"));
    }
    #[test]
    fn closed_engine_seals_new_calls() {
        let db = Engine::new(PathBuf::new(), Settings::default());
        let (tx, rx) = mpsc::channel();
        db.settle(tx);
        assert!(db.closing.load(Ordering::Acquire));
        assert!(rx.recv_timeout(Duration::from_secs(2)).is_ok());
    }
    #[test]
    fn ordinary_sql_is_bounded() {
        let mut d = Connection::open_in_memory().unwrap();
        harden(&d).unwrap();
        d.authorizer(Some(authorize)).unwrap();
        let q = |s: &str, kind: &str| {
            execute(
                &d,
                &Settings {
                    rows: 1,
                    ..Default::default()
                },
                &query(kind, s.into(), None, &Settings::default()).unwrap(),
            )
        };
        q(
            "create table notes(id integer primary key, body text)",
            "run",
        )
        .unwrap();
        assert!(q("insert into notes values(1,'x'); delete from notes", "run").is_err());
        q("insert into notes values(1,'x')", "insert").unwrap();
        assert!(q("select * from notes union all select * from notes", "all").is_err());
        assert!(q("pragma writable_schema=on", "run").is_err());
        assert!(q("select load_extension(NULL)", "scalar").is_err());
        assert!(q("begin", "run").is_err());
        assert!(matches!(
            q("select sum(id) from notes", "scalar"),
            Ok(Answer::Scalar(SqlValue::Integer(1)))
        ));
    }
}

#[cfg(test)]
mod transaction_tests {
    use super::*;
    #[test]
    fn mysql_names_installed() {
        let vm = Vm::new("garage", sixm_script::Limits::SERVER, |_| {}).unwrap();
        let db = Engine::new(PathBuf::new(), Settings::default());
        let _s = db.bind(&vm).unwrap();
        vm.load("mysql", include_str!("../mysql.luau")).unwrap();
        vm.load("probe","assert(MySQL.Async.fetchAll and MySQL.Sync.insert and MySQL.query.await); local calls=0; MySQL.transaction(false,function(ok) assert(ok==false); calls+=1 end); assert(calls==1)").unwrap();
    }
    #[test]
    fn invalid_batch_rejected_before_execution() {
        let lua = mlua::Lua::new();
        for s in [
            "{}",
            "{true}",
            "{[2]='DELETE FROM t'}",
            "{{query='UPDATE t SET x=1'},false}",
        ] {
            let list = lua.load(format!("return {s}")).eval::<Value>().unwrap();
            assert!(transaction(list, &Settings::default()).is_err());
        }
    }
}
#[cfg(test)]
mod regression {
    use super::*;
    use std::fs;

    struct Scratch(PathBuf);
    impl Scratch {
        fn new() -> Self {
            static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "sixm-db-{}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn flush(engine: &Engine) {
        let (send, recv) = mpsc::channel();
        engine.settle(send);
        recv.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(engine.pending.load(Ordering::Acquire), 0);
    }
    fn vm(name: &str) -> Vm {
        Vm::new(name, sixm_script::Limits::SERVER, |_| {}).unwrap()
    }
    fn submit(
        engine: &Engine,
        owner: &str,
        commands: &[(&str, &str)],
    ) -> mpsc::Receiver<DatabaseResult<Answer>> {
        let session = engine.bind(&vm(owner)).unwrap();
        let (reply, receive) = mpsc::channel();
        let queries = commands
            .iter()
            .map(|(kind, sql)| query(kind, sql.to_string(), None, &engine.settings).unwrap())
            .collect();
        engine.pending.fetch_add(1, Ordering::AcqRel);
        assert!(
            session
                .lane
                .send(Work::Request(Ticket {
                    _admission: None,
                    _write: None,
                    owner: owner.into(),
                    transaction: commands.len() > 1,
                    at: Instant::now(),
                    file: engine.settings.file(owner).unwrap(),
                    queries,
                    reply
                }))
                .is_ok()
        );
        receive
    }
    fn read(engine: &Engine, owner: &str, sql: &str) -> DatabaseResult<Answer> {
        submit(engine, owner, &[("scalar", sql)])
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
    }
    #[test]
    fn separate_files_shared_group_and_aborted_third() {
        let tmp = Scratch::new();
        let mut config = Settings::default();
        config
            .groups
            .insert("common".into(), vec!["a".into(), "b".into()]);
        let engine = Engine::new(tmp.0.clone(), config);
        for (owner, n) in [("a", 7), ("c", 9)] {
            submit(
                &engine,
                owner,
                &[
                    ("run", "CREATE TABLE t(n INTEGER UNIQUE)"),
                    ("run", &format!("INSERT INTO t VALUES({n})")),
                ],
            )
            .recv()
            .unwrap()
            .unwrap();
        }
        assert!(
            submit(
                &engine,
                "b",
                &[
                    ("run", "INSERT INTO t VALUES(1)"),
                    ("run", "INSERT INTO t VALUES(2)"),
                    ("run", "INSERT INTO t VALUES(7)")
                ]
            )
            .recv()
            .unwrap()
            .is_err()
        );
        for (owner, n) in [("a", 7), ("b", 7), ("c", 9)] {
            assert!(
                matches!(read(&engine,owner,"SELECT sum(n) FROM t"),Ok(Answer::Scalar(SqlValue::Integer(i))) if i==n)
            );
        }
        flush(&engine);
    }
    #[test]
    fn activation_and_last_save() {
        let tmp = Scratch::new();
        let engine = Engine::new(tmp.0.clone(), Settings::default());
        {
            let broken = vm("broken");
            let _session = engine.bind(&broken).unwrap();
            assert!(
                broken
                    .load(
                        "bad",
                        r#"db.run("CREATE TABLE lost(n)"); error("bad start")"#
                    )
                    .is_err()
            );
        }
        let running = vm("ok");
        let session = engine.bind(&running).unwrap();
        running
            .load(
                "save",
                r#"db.run("CREATE TABLE t(n)")
on("resource_stopping",function() db.run("INSERT INTO t VALUES(8)") end)"#,
            )
            .unwrap();
        session.activate();
        assert!(running.fire("resource_stopping", &[]).is_empty());
        session.stop();
        flush(&engine);
        assert!(!tmp.0.join("db/broken.db").exists());
        let count: i64 = Connection::open(tmp.0.join("db/ok.db"))
            .unwrap()
            .query_row("SELECT n FROM t", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 8);
    }
    #[test]
    fn limits_and_corrupt_file() {
        let tmp = Scratch::new();
        fs::create_dir(tmp.0.join("db")).unwrap();
        let file = tmp.0.join("db/broken.db");
        let bytes = [71u8; 512];
        fs::write(&file, bytes).unwrap();
        let engine = Engine::new(tmp.0.clone(), Settings::default());
        assert!(read(&engine, "broken", "SELECT 1").is_err());
        assert_eq!(fs::read(file).unwrap(), bytes);
        for sql in [
            "ATTACH ':memory:' AS other",
            "VACUUM INTO ':memory:'",
            "PRAGMA journal_mode",
            "UPDATE sqlite_master SET sql=NULL",
        ] {
            assert!(
                submit(&engine, "a", &[("run", sql)])
                    .recv()
                    .unwrap()
                    .is_err()
            );
        }
        assert!(submit(&engine,"a",&[("all","WITH RECURSIVE x(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM x WHERE i<1001) SELECT i FROM x")]).recv().unwrap().err().unwrap().contains("too many rows"));
        flush(&engine);
    }
    #[test]
    fn slow_file_does_not_hold_another_worker() {
        let tmp = Scratch::new();
        let engine = Engine::new(
            tmp.0.clone(),
            Settings {
                run_ms: 200,
                ..Default::default()
            },
        );
        let slow = submit(
            &engine,
            "a",
            &[(
                "scalar",
                "WITH RECURSIVE x(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM x WHERE i<10000000) SELECT SUM(i) FROM x",
            )],
        );
        assert!(read(&engine, "b", "SELECT 1").is_ok());
        let why = slow
            .recv_timeout(Duration::from_secs(3))
            .unwrap()
            .err()
            .unwrap();
        assert!(why.contains("interrupted") || why.contains("timeout"));
        flush(&engine);
    }
    #[test]
    fn confirmed_commit_survives_abrupt_child_exit() {
        const CHILD: &str = "SIXM_DB_TEST_CHILD_DIR";
        if let Some(dir) = std::env::var_os(CHILD) {
            let engine = Engine::new(PathBuf::from(dir), Settings::default());
            submit(
                &engine,
                "a",
                &[
                    ("run", "CREATE TABLE t(n)"),
                    ("run", "INSERT INTO t VALUES(42)"),
                ],
            )
            .recv()
            .unwrap()
            .unwrap();
            std::process::exit(0); // Intentionally skip every destructor, including SQLite close.
        }
        let tmp = Scratch::new();
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "database::regression::confirmed_commit_survives_abrupt_child_exit",
            ])
            .env(CHILD, &tmp.0)
            .status()
            .unwrap();
        assert!(result.success());
        let engine = Engine::new(tmp.0.clone(), Settings::default());
        assert!(matches!(
            read(&engine, "a", "SELECT n FROM t"),
            Ok(Answer::Scalar(SqlValue::Integer(42)))
        ));
        flush(&engine);
    }
    #[test]
    fn ported_resource() {
        let tmp = Scratch::new();
        let engine = Engine::new(tmp.0.clone(), Settings::default());
        let vm = vm("wallet");
        vm.set("SERVER", true).unwrap();
        let session = engine.bind(&vm).unwrap();
        vm.enable_fivem(&Default::default()).unwrap();
        vm.load("mysql", include_str!("../mysql.luau")).unwrap();
        let fixture = r#"
db.run("CREATE TABLE money(id INTEGER PRIMARY KEY, note TEXT, extra TEXT, cash INTEGER)")
MySQL.ready(function()
    local text = "O'Neil: ä 🎮"
    assert(MySQL.insert.await("INSERT INTO money VALUES(?,?,?,?)", {1,text,nil,"9007199254740993"}) == 1)
    local row = MySQL.single.await("SELECT * FROM money WHERE id=? UNION ALL SELECT * FROM money", {1})
    assert(row.note == text and row.extra == nil and row.cash == "9007199254740993")
    assert(MySQL.scalar.await("SELECT 3 AS a,4 AS a UNION ALL SELECT 8,9")==3)
    CreateThread(function()
        assert(MySQL.update.await("UPDATE money SET cash=5 WHERE id=?", {1})==1)
        assert(MySQL.transaction.await({"UPDATE money SET cash=cash+2"}))
        MySQL.execute("SELECT cash FROM money",function(rows)
            assert(rows[1].cash==7)
            exports.oxmysql:execute("SELECT cash FROM money",function(result)
                assert(result[1].cash==7)
                db.run("UPDATE money SET cash=8")
            end)
        end)
    end)
end)
"#;
        let dir = tmp.0.join("wallet");
        fs::create_dir(&dir).unwrap();
        fs::write(
            dir.join("fxmanifest.lua"),
            r#"server_script "@oxmysql/lib/MySQL.lua"
server_script "server.lua""#,
        )
        .unwrap();
        fs::write(dir.join("server.lua"), fixture).unwrap();
        let scripts = crate::resources::database_fixture(&dir).unwrap();
        assert_eq!(scripts, vec!["server.lua"]);
        for name in scripts {
            vm.load_fivem(&name, &fs::read_to_string(dir.join(&name)).unwrap())
                .unwrap();
        }
        session.activate();
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until {
            let errors = vm.tick();
            assert!(errors.is_empty(), "{errors:?}");
            session.pump_until(&vm, until).unwrap();
            if session.queue.borrow().is_empty()
                && matches!(
                    read(&engine, "wallet", "SELECT cash FROM money"),
                    Ok(Answer::Scalar(SqlValue::Integer(8)))
                )
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(matches!(
            read(&engine, "wallet", "SELECT cash FROM money"),
            Ok(Answer::Scalar(SqlValue::Integer(8)))
        ));
        flush(&engine);
    }
}
