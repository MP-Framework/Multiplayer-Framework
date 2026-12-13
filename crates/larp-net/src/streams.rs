//! Passive binary content only. No filesystem path ever goes in a request.
use std::{collections::{BTreeMap, BTreeSet}, fs, io::{self, Read}, path::{Path, PathBuf},
    sync::{Arc, Mutex}, time::{Duration, Instant, SystemTime}};
use ring::digest::{Context, SHA256};
use tokio::time::timeout;
use crate::{Error, tls};
mod cache;
pub use cache::Downloads;

const COUNT: usize = 1024;
const MAX: u64 = 2_000_000_000;
const TOTAL: u64 = 16_000_000_000;
const CHUNK: usize = 16384;
const DEADLINE: Duration = Duration::from_secs(45);

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Row { resource: String, path: String, size: u64, hash: String, required: bool }

pub fn reserved(p: &str) -> bool {
    p.split(['/', '\\']).find(|s| !s.is_empty() && *s != ".")
        .is_some_and(|s| s.trim_end_matches([' ', '.']).eq_ignore_ascii_case("stream"))
}

fn component(s: &str) -> bool {
    let stem = s.split('.').next().unwrap_or("").to_ascii_uppercase();
    !stem.is_empty() && !s.ends_with('.') && s.len() <= 80 &&
        s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)) &&
        !matches!(stem.as_str(), "CON"|"PRN"|"AUX"|"NUL") &&
        !(stem.len()==4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.as_bytes()[3].is_ascii_digit())
}

fn allowed(p: &str) -> bool {
    p.len() <= 180 && p.split('/').count() <= 8 && p.split('/').all(component)
        && matches!(p.to_ascii_lowercase().rsplit('.').next(), Some("ydr"|"yft"|"ytd"|"ydd"|"ymap"|"ytyp"|"ybn"))
        && p.rsplit('/').next().is_some_and(|s| s.matches('.').count()==1)
}

fn validate(rows: &[Row]) -> Result<u64, String> {
    if rows.len() > COUNT { return Err("too many stream files".into()); }
    let mut paths = BTreeSet::new();
    let mut sizes = BTreeMap::new();
    let mut total = 0;
    for r in rows {
        if !component(&r.resource) || r.resource.contains('.') || !allowed(&r.path) ||
            !paths.insert((r.resource.to_ascii_lowercase(), r.path.to_ascii_lowercase())) ||
            r.hash.len()!=64 || !r.hash.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()) ||
            !(1..=MAX).contains(&r.size) || sizes.insert(&r.hash,r.size).is_some_and(|n| n!=r.size) {
            return Err("invalid stream catalogue".into());
        }
        total += r.size;
        if total > TOTAL { return Err("stream size limit".into()); }
    }
    Ok(total)
}

fn plain(p: &Path) -> io::Result<fs::Metadata> {
    let m = fs::symlink_metadata(p)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 { return Err(io::Error::other("reparse point")); }
    }
    if !m.is_dir() && !m.is_file() { return Err(io::Error::other("not regular")); }
    Ok(m)
}

fn digest(file: fs::File, size: u64) -> io::Result<String> {
    let mut h = Context::new(&SHA256);
    let mut bytes = [0; CHUNK];
    let mut f = file.take(size+1);
    loop {
        let n = f.read(&mut bytes)?;
        if n==0 { break; }
        h.update(&bytes[..n]);
    }
    if f.limit()!=1 { return Err(io::Error::other("wrong length")); }
    Ok(tls::hex(h.finish().as_ref()))
}

#[derive(Clone)]
struct Source { root: PathBuf, row: Row, modified: SystemTime }
impl Source {
    fn open(&self) -> io::Result<fs::File> {
        plain(&self.root)?;
        let mut p = self.root.join("stream");
        plain(&p)?;
        for c in self.row.path.split('/') { p.push(c); plain(&p)?; }
        let f = fs::File::open(p)?;
        let m = f.metadata()?;
        if !m.is_file() || m.len()!=self.row.size || m.modified()?!=self.modified {
            return Err(io::Error::other("restart resource"));
        }
        Ok(f)
    }
}

