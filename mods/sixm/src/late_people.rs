use super::*;

#[derive(Clone)]
struct Request {
    owner: u64,
    model: u64,
    at: Vector3,
    before: std::collections::HashSet<Guid>,
    since: Instant,
}
impl Request {
    fn fits(&self, g: Guid, model: u64, at: Vector3) -> bool {
        self.model == model && !self.before.contains(&g)
            && ped_spawn_distance(self.at, at).is_some_and(|(d,_)| d < FIND_RADIUS)
    }
}
static LATE: Mutex<Vec<Request>> = Mutex::new(Vec::new());
static NEXT: Mutex<Option<Instant>> = Mutex::new(None);
fn ledger() -> std::sync::MutexGuard<'static, Vec<Request>> {
    LATE.lock().unwrap_or_else(|e| e.into_inner())
}
pub(super) fn abandon(state: &mut PlayerSpawnProof, slot: Slot) {
    let Slot::Asked { model, at, since, .. } = slot else { return };
    if state.archived { return; }
    state.archived = true;
    let mut list = ledger();
    if list.len() == 32 { list.remove(0); }
    list.push(Request { owner: state.owner, model, at, since,
        before: std::mem::take(&mut state.before) });
}
pub(super) fn reserved(g: Guid, model: u64, at: Vector3) -> bool {
    ledger().iter().any(|r| r.since.elapsed() < Duration::from_secs(600) && r.fits(g,model,at))
}

