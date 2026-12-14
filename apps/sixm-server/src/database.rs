//! Resource-local SQLite. Worker owns every SQLite handle, VM owns every callback.
use std::{collections::BTreeMap, path::{Path, PathBuf}, sync::{Arc, atomic::{AtomicBool,Ordering}, mpsc}, time::{Duration, Instant}, cell::RefCell, rc::Rc};
use rusqlite::{Connection, hooks::{AuthAction as A, AuthContext, Authorization}, types::Value as V};

use mlua::{Value, Function, Table};
use sixm_script::Vm;
type R<T> = Result<T,String>;
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(default,deny_unknown_fields)]
pub struct Settings {
    pub enabled:bool, rows:usize, bytes:usize, sql:usize, values:usize, statements:usize,
    run_ms:u64, wait_ms:u64, open:usize, file_bytes:u64, groups:BTreeMap<String,Vec<String>>,
}
impl Default for Settings {
    fn default()->Self { Self {enabled:true,rows:1000,bytes:1<<20,sql:16384,values:250,statements:64,
        run_ms:2000,wait_ms:5000,open:64,file_bytes:1<<30,groups:Default::default()} }
}
fn name_ok(s:&str)->bool {
    !s.is_empty() && s.len()<=96 && s.bytes().all(|c|c.is_ascii_lowercase()||c.is_ascii_digit()||b"_-".contains(&c))
    && !matches!(s,"con"|"aux"|"prn"|"nul") && !(s.len()==4 && (s.starts_with("com")||s.starts_with("lpt")) && s.as_bytes()[3].is_ascii_digit())
}
impl Settings {
    fn file(&self,name:&str)->R<String>{
        if !self.enabled {return Err("database disabled".into())}
        if !name_ok(name){return Err("use a lowercase resource name for the database".into())}
        let mut file=None;
        for (g,members) in &self.groups {
            if !name_ok(g){return Err("bad database group".into())}
            if members.iter().any(|s|s==name) && file.replace(g).is_some(){return Err("multiple database groups".into())}
        }
        // Group names cannot collide with existing private files.
        Ok(file.map_or_else(||format!("{name}.db"),|g|format!("group.{g}.db")))
    }
}
fn authorize(c:AuthContext<'_>)->Authorization {
    let allowed=match c.action {
        A::Select | A::Recursive => true,
        A::CreateTable{..}|A::DropTable{..}|A::CreateIndex{..}|A::DropIndex{..}
        |A::Insert{..}|A::Update{..}|A::Delete{..}|A::Read{..}|A::Reindex{..} =>
            c.database_name==Some("main") || (c.database_name==Some("temp") && matches!(c.action,A::Read{table_name:"sqlite_temp_master",..}|A::Update{table_name:"sqlite_temp_master",..})),
        A::AlterTable{database_name,..}=>database_name=="main",
        A::Pragma{pragma_name,..}=>matches!(pragma_name.to_ascii_lowercase().as_str(),"table_info"|"index_list"),
        A::Function{function_name}=> !matches!(function_name.to_ascii_lowercase().as_str(),"load_extension"|"readfile"|"writefile"|"fts3_tokenizer"),
        _=>false,
    };
    if allowed {Authorization::Allow} else {Authorization::Deny}
}
struct Query { kind:String, sql:String, params:BTreeMap<String,V> }
enum Answer { Committed, Count(i64), Rows(Vec<Vec<(String,V)>>), One(Option<Vec<(String,V)>>), Scalar(V) }
struct Ticket { transaction:bool, at:Instant, alive:Arc<AtomicBool>, file:String, queries:Vec<Query>, reply:mpsc::Sender<R<Answer>> }
fn no_link(p:&Path)->R<()> {
    match p.symlink_metadata() {
        Ok(m)=>{
            #[cfg(windows)] {
                use std::os::windows::fs::MetadataExt;
                if m.file_attributes()&0x400!=0 {return Err("database reparse point".into())}
            }
            if m.file_type().is_symlink(){return Err("database link".into())}
            Ok(())
        },
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Ok(()),
        _=>Err("database metadata unavailable".into()),
    }
}
fn err(e:rusqlite::Error)->String {
    match e.sqlite_extended_error_code().map(|n|n&255){
        Some(11|26)=>"database corrupt: preserve file and journal for owner".into(),
        Some(13)=>"database disk or quota full".into(),
        Some(23)=>"database action not permitted".into(),
        Some(19)=>"database constraint failed".into(),
        Some(9)=>"database interrupted".into(),
        _=>"database error: check statement, bindings and file".into()
    }
}
fn harden(db:&Connection)->R<()> {
    // SAFETY: owned handle on this worker, no prepared statements or concurrent calls.
    let mut enabled:i32=1;
    if unsafe {rusqlite::ffi::sqlite3_db_config(db.handle(),1005,0i32,&mut enabled as *mut i32)} != rusqlite::ffi::SQLITE_OK || enabled!=0 {return Err("extension lock unavailable".into())}
    db.set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_DEFENSIVE,true).map_err(err)?;
    Ok(())
}
fn perform(root:&Path,c:&Settings,t:&Ticket)->R<Answer>{
    if !t.alive.load(Ordering::Acquire)||t.at.elapsed().as_millis()>c.wait_ms as u128{return Err("database queue expired".into())}
    let dir=root.join("db"); no_link(root)?; no_link(&dir)?;
    std::fs::create_dir_all(&dir).map_err(|_|"cannot create database folder")?;
    for suffix in ["","-journal","-wal","-shm"] { no_link(&dir.join(format!("{}{suffix}",t.file)))?; }
    use rusqlite::OpenFlags as F;
    let mut db=Connection::open_with_flags(dir.join(&t.file),F::SQLITE_OPEN_READ_WRITE|F::SQLITE_OPEN_CREATE|F::SQLITE_OPEN_NO_MUTEX|F::SQLITE_OPEN_NOFOLLOW).map_err(err)?;
    harden(&db)?;
    db.busy_timeout(Duration::ZERO).map_err(err)?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA temp_store=MEMORY; PRAGMA foreign_keys=ON; PRAGMA journal_mode=DELETE; PRAGMA synchronous=EXTRA").map_err(err)?;
    let page:u64=db.query_row("PRAGMA page_size",[],|r|r.get(0)).map_err(err)?;
    let max=c.file_bytes/page;
    let actual:u64=db.query_row(&format!("PRAGMA max_page_count={max}"),[],|r|r.get(0)).map_err(err)?;
    if actual>max || actual==0{return Err("database file limit".into())}
    use rusqlite::limits::Limit::*;
    db.set_limit(SQLITE_LIMIT_VARIABLE_NUMBER,c.values.min(32766) as i32).map_err(err)?;
    db.set_limit(SQLITE_LIMIT_LENGTH,c.bytes.min(16<<20) as i32).map_err(err)?;
    db.set_limit(SQLITE_LIMIT_COLUMN,128).map_err(err)?;
    db.set_limit(SQLITE_LIMIT_EXPR_DEPTH,64).map_err(err)?;
    db.set_limit(SQLITE_LIMIT_ATTACHED,0).map_err(err)?;
    db.execute_batch("BEGIN IMMEDIATE").map_err(err)?;
    db.authorizer(Some(authorize)).map_err(err)?;
    let mut result=Answer::Count(0);
    for q in &t.queries {
        let live=t.alive.clone(); let start=Instant::now(); let run=Duration::from_millis(c.run_ms);
        db.progress_handler(500,Some(move|| !live.load(Ordering::Acquire)||start.elapsed()>=run)).map_err(err)?;
        result=execute(&db,c,q)?;
        if start.elapsed()>=run{return Err("database query timeout".into())}
    }
    db.progress_handler(0,None::<fn()->bool>).map_err(err)?;
    db.authorizer(None::<fn(AuthContext<'_>)->Authorization>).map_err(err)?;
        // Linearization point: stop swaps false; a successful RMW wins permission
    // to complete just this commit. The single worker orders subsequent requests.
    if t.alive.compare_exchange(true,true,Ordering::AcqRel,Ordering::Acquire).is_err(){return Err("resource stopped".into())}
    db.execute_batch("COMMIT").map_err(|_|"database commit outcome unknown; reconcile before retry")?;
    Ok(if t.transaction{Answer::Committed}else{result})
}
fn execute(db:&Connection,c:&Settings,q:&Query)->R<Answer>{
    // 0.43 prepare_with_flags itself rejects nonempty statement tails.
    let mut stmt=db.prepare_with_flags(&q.sql,rusqlite::PrepFlags::SQLITE_PREPARE_NO_VTAB).map_err(err)?;
    let n=stmt.parameter_count();
    if n!=q.params.len(){return Err("database parameter count".into())}
    for i in 1..=n {
        let key=stmt.parameter_name(i).map_or_else(||i.to_string(),|s|s.trim_start_matches(['@',':']).to_owned());
        stmt.raw_bind_parameter(i,q.params.get(&key).ok_or("missing database parameter")?).map_err(err)?;
    }
    let flexible=matches!(q.kind.as_str(),"query"|"prepare"|"rawExecute");
    if matches!(q.kind.as_str(),"run"|"insert") || (flexible && stmt.column_count()==0){
        let changed=stmt.raw_execute().map_err(err)?;
        if flexible {return Ok(Answer::One(Some(vec![("affectedRows".into(),V::Integer(changed as i64)),("insertId".into(),V::Integer(db.last_insert_rowid()))])))}
        return Ok(Answer::Count(if q.kind=="insert" && changed==1 {db.last_insert_rowid()}else{changed as i64}))
    }
    if !stmt.readonly()||stmt.column_count()==0{return Err("use db.run for writes".into())}
    let names:Vec<_>=stmt.column_names().into_iter().map(String::from).collect();
    if q.kind=="scalar" && names.len()!=1{return Err("scalar expects one column".into())}
    let mut rows=stmt.raw_query(); let mut out=vec![]; let mut left=c.bytes;
    while let Some(row)=rows.next().map_err(err)? {
        if out.len()>=c.rows || (!out.is_empty() && q.kind!="all" && !flexible){return Err("too many rows".into())}
        let mut line=vec![];
        for (i,name) in names.iter().enumerate() {
            let v:V=row.get(i).map_err(err)?;
            let len=match &v { V::Blob(_)=>return Err("no blobs".into()), V::Text(s)=>s.len(), _=>8 };
            left=left.checked_sub(len+name.len()+8).ok_or("answer too large")?;
            line.push((name.clone(),v));
        }
        out.push(line);
    }
    Ok(match q.kind.as_str() {
        "scalar"=>Answer::Scalar(out.pop().and_then(|mut r|r.pop()).map_or(V::Null,|(_,v)|v)),
        "prepare" if out.len()==1 && names.len()==1=>Answer::Scalar(out.pop().unwrap().pop().unwrap().1),
        "prepare" if out.len()<=1=>Answer::One(out.pop()),
        "one"=>Answer::One(out.pop()), _=>Answer::Rows(out)
    })
}
fn arg(v:Value)->R<V>{
    Ok(match v {
        Value::Integer(i)=>V::Integer(i as i64), Value::Number(n) if n.is_finite()=>V::Real(n),
        Value::Boolean(b)=>V::Integer(b as i64), Value::String(s)=>V::Text(s.to_str().map_err(|_|"expected UTF-8")?.to_string()),
        Value::LightUserData(p) if p.0.is_null()=>V::Null, _=>return Err("unsupported parameter".into()),
    })
}
fn query(kind:&str,sql:String,values:Option<Table>,c:&Settings)->R<Query>{
    if sql.len()>c.sql||sql.contains('\0'){return Err("SQL too long or includes NUL".into())}
    let mut params=BTreeMap::new(); let mut bytes=c.bytes;
    if let Some(t)=values {
        for entry in t.pairs::<Value,Value>(){
            if params.len()>=c.values{return Err("too many parameters".into())}
            let (k,v)=entry.map_err(|_|"bad parameter")?;
            let k=match k {
                Value::Integer(n) if n>0=>n.to_string(),
                Value::Number(n) if n>0. && n.fract()==0.=>n.to_string(),
                Value::String(s)=>s.to_str().map_err(|_|"bad key")?.trim_start_matches(['@',':']).to_string(),
                _=>return Err("bad parameter key".into()),
            };
            let v=arg(v)?;
            bytes=bytes.checked_sub(k.len()+match &v {V::Text(s)=>s.len(),_=>8}).ok_or("parameters too large")?;
            if params.insert(k,v).is_some(){return Err("ambiguous parameter".into())}
        }
    }
    Ok(Query{kind:kind.into(),sql,params})
}
fn value(lua:&mlua::Lua,v:V)->mlua::Result<Value>{
    Ok(match v {
        V::Integer(i) if i.unsigned_abs()>(1<<53)-1=>Value::String(lua.create_string(i.to_string())?),
        V::Integer(i)=>Value::Number(i as f64),V::Real(n)=>Value::Number(n),V::Text(s)=>Value::String(lua.create_string(s)?),
        _=>Value::NULL,
    })
}
fn render(lua:&mlua::Lua,a:Answer)->mlua::Result<Value>{
    let row=|r:Vec<(String,V)>|->mlua::Result<Value>{
        let t=lua.create_table()?;
        for(k,v)in r{t.raw_set(k,value(lua,v)?)?}
        Ok(Value::Table(t))
    };
    match a {
        Answer::Committed=>Ok(Value::Boolean(true)),
        Answer::Rows(rows)=>{
            let t=lua.create_table()?;
            for r in rows {t.raw_push(row(r)?)?}
            Ok(Value::Table(t))
        }
        Answer::One(Some(r))=>row(r), Answer::One(None)=>Ok(Value::Nil),
        Answer::Count(i)=>value(lua,V::Integer(i)), Answer::Scalar(v)=>value(lua,v),
    }
}
enum Work { Request(Ticket), Fence(mpsc::Sender<()>) }
pub struct Engine { closing:Arc<AtomicBool>, tx:mpsc::SyncSender<Work>, settings:Arc<Settings> }
fn transaction(input:Value,c:&Settings)->R<Vec<Query>>{
    let Value::Table(list)=input else{return Err("expected a transaction list".into())};
    let n=list.raw_len();
    if n==0||n>c.statements||list.clone().pairs::<Value,Value>().take(n+1).count()!=n{return Err("invalid or oversized transaction".into())}
    let mut out=Vec::new(); let mut left=c.bytes;
    for i in 1..=n{
        let item=list.raw_get::<Value>(i).map_err(|_|"bad statement")?;
        let (sql,args)=match item{
            Value::String(s)=>(s.to_str().map_err(|_|"invalid SQL")?.to_string(),None),
            Value::Table(t)=>{
                let sql=t.raw_get::<Option<String>>("query").map_err(|_|"expected query")?
                    .or_else(||t.raw_get(1).ok()).ok_or("missing SQL")?;
                let args=t.raw_get::<Option<Table>>("values").map_err(|_|"expected parameters")?
                    .or(t.raw_get::<Option<Table>>(2).map_err(|_|"expected parameters")?);
                (sql,args)
            },
            _=>return Err("expected statement".into())
        };
        let q=query("run",sql,args,c)?;
        left=left.checked_sub(q.sql.len()+q.params.iter().map(|(k,v)|k.len()+match v{V::Text(s)=>s.len(),_=>8}).sum::<usize>()).ok_or("transaction too large")?;
        out.push(q);
    }
    Ok(out)
}
type Queue=Rc<RefCell<std::collections::VecDeque<(bool,Function,mpsc::Receiver<R<Answer>>)>>>;
pub struct Session { live:Arc<AtomicBool>, queue:Queue }
impl Session {
    pub fn activate(&self){self.live.store(true,Ordering::Release)}
    pub fn stop(&self){self.live.store(false,Ordering::Release); self.queue.borrow_mut().clear()}
    pub fn pump(&self,vm:&Vm)->R<()>{
        let (batch,cb,result)={
            let mut q=self.queue.borrow_mut();
            let Some((_,_,rx))=q.front() else{return Ok(())};
            let result=match rx.try_recv(){
                Ok(v)=>v, Err(mpsc::TryRecvError::Empty)=>return Ok(()),
                Err(_)=>Err("database worker gone".into()),
            };
            let (batch,cb,_)=q.pop_front().unwrap(); (batch,cb,result)
        };
        vm.guarded(||match result.and_then(|a|render(vm.lua(),a).map_err(|_|"answer exceeds VM memory".into())) {
            Ok(v)=>cb.call::<()>((v,Value::Nil)), Err(e)=>cb.call::<()>((if batch{Value::Boolean(false)}else{Value::Nil},e)),
        })
    }
}
impl Drop for Session {fn drop(&mut self){self.stop()}}
impl Engine {
    pub fn new(root:PathBuf,settings:Settings)->Self{
        let mut quarantined=std::collections::HashSet::<String>::new();
        let (tx,rx)=mpsc::sync_channel(128);
        let settings=Arc::new(settings);
        let c=settings.clone();
        std::thread::spawn(move||while let Ok(work)=rx.recv(){
            match work {
                Work::Request(t)=>{
                    let result=if quarantined.contains(&t.file){Err("database quarantined until restart".into())}else{perform(&root,&c,&t)};
                    if result.as_ref().is_err_and(|e|e.starts_with("database corrupt")||e.starts_with("database commit")){
                        eprintln!("database {}: stopped, preserve file and journal before recovery",t.file);
                        quarantined.insert(t.file.clone());
                    }
                    let _=t.reply.send(result);
                }
                Work::Fence(done)=>{let _=done.send(());}
            }
        });
        Self{tx,settings,closing:Arc::new(AtomicBool::new(false))}
    }
    pub fn settle(&self,done:mpsc::Sender<()>){
        self.closing.store(true,Ordering::Release);
        let tx=self.tx.clone();
        std::thread::spawn(move||{let _=tx.send(Work::Fence(done));});
    }
    pub fn bind(&self,vm:&Vm)->R<Session>{
        let session=Session{live:Arc::new(AtomicBool::new(false)),queue:Default::default()};
        vm.api("db").raw_set("NULL",Value::NULL).map_err(|e|e.to_string())?;
        for key in ["run","insert","scalar","one","all","transaction","mysql_run","mysql_insert","mysql_scalar","mysql_one","mysql_query","mysql_prepare","mysql_rawExecute","mysql_transaction"]{
            let kind=key.strip_prefix("mysql_").unwrap_or(key);
            let batch=kind=="transaction";
            let (tx,alive,queue,c)=(self.tx.clone(),session.live.clone(),session.queue.clone(),self.settings.clone());
            let file=c.file(vm.name());
            let closing=self.closing.clone();
            vm.function("db",key,move|_,(input,args,cb):(Value,Value,Option<Function>)|{
                let (args,cb)=match (args,cb){
                    (Value::Function(f),None)=>(None,f),
                    (Value::Table(t),Some(f))=>(Some(t),f),
                    (Value::Nil,Some(f))=>(None,f),
                    (_,Some(f))=>return f.call::<()>((if batch{Value::Boolean(false)}else{Value::Nil},"expected parameter table")),
                    _=>return Err(mlua::Error::runtime("database callback required")),
                };
                let submit=||->R<_>{
                    if closing.load(Ordering::Acquire)||!alive.load(Ordering::Acquire){return Err("database requires a started resource".into())}
                    if queue.borrow().len()>=c.open{return Err("database busy".into())}
                    let (reply,rx)=mpsc::channel();
                    let queries=if batch {transaction(input,&c)?}else{
                        let Value::String(sql)=input else{return Err("expected SQL string".into())};
                        vec![query(kind,sql.to_str().map_err(|_|"invalid SQL")?.to_string(),args,&c)?]
                    };
                    let ticket=Ticket{transaction:batch,at:Instant::now(),alive:alive.clone(),file:file.clone()?,queries,reply};
                    tx.try_send(Work::Request(ticket)).map_err(|_|"database queue full")?;
                    Ok(rx)
                };
                match submit(){
                    Ok(rx)=>{queue.borrow_mut().push_back((batch,cb,rx));Ok(())},
                    Err(e)=>cb.call::<()>((if batch{Value::Boolean(false)}else{Value::Nil},e))
                }
            })?;
        }
        vm.database_budget()?;
        vm.load("db-await",include_str!("database.luau"))?;
        Ok(session)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_and_groups(){
        let mut c=Settings::default();
        assert!(c.file("../a").is_err());
        assert_ne!(c.file("a"),c.file("b"));
        c.groups.insert("group".into(),vec!["a".into(),"b".into()]);
        assert_eq!(c.file("a"),c.file("b")); assert_ne!(c.file("a"),c.file("group"));
    }
    #[test]
    fn closed_engine_seals_new_calls(){
        let db=Engine::new(PathBuf::new(),Settings::default());
        let (tx,rx)=mpsc::channel();
        db.settle(tx);
        assert!(db.closing.load(Ordering::Acquire));
        assert!(rx.recv_timeout(Duration::from_secs(2)).is_ok());
    }
    #[test]
    fn ordinary_sql_is_bounded(){
        let mut d=Connection::open_in_memory().unwrap();
        harden(&d).unwrap();
        d.authorizer(Some(authorize)).unwrap();
        let q=|s:&str,kind:&str| execute(&d,&Settings{rows:1,..Default::default()},&query(kind,s.into(),None,&Settings::default()).unwrap());
        q("create table notes(id integer primary key, body text)","run").unwrap();
        assert!(q("insert into notes values(1,'x'); delete from notes","run").is_err());
        q("insert into notes values(1,'x')","insert").unwrap();
        assert!(q("select * from notes union all select * from notes","all").is_err());
        assert!(q("pragma writable_schema=on","run").is_err());
        assert!(q("select load_extension(NULL)","scalar").is_err());
        assert!(q("begin","run").is_err());
        assert!(matches!(q("select sum(id) from notes","scalar"),Ok(Answer::Scalar(V::Integer(1)))));
    }
}

#[cfg(test)]
mod transaction_tests {
    use super::*;
    #[test]
    fn mysql_names_installed(){
        let vm=Vm::new("garage",sixm_script::Limits::SERVER, |_|{}).unwrap();
        let db=Engine::new(PathBuf::new(),Settings::default());
        let _s=db.bind(&vm).unwrap();
        vm.load("mysql",include_str!("mysql.luau")).unwrap();
        vm.load("probe","assert(MySQL.Async.fetchAll and MySQL.Sync.insert and MySQL.query.await); local calls=0; MySQL.transaction(false,function(ok) assert(ok==false); calls+=1 end); assert(calls==1)").unwrap();
    }
    #[test]
    fn invalid_batch_rejected_before_execution(){
        let lua=mlua::Lua::new();
        for s in ["{}", "{true}", "{[2]='DELETE FROM t'}", "{{query='UPDATE t SET x=1'},false}"] {
            let list=lua.load(format!("return {s}")).eval::<Value>().unwrap();
            assert!(transaction(list,&Settings::default()).is_err());
        }
    }
}
