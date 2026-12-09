//! A missing reply cannot prove that a synced ped is ready for a new task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Condition {
    Present,
    DeadOrDying,
    Ragdoll,
    Falling,
    GettingUp,
}
const CHECKS: [(Condition, bool); 5] = [
    (Condition::Present, true),
    (Condition::DeadOrDying, false),
    (Condition::Ragdoll, false),
    (Condition::Falling, false),
    (Condition::GettingUp, false),
];

pub(super) fn ready(mut ask: impl FnMut(Condition) -> Option<bool>) -> bool {
    CHECKS.into_iter().all(|(condition, expected)| ask(condition) == Some(expected))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_fully_confirmed_peds_are_tasked() {
        assert!(ready(|c| Some(c == Condition::Present)));
        for (missing, _) in CHECKS {
            assert!(!ready(|c| (c != missing).then_some(c == Condition::Present)));
        }
    }

    #[test]
    fn confirmed_blockers_stop_before_later_checks() {
        for (index, (blocked, expected)) in CHECKS.into_iter().enumerate() {
            let mut calls = Vec::new();
            assert!(!ready(|c| {
                calls.push(c);
                Some(if c == blocked { !expected } else { c == Condition::Present })
            }));
            assert_eq!(calls.len(), index + 1);
        }
    }
}