pub struct Files(Vec<Source>);
pub struct Publication(Option<Arc<Offer>>,Option<Arc<Offer>>);
pub(crate) struct Offer {
    pub json: String,
    files: Vec<Source>,
    required: bool,
}

#[derive(Default)]
pub struct Store {
    current: Mutex<Option<Arc<Offer>>>,
    rates: Mutex<(u32,u32)>,
    global: Pace,
    active: Mutex<BTreeMap<(usize,u16),String>>,
    joining: Mutex<BTreeSet<String>>,
}
impl Store {
    pub fn scan(&self, name: &str, dir: &Path, enabled: bool, required: bool) -> Result<Files,String> {
        let old = self.current.lock().unwrap().clone();
        let mut files = Vec::new();
        let root = dir.join("stream");
        if enabled && root.try_exists().map_err(|e| e.to_string())? {
            plain(dir).map_err(|e| e.to_string())?;
            let mut todo = vec![root.clone()];
            let mut total = 0;
            let mut entries = 0;
            let mut walk = || -> io::Result<()> {
                while let Some(folder) = todo.pop() {
                    plain(&folder)?;
                    for entry in fs::read_dir(folder)? {
                        entries += 1;
                        if entries > COUNT*2 { return Err(io::Error::other("too many entries")); }
                        let p = entry?.path();
                        let part = p.strip_prefix(&root).map_err(io::Error::other)?;
                        let path = part.to_str().filter(|s| s.is_ascii()).ok_or(io::Error::other("non ASCII"))?
                            .replace(std::path::MAIN_SEPARATOR,"/");
                        let m = plain(&p)?;
                        if m.is_dir() && path.split('/').count()<8 && path.split('/').all(component) {
                            todo.push(p);
                            continue;
                        }
                        let size = m.len();
                        if !m.is_file() || !allowed(&path) || !(1..=MAX).contains(&size) ||
                            files.len()>=COUNT || total+size>TOTAL { return Err(io::Error::other("invalid stream file or limit")); }
                        total += size;
                        let modified = m.modified()?;
                        let mut src = Source { root: dir.into(), modified, row: Row {
                            resource: name.into(), path, required, size, hash: String::new()
                        }};
                        src.row.hash = match old.as_ref().and_then(|o| o.files.iter().find(|s|
                            s.root==dir && s.row.path==src.row.path && s.modified==modified && s.row.size==size)) {
                            Some(s) => s.row.hash.clone(),
                            None => digest(src.open()?,size)?,
                        };
                        files.push(src);
                    }
                }
                Ok(())
            };
            walk().map_err(|e| format!("stream: {e}"))?;
        }
        if required && files.is_empty() { return Err("missing required stream".into()); }
        Ok(Files(files))
    }

    pub fn preflight(&self, name: &str, Files(mut files): Files) -> Result<Publication,String> {
        let current = self.current.lock().unwrap().clone();
        if let Some(old) = &current {
            files.extend(old.files.iter().filter(|f| f.row.resource!=name).cloned());
        }
        files.sort_by(|a,b| (&a.row.resource,&a.row.path).cmp(&(&b.row.resource,&b.row.path)));
        let rows: Vec<_> = files.iter().map(|f| f.row.clone()).collect();
        validate(&rows)?;
        let json = serde_json::to_string(&rows).map_err(|e| e.to_string())?;
        if current.as_ref().is_some_and(|o| o.json==json &&
            o.files.iter().zip(&files).all(|(x,y)| x.modified==y.modified && x.root==y.root)) { return Ok(Publication(current.clone(),current)); }
        let required = rows.iter().any(|r| r.required);
        let next = (!files.is_empty()).then(|| Arc::new(Offer { json,files,required }));
        Ok(Publication(current,next))
    }
    pub fn publish(&self, Publication(previous,next):Publication)->Result<(),String> {
        let mut current=self.current.lock().unwrap();
        if previous.as_ref().map(Arc::as_ptr)!=current.as_ref().map(Arc::as_ptr) {
            return Err("catalogue changed during resource start".into());
        }
        *current=next;
        Ok(())
    }
    pub fn remove(&self, name: &str) {
        if let Ok(change)=self.preflight(name,Files(Vec::new())) { let _=self.publish(change); }
    }
    pub fn rates(&self, rates: (u32,u32)) { *self.rates.lock().unwrap() = rates; }
    pub fn status(&self) -> String {
        let a = self.active.lock().unwrap();
        format!("{} downloads: {}",a.len(),a.values().cloned().collect::<Vec<_>>().join(", "))
    }
    pub(crate) fn offer(&self, capable: bool) -> Option<Arc<Offer>> {
        if !capable { return None; }
        self.current.lock().unwrap().clone()
    }
    pub(crate) fn admission(&self,expected:&Option<Arc<Offer>>)
        ->Result<std::sync::MutexGuard<'_,Option<Arc<Offer>>>,String> {
        let current=self.current.lock().unwrap();
        if current.as_ref().map(Arc::as_ptr)!=expected.as_ref().map(Arc::as_ptr) {
            return Err("stream catalogue changed; reconnect".into());
        }
        Ok(current)
    }
    fn live(&self,o:&Arc<Offer>) -> bool {
        self.current.lock().unwrap().as_ref().is_some_and(|x| Arc::ptr_eq(x,o))
    }
}

