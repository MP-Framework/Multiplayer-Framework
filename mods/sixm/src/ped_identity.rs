//! Ped identity decisions: never substitute the observer's avatar.
pub(super) fn avatar(
    announced: u64,
    known: Option<u64>,
    valid: impl FnOnce(u64) -> bool,
) -> Option<u64> {
    if announced == 0 {
        return known.filter(|v| *v != 0);
    }
    valid(announced).then_some(announced)
}
/// A live GUID is not proof that its current model still belongs to our
/// binding. Never manipulate a mismatched handle, even if the peer is still
/// advertising the same model as before. Zero is an unavailable model read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Bound { Keep, Wait, Forget, Retire }
pub(super) fn bound(cached: u64, advertised: u64, live: Option<u64>, local: bool) -> Bound {
    if local { return Bound::Forget; }
    match live {
        None | Some(0) => Bound::Wait,
        Some(v) if v != cached => Bound::Forget,
        Some(_) if cached != advertised => Bound::Retire,
        Some(_) => Bound::Keep,
    }
}
pub(crate) fn original_share(
    tag: u32,
    known_replica: bool,
    pending_model: u64,
    pending_pos: [f32; 3],
    model: u64,
    pos: [f32; 3],
) -> bool {
    // Reliable Share/announcement uses the same finite f32 coordinates.
    // Incoming datagram movement is stored separately and cannot redefine a pending share.
    !known_replica && tag != 0 && pending_model != 0 && pending_model == model && pending_pos == pos
}
/// A single closest-handle pre-sample is insufficient: B can move nearer
/// than A while the title is creating C. Compare complete full-GUID sets.
pub(super) fn new_handles<'a>(before: &'a std::collections::HashSet<larp_mod_api::Guid>, after: impl Iterator<Item=larp_mod_api::Guid>+'a) -> impl Iterator<Item=larp_mod_api::Guid>+'a {
    after.filter(move |g| !before.contains(g))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn closer_preexisting_actor_cannot_be_bound_as_async_player_spawn() {
        use larp_mod_api::Guid;
        let a=Guid{low:7,high:1}; let b=Guid{low:7,high:2}; let spawned=Guid{low:7,high:3};
        let baseline=[a,b].into_iter().collect();
        assert_eq!(new_handles(&baseline,[b,a].into_iter()).count(),0);
        assert_eq!(new_handles(&baseline,[b,a,spawned].into_iter()).collect::<Vec<_>>(), vec![spawned]);
    }
    #[test]
    fn bound_player_rechecks_full_model_and_never_mutates_foreign_ped() {
        let model = 0xdead_beef_1234_5678;
        let other = 0x1111_1111_1234_5678;
        assert_eq!(bound(model,model,Some(model),false),Bound::Keep);
        assert_eq!(bound(model,model,Some(other),false),Bound::Forget);
        assert_eq!(bound(model,other,Some(other),false),Bound::Forget);
        assert_eq!(bound(model,other,Some(model),false),Bound::Retire);
        assert_eq!(bound(model,model,None,false),Bound::Wait);
        assert_eq!(bound(model,other,Some(0),false),Bound::Wait);
        assert_eq!(bound(model,model,Some(model),true),Bound::Forget);
    }
    #[test]
    fn unknown_appearance_waits_and_retries() {
        assert_eq!(avatar(0, None, |_| false), None);
        assert_eq!(avatar(0, Some(77), |_| false), Some(77));
        assert_eq!(avatar(901, Some(77), |_| false), None);
        assert_eq!(avatar(901, Some(77), |_| true), Some(901));
    }
    #[test]
    fn colliding_creation_tags_do_not_replace_known_peds() {
        let p = [1., 2., 3.];
        assert!(!original_share(1, true, 7, p, 7, p));
        assert!(!original_share(1, false, 8, p, 7, p));
        assert!(!original_share(1, false, 7, [1., 3., 2.], 7, p));
        assert!(!original_share(0, false, 7, p, 7, p));
        assert!(original_share(1, false, 7, p, 7, p));
    }
}
