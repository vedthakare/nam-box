//! Contacts that bounce: plugs going in and out, and footswitches.

pub struct Jacks<const N: usize> {
    state: [bool; N],
    /// When each contact began to disagree with `state`.
    since: [Option<u32>; N],
    hold_ms: u32,
}

impl<const N: usize> Jacks<N> {
    /// A contact must hold still for `hold_ms` to count.
    pub const fn new(state: [bool; N], hold_ms: u32) -> Self {
        Self {
            state,
            since: [None; N],
            hold_ms,
        }
    }

    pub fn state(&self) -> [bool; N] {
        self.state
    }

    /// Returns a contact that changed. If several did, the others come from the next calls.
    pub fn update(&mut self, now_ms: u32, contacts: [bool; N]) -> Option<usize> {
        let mut changed = None;
        for (n, &contact) in contacts.iter().enumerate() {
            if contact == self.state[n] {
                self.since[n] = None;
                continue;
            }
            let since = *self.since[n].get_or_insert(now_ms);
            if changed.is_none() && now_ms.wrapping_sub(since) >= self.hold_ms {
                self.state[n] = contact;
                self.since[n] = None;
                changed = Some(n);
            }
        }
        changed
    }
}