// At most two tasks per player, 128 total. Queue only eligible peers.
// No reservation for a cancelled wait, and no I/O while holding either clock.
#[derive(Default)]
struct Pace(tokio::sync::Mutex<Option<Instant>>);
fn quantum((player,server):(u32,u32))->usize {
    CHUNK.min((player.max(1) as usize).saturating_mul(1024))
        .min((server.max(1) as usize).saturating_mul(128))
}
fn cost(n:usize,rate:u32)->Duration {
    Duration::from_secs_f64(n as f64 / (1024.0 * rate.max(1) as f64))
}
async fn reserve(peer:&Pace, global:&Pace, rates:(u32,u32), bytes:usize) {
    let mut p=peer.0.lock().await;
    if let Some(next)=*p && next>Instant::now() { tokio::time::sleep_until(next.into()).await; }
    let mut g=global.0.lock().await;
    if let Some(next)=*g && next>Instant::now() { tokio::time::sleep_until(next.into()).await; }
    let now=Instant::now();
    *p=Some(now+cost(bytes,rates.0));
    *g=Some(now+cost(bytes,rates.1));
}

pub(crate) struct Serving(tokio::task::JoinHandle<()>);
impl Drop for Serving { fn drop(&mut self) { self.0.abort(); } }
struct Joining(Arc<Store>,String);
impl Drop for Joining { fn drop(&mut self) { self.0.joining.lock().unwrap().remove(&self.1); } }
struct Active(Arc<Store>,(usize,u16));
impl Drop for Active { fn drop(&mut self) { self.0.active.lock().unwrap().remove(&self.1); } }

