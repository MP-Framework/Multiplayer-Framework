use std::sync::atomic::AtomicUsize;

// Hold the quota until both the worker ticket and undelivered VM result are gone.
// A reload inherits the previous resource counter while old writes finish.
struct Admission {
    global: Arc<AtomicUsize>,
    local: Arc<AtomicUsize>,
}
impl Drop for Admission {
    fn drop(&mut self) {
        self.global.fetch_sub(1, Ordering::AcqRel);
        self.local.fetch_sub(1, Ordering::AcqRel);
    }
}
fn reserve(counter: &AtomicUsize, limit: usize) -> bool {
    counter
        .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| (n < limit).then_some(n + 1))
        .is_ok()
}
struct WriteCount(Arc<AtomicUsize>);
impl Drop for WriteCount {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}
enum Work {
    Owner(owner::Job),
    Request(Ticket),
    Fence(mpsc::Sender<()>),
    #[cfg(test)]
    Block(mpsc::Sender<()>, mpsc::Receiver<()>),
}
pub struct Engine {
    gates: maintenance::Gates,
    pub pending_writes: Arc<AtomicUsize>,
    admitted: Arc<AtomicUsize>,
    quotas: std::sync::Mutex<BTreeMap<String, std::sync::Weak<AtomicUsize>>>,
    closing: Arc<AtomicBool>,
    tx: Vec<mpsc::Sender<Work>>,
    pub pending: Arc<std::sync::atomic::AtomicUsize>,
    settings: Arc<Settings>,
}
impl Engine {
    pub fn new(root: PathBuf, settings: Settings) -> Self {
        let pending = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let settings = Arc::new(settings);
        let mut tx = vec![];
        let closing = Arc::new(AtomicBool::new(false));
        for shard in 0..4 {
            let stopping = closing.clone();
            let (lane, rx) = mpsc::channel();
            tx.push(lane);
            let config = settings.clone();
            let root = root.clone();
            let count = pending.clone();
            std::thread::spawn(move || {
                let mut quarantined = std::collections::HashSet::<String>::new();
                let mut pool = BTreeMap::<String, (Instant, Connection)>::new();
                let mut next = Instant::now() + Duration::from_secs(60);
                let mut overdue = Vec::new();
                let mut imports = owner::Imports::default();
                loop {
                    let interval = next.saturating_duration_since(Instant::now());
                    let work = match rx.recv_timeout(interval) {
                        Ok(item) => Some(item),
                        Err(mpsc::RecvTimeoutError::Timeout) => None,
                        Err(_) => break,
                    };
                    if !stopping.load(Ordering::Acquire)
                        && config.enabled
                        && config.daily_backup
                        && !root.as_os_str().is_empty()
                    {
                        if Instant::now() >= next {
                            next = Instant::now() + Duration::from_secs(60);
                            if overdue.is_empty() {
                                match owner::schedule(&root, shard, work.is_none(), &stopping) {
                                    Ok(files) => overdue = files,
                                    Err(e) => eprintln!("db automatic backup: {e}"),
                                }
                            }
                        }
                        if let Some(file) = overdue.pop() {
                            owner::Job::daily(stopping.clone(), file).run(
                                shard,
                                &root,
                                &config,
                                &mut pool,
                                &mut quarantined,
                                &mut imports,
                            );
                            if !overdue.is_empty() {
                                next = Instant::now();
                            }
                        }
                    } else {
                        // Settings can disable the timer; never poll an expired deadline in a loop.
                        next = Instant::now() + Duration::from_secs(60);
                    }
                    let Some(work) = work else { continue };
                    match work {
                        Work::Owner(job) => {
                            job.run(shard, &root, &config, &mut pool, &mut quarantined, &mut imports)
                        }
                        Work::Request(ticket) => {
                            imports.poll(Some(&ticket.file), &mut quarantined, false);
                            let result = if quarantined.contains(&ticket.file) {
                                Err("database quarantined until restart".into())
                            } else if !ticket.transaction
                                && ticket
                                    .queries
                                    .iter()
                                    .all(|q| matches!(q.kind.as_str(), "all" | "one" | "scalar"))
                                && ticket.at.elapsed().as_millis() > config.wait_ms as u128
                            {
                                Err("read queue expired".into())
                            } else {
                                (|| -> DatabaseResult<Answer> {
                                    let mut db = if let Some((_, db)) = pool.remove(&ticket.file) {
                                        db
                                    } else {
                                        if pool.len() >= 8
                                            && let Some(old) =
                                                pool.iter().min_by_key(|(_, v)| v.0).map(|(k, _)| k.clone())
                                        {
                                            pool.remove(&old);
                                        }
                                        open(&root, &config, &ticket)?
                                    };
                                    let answer = perform(&mut db, &config, &ticket);
                                    if answer.is_ok() && db.is_autocommit() {
                                        pool.insert(ticket.file.clone(), (Instant::now(), db));
                                    } else {
                                        let _ = db.progress_handler(0, None::<fn() -> bool>);
                                        let _ = db.authorizer(None::<fn(AuthContext<'_>) -> Authorization>);
                                        if !db.is_autocommit() {
                                            let _ = db.execute_batch("ROLLBACK");
                                        }
                                        // Drop even after a successful rollback; never reuse uncertain state.
                                    }
                                    answer
                                })()
                            };
                            if result.as_ref().is_err_and(|e| {
                                e.starts_with("database corrupt") || e.starts_with("database commit")
                            }) {
                                eprintln!(
                                    "database {}: quarantined until restart. Nothing deleted. Preserve the file and journal; verify storage, then restart the server",
                                    ticket.file
                                );
                                quarantined.insert(ticket.file.clone());
                            }
                            if let Err(reason) = &result {
                                eprintln!("database {}: {}", ticket.owner, reason);
                            }
                            let _ = ticket.reply.send(result);
                            count.fetch_sub(1, Ordering::AcqRel);
                        }
                        #[cfg(test)]
                        Work::Block(ack, gate) => {
                            imports.poll(None, &mut quarantined, true);
                            let _ = ack.send(());
                            let _ = gate.recv_timeout(Duration::from_secs(5));
                        }
                        Work::Fence(done) => {
                            imports.poll(None, &mut quarantined, true);
                            pool.clear();
                            let _ = done.send(());
                            break;
                        }
                    }
                }
            });
        }
        Self {
            pending_writes: Default::default(),
            admitted: Default::default(),
            gates: Default::default(),
            quotas: Default::default(),
            tx,
            settings,
            pending,
            closing,
        }
    }
    pub fn settle(&self, done: mpsc::Sender<()>) {
        self.closing.store(true, Ordering::Release);
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            for lane in tx {
                let (ack, wait) = mpsc::channel();
                if lane.send(Work::Fence(ack)).is_err() || wait.recv().is_err() {
                    return;
                }
            }
            let _ = done.send(());
        });
    }
}