#[derive(Debug,PartialEq)]
enum Action { Wait, Bind(u64), Retire }
// Every candidate is a plain person of the same model that we asked for at
// this spot, so it doesn't matter which of them a player gets: one each, and
// the rest go. Several requests of one player can all come true at once when
// the title makes people again. Owners that aren't there any more have left.
fn decide(owners: &[u64], unbound: &[u64]) -> Action {
    if owners.is_empty() { return Action::Wait; }
    owners.iter().find(|id| unbound.contains(id)).map_or(Action::Retire, |id| Action::Bind(*id))
}
fn foreign(g: Guid, local: Guid) -> bool {
    g != local && !is_puppet(g) && !crate::skin::is_own(g) && !crate::objects::is_object(g)
        && !crate::is_ours(g) && !crate::npcs::is_shared(g)
}
fn other_request(model: u64, at: Vector3) -> bool {
    if crate::state().made.iter().any(|r| matches!(r.kind, crate::Kind::Ped)
        && r.model == model && ped_spawn_sites_overlap(r.at,at)) { return true; }
    let all = puppets();
    all.by_object.values().any(|p| matches!(p.ped, Slot::Asked{model:m,at:a,..}
        if m == model && ped_spawn_sites_overlap(a,at)))
        || all.by_player.values().any(|p| model_swap::has_pending_at(p,model,at))
        || model_swap::orphan_pending_at(model,at)
}
pub(super) fn sweep(m: &Mod, now: Instant) -> Option<()> {
    let requests = {
        let mut next = NEXT.lock().unwrap_or_else(|e| e.into_inner());
        if next.is_some_and(|t| now < t) { return None; }
        *next = Some(now + Duration::from_secs(1));
        let mut list = ledger();
        list.retain(|r| now.saturating_duration_since(r.since) < Duration::from_secs(600));
        if list.is_empty() { return None; }
        list.clone()
    };
    let local = game::player_ped(m)?;
    // Include current probes when counting candidates, but never initiate
    // an action from an active baseline alone.
    let active: Vec<_> = puppets().by_player.values().filter_map(|p| {
        let Slot::Asked { model,at,since,.. } = p.ped else { return None };
        (!p.player_spawn.archived).then(|| Request { owner:p.player_spawn.owner,
            model,at,since,before:p.player_spawn.before.clone() })
    }).collect();
    let mut matches = Vec::new();
    // Finish the entire read before acting: an unreadable handle could be
    // another candidate for the same player.
    for g in crate::pool::ped_snapshot()? {
        if requests.iter().chain(&active).all(|r| r.before.contains(&g)) || !foreign(g,local) { continue; }
        let model = world::model_of(m,g).filter(|&v| v != 0)?;
        if !requests.iter().chain(&active).any(|r| r.model == model) { continue; }
        let at = game::coords(m,g)?;
        if !at.distance(at).is_finite() { return None; }
        let mut owners: Vec<_> = requests.iter().filter(|r| r.fits(g,model,at)).map(|r| r.owner).collect();
        let late = !owners.is_empty();
        for r in &active {
            if r.fits(g,model,at) || (late && r.model == model
                && ped_spawn_distance(r.at,at).is_some_and(|(d,_)| d < FIND_RADIUS)) {
                owners.push(r.owner);
            }
        }
        if owners.is_empty() || !is_script_spawn(m,g)? { continue; }
        if !world::existence(m,g)? || other_request(model,at) { return None; }
        matches.push((g, model, at, owners, late));
    }
    let mut unbound = Vec::new();
    let mut bound = Vec::new();
    {
        let all = puppets();
        for p in all.by_player.values() {
            let id = p.player_spawn.owner;
            if !matches.iter().any(|(_,_,_,ids,_)| ids.contains(&id)) { continue; }
            if let Slot::Have { guid, model } = p.ped { bound.push((guid,model)); }
            else { unbound.push(id); }
        }
    }
    for (g,model) in bound {
        if !world::existence(m,g)? || world::model_of(m,g)? != model { return None; }
    }
    for (g, model, at, owners, late) in &matches {
        if !*late { continue; }
        if !foreign(*g,game::player_ped(m)?) || !world::existence(m,*g)?
            || world::model_of(m,*g)? != *model || !is_script_spawn(m,*g)?
            || game::coords(m,*g)?.distance(*at) != 0.0 || other_request(*model,*at) { continue; }
        match decide(owners,&unbound) {
            Action::Wait => {}
            Action::Retire => retire(m,*g),
            Action::Bind(id) => {
                {
                    let mut all = puppets();
                    let p = all.by_player.values_mut().find(|p| p.player_spawn.owner == id)?;
                    if p.ped.guid().is_some() || p.pending_swap.is_some()
                        || p.player_spawn.wanted != Some(*model) { continue; }
                    abandon(&mut p.player_spawn,p.ped);
                    p.ped = Slot::Have { guid: *g, model: *model };
                    p.player_spawn.retries = 0;
                    p.player_spawn.ambiguous = false;
                }
                unbound.retain(|one| *one != id);
                world::make_obedient(m,*g);
                ped_admission::matched();
            }
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn late_bodies_require_one_to_one_evidence() {
        let g = Guid { low: 1, high: 0 };
        let mut r = Request { owner: 1, model: 7, at: Vector3::new(0.,0.,0.),
            before: Default::default(), since: Instant::now() };
        assert!(r.fits(g,7,r.at));
        assert!(!r.fits(g,7,Vector3::new(20.,0.,0.)));
        assert!(!r.fits(g,8,r.at));
        r.before.insert(g);
        assert!(!r.fits(g,7,r.at));
        assert_eq!(decide(&[], &[1]), Action::Wait);
        assert_eq!(decide(&[1,1], &[1]), Action::Bind(1));
        assert_eq!(decide(&[1], &[]), Action::Retire);
        assert_eq!(decide(&[1,2], &[2]), Action::Bind(2));
        assert_eq!(decide(&[1,2], &[]), Action::Retire);
    }
    #[test]
    fn several_late_bodies_serve_everyone_once() {
        // Two players of one model side by side, five bodies at once.
        let mut unbound = vec![1,2];
        let mut gone = 0;
        let mut got = Vec::new();
        for owners in [vec![1,1],vec![1,2],vec![1],vec![2,1],vec![2]] {
            match decide(&owners,&unbound) {
                Action::Bind(id) => { got.push(id); unbound.retain(|one| *one != id); }
                Action::Retire => gone += 1,
                Action::Wait => panic!(),
            }
        }
        assert_eq!((got,gone),(vec![1,2],3));
    }
}