impl Store {
    pub(crate) async fn begin(self:&Arc<Self>, conn:&quinn::Connection, recv:&mut quinn::RecvStream,
        offer:Arc<Offer>, key:&str) -> Result<Serving,Error> {
        let busy = || Error::Refused("stream session unavailable".into());
        let _joining = if offer.required {
            let mut j = self.joining.lock().unwrap();
            if j.len()>=32 || !j.insert(key.into()) { return Err(busy()); }
            Some(Joining(self.clone(),key.into()))
        } else { None };
        let (store,c,o) = (self.clone(),conn.clone(),offer.clone());
        let label = key.chars().take(12).collect::<String>();
        let serving = Serving(tokio::spawn(async move {
            let peer = Arc::new(Pace::default());
            let mut jobs = tokio::task::JoinSet::new();
            for _ in 0..o.files.len() {
                if jobs.len()>=2 { let _=jobs.join_next().await; }
                let Ok((mut send,mut request)) = c.accept_bi().await else { break };
                let (store,o,peer,label,id) = (store.clone(),o.clone(),peer.clone(),label.clone(),c.stable_id());
                jobs.spawn(async move {
                    let _ = send.set_priority(-2);
                    let Ok(Ok(buf)) = timeout(DEADLINE,request.read_to_end(10)).await else { return };
                    if buf.len()!=10 || !store.live(&o) { return; }
                    let i = u16::from_be_bytes([buf[0],buf[1]]);
                    let mut at = u64::from_be_bytes(buf[2..].try_into().unwrap());
                    let Some(s) = o.files.get(i as usize).cloned() else { return };
                    let size = s.row.size;
                    if at>=size { return; }
                    {
                        let mut a=store.active.lock().unwrap();
                        if a.len()>=128 || a.contains_key(&(id,i)) { return; }
                        a.insert((id,i),format!("{label} {}/{}",s.row.resource,s.row.path));
                    }
                    let _active = Active(store.clone(),(id,i));
                    let Ok(Ok(mut f)) = tokio::task::spawn_blocking(move || {
                        use std::io::Seek;
                        let mut f=s.open()?;
                        f.seek(io::SeekFrom::Start(at))?;
                        Ok::<_,io::Error>(f)
                    }).await else { return };
                    let mut buf=vec![0;CHUNK];
                    while at<size {
                        let rates = *store.rates.lock().unwrap();
                        let n = quantum(rates).min((size-at) as usize);
                        reserve(&peer,&store.global,rates,n).await;
                        if !store.live(&o) { return; }
                        let Ok(Ok(pair))=tokio::task::spawn_blocking(move || {
                            f.read_exact(&mut buf[..n])?;
                            Ok::<_,io::Error>((f,buf))
                        }).await else { return };
                        (f,buf)=pair;
                        if !matches!(timeout(DEADLINE,send.write_all(&buf[..n])).await,Ok(Ok(()))) { return; }
                        at+=n as u64;
                    }
                    if send.finish().is_ok() { let _=timeout(DEADLINE,send.stopped()).await; }
                });
            }
            while jobs.join_next().await.is_some() {}
        }));
        if offer.required {
            let mut ready=[0];
            if !matches!(timeout(Duration::from_secs(86400),recv.read_exact(&mut ready)).await,Ok(Ok(())))
                || ready!=[1] { return Err(busy()); }
        }
        Ok(serving)
    }
}

#[cfg(test)]
mod checks {
    use super::*;
    #[test]
    fn data_only_and_bounded() {
        for bad in ["../a.ytd","/a.ytd","x\\a.ytd","con.ytd","a.exe","a.lua.ytd","x:y.ydr","a//b.yft"] {
            assert!(!allowed(bad));
        }
        let mut r=Row { resource:"map".into(),path:"data/one.ydr".into(),size:MAX,
            hash:"0".repeat(64), required:false };
        assert!(validate(&[r.clone()]).is_ok());
        assert!(validate(&vec![r.clone();COUNT+1]).is_err());
        r.size+=1;
        assert!(validate(&[r]).is_err());
    }
    #[test]
    fn old_peers_get_nothing_even_if_required() {
        let store=Store::default();
        *store.current.lock().unwrap()=Some(Arc::new(Offer {json:"[]".into(),files:vec![],required:true}));
        assert!(store.offer(false).is_none());
        assert!(store.offer(true).is_some());
        assert!(store.admission(&None).is_err());
        let snapshot=store.offer(true);
        assert!(store.admission(&snapshot).is_ok());
        *store.current.lock().unwrap()=None;
        assert!(store.admission(&snapshot).is_err());
    }
    #[test]
    fn slow_reader_budget_stays_below_timeout() {
        for rates in [(1,1),(1,512),(512,1),(512,4096)] {
            let n=quantum(rates);
            let wait=cost(n,rates.0)+128*cost(n,rates.1);
            assert!(wait*2<DEADLINE);
        }
    }

    #[tokio::test]
    async fn a_pending_peer_does_not_claim_global_credit() {
        let (peer,global)=(Pace::default(),Pace::default());
        *peer.0.lock().await=Some(Instant::now()+Duration::from_secs(10));
        assert!(timeout(Duration::from_millis(10),reserve(&peer,&global,(1,1),128)).await.is_err());
        assert!(global.0.try_lock().unwrap().is_none());
        assert!(peer.0.try_lock().is_ok());
    }
}
