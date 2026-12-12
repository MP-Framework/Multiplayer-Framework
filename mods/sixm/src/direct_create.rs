//! Direct creation groundwork. The engine adapter stays off until its ABI and
//! receipt lifetime are proved. The existing spawn path remains authoritative.

const ENTRY_BYTES: [(&str, usize, [u8; 16]); 10] = [
    ("vehicle submit", 0x4abe250, [0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x81, 0xEC, 0x68, 0x08, 0x00, 0x00, 0xC5, 0x78, 0x29, 0xBC]),
    ("vehicle queue prepare", 0x4ab8920, [0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0x90, 0x00, 0x00, 0x00, 0xC5, 0x78, 0x29]),
    ("vehicle queue wrapper", 0x7920b0, [0x48, 0x81, 0xEC, 0x88, 0x00, 0x00, 0x00, 0xC4, 0xC1, 0x7C, 0x10, 0x01, 0x4C, 0x8D, 0x4C, 0x24]),
    ("vehicle queue copy", 0x12ba500, [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x38]),
    ("vehicle success dispatch", 0x2e7e900, [0x48, 0x8B, 0x01, 0x89, 0xD1, 0x4C, 0x89, 0xC2, 0x48, 0xFF, 0xE0, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC]),
    ("vehicle other dispatch", 0x6127e0, [0x48, 0x89, 0xC8, 0x89, 0xD1, 0x48, 0xFF, 0x20, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC]),
    ("ped params", 0x9ac2e0, [0x56, 0x57, 0x48, 0x83, 0xEC, 0x38, 0xC5, 0xF8, 0x29, 0x74, 0x24, 0x20, 0x31, 0xFF, 0x48, 0x89]),
    ("ped factory", 0x3b6a750, [0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x30, 0x80, 0x79, 0x08, 0x22, 0x48, 0x89, 0xCE, 0x75, 0x4A]),
    ("ped register", 0xcb5900, [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x38, 0x48, 0x85, 0xC9, 0x0F]),
    ("script handle", 0x1fbbac0, [0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0xC5, 0xF8, 0x57, 0xC0, 0x44, 0x89, 0xC3, 0x48, 0x89]),
];

pub(crate) fn report(m: &larp_mod_api::Mod) {
    let mismatched: Vec<_> = ENTRY_BYTES.iter()
        .filter(|(_, rva, bytes)| !crate::pool::matches_code(*rva, bytes))
        .map(|(name, _, _)| *name)
        .collect();
    if mismatched.is_empty() {
        m.log("direct create: entry bytes matched; legacy mode (context and receipt not proved)");
    } else {
        m.log(&format!("direct create: legacy mode; entry mismatch: {}", mismatched.join(", ")));
    }
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Ticket {
    epoch: u64,
    serial: u64,
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Outcome {
    /// The matching request returned an engine-owned identity receipt.
    Created,
    /// An engine terminal status guarantees there is no entity to collect.
    NoEntity,
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Action {
    Ignore,
    Adopt,
    Retire,
    Retry,
    Discard,
}

#[allow(dead_code)]
#[derive(Default)]
struct Gate {
    next: u64,
    pending: Option<(Ticket, bool)>,
}

#[allow(dead_code)]
impl Gate {
    // A timeout or lost receiver does not free the engine's in-flight slot.
    fn begin(&mut self, epoch: u64) -> Option<Ticket> {
        if self.pending.is_some() {
            return None;
        }
        self.next = self.next.checked_add(1)?;
        let ticket = Ticket { epoch, serial: self.next };
        self.pending = Some((ticket, false));
        Some(ticket)
    }

    fn abandon(&mut self, ticket: Ticket) {
        if let Some((active, abandoned)) = self.pending.as_mut() {
            if *active == ticket {
                *abandoned = true;
            }
        }
    }

    fn complete(&mut self, ticket: Ticket, epoch: u64, outcome: Outcome) -> Action {
        let Some((active, abandoned)) = self.pending else { return Action::Ignore };
        if active != ticket {
            return Action::Ignore;
        }
        self.pending = None;
        match (outcome, abandoned || ticket.epoch != epoch) {
            (Outcome::Created, false) => Action::Adopt,
            (Outcome::Created, true) => Action::Retire,
            (Outcome::NoEntity, false) => Action::Retry,
            (Outcome::NoEntity, true) => Action::Discard,
        }
    }

    fn drained(&self) -> bool {
        self.pending.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_abandoned_request_keeps_its_permit_and_retires_a_late_receipt() {
        let mut g = Gate::default();
        let a = g.begin(7).unwrap();
        g.abandon(a);
        assert!(!g.drained());
        assert_eq!(g.begin(7), None);
        assert_eq!(g.complete(a, 7, Outcome::Created), Action::Retire);
        assert!(g.drained());
    }

    #[test]
    fn duplicate_and_prior_epoch_receipts_cannot_bind_a_replacement() {
        let mut g = Gate::default();
        let a = g.begin(7).unwrap();
        assert_eq!(g.complete(a, 8, Outcome::Created), Action::Retire);
        let b = g.begin(8).unwrap();
        assert_eq!(g.complete(a, 8, Outcome::Created), Action::Ignore);
        assert!(!g.drained());
        assert_eq!(g.complete(b, 8, Outcome::Created), Action::Adopt);
    }

    #[test]
    fn only_a_proven_terminal_failure_permits_a_retry_on_a_live_target() {
        let mut g = Gate::default();
        let a = g.begin(7).unwrap();
        assert_eq!(g.complete(a, 7, Outcome::NoEntity), Action::Retry);
        let b = g.begin(7).unwrap();
        g.abandon(b);
        assert_eq!(g.complete(b, 7, Outcome::NoEntity), Action::Discard);
    }

    #[test]
    fn serial_wrap_is_fail_closed() {
        let mut g = Gate { next: u64::MAX, pending: None };
        assert_eq!(g.begin(7), None);
        assert!(g.drained());
    }
}
