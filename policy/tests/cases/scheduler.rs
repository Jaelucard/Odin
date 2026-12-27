use super::*;

#[derive(Default)]
struct FakeClock(u64);

impl FakeClock {
    fn advance(&mut self, ms: u64) {
        self.0 += ms;
    }

    fn pump(&self, policy: &mut Policy, pressure: Pressure) -> Batch {
        policy.pump(self.0, pressure)
    }
}

fn queue(count: usize) -> Policy {
    let mut policy = Policy::new(true);
    for i in 0..count {
        policy.enqueue(open(i), Navigation::Get).unwrap();
    }
    policy
}

fn succeed(policy: &mut Policy, batch: Batch) {
    for command in batch.starts {
        policy.finish(&event(&command, Outcome::Succeeded));
    }
}

#[test]
fn four_concurrent_eight_unseen_then_expire_from_start_time() {
    let mut policy = queue(38);
    let mut clock = FakeClock::default();
    let first = clock.pump(&mut policy, Pressure::Normal);
    assert_eq!(first.starts, (0..4).map(open).collect::<Vec<_>>());
    assert!(clock.pump(&mut policy, Pressure::Normal).starts.is_empty());
    clock.advance(30);
    succeed(&mut policy, first);
    let second = clock.pump(&mut policy, Pressure::Warning);
    assert_eq!(second.starts, (4..8).map(open).collect::<Vec<_>>());
    // Even with three free loader slots there are eight unseen pages.
    for command in &second.starts[..3] {
        policy.finish(&event(command, Outcome::Succeeded));
    }
    let blocked = clock.pump(&mut policy, Pressure::Normal);
    assert!(blocked.starts.is_empty());
    assert_eq!(blocked.wake_at_ms, Some(600_000));
    policy.finish(&event(&second.starts[3], Outcome::Succeeded));
    clock.advance(599_969);
    assert!(clock.pump(&mut policy, Pressure::Normal).starts.is_empty());
    clock.advance(1);
    let third = clock.pump(&mut policy, Pressure::Normal);
    assert_eq!(third.starts, (8..12).map(open).collect::<Vec<_>>());
    assert_eq!(third.wake_at_ms, Some(600_030));
    succeed(&mut policy, third);
    // Clock rollback cannot extend an already elapsed allowance.
    assert!(policy.pump(0, Pressure::Normal).starts.is_empty());
    clock.advance(30);
    assert_eq!(
        clock.pump(&mut policy, Pressure::Normal).starts,
        (12..16).map(open).collect::<Vec<_>>()
    );
}

#[test]
fn critical_pressure_preserves_the_deadline_and_selection_bypasses_it_once() {
    let mut policy = queue(8);
    let mut clock = FakeClock(10);
    assert_eq!(
        clock.pump(&mut policy, Pressure::Critical),
        Batch {
            starts: vec![],
            wake_at_ms: Some(5_010)
        }
    );
    clock.advance(4_999);
    assert_eq!(
        clock.pump(&mut policy, Pressure::Critical).wake_at_ms,
        Some(5_010)
    );
    assert_eq!(policy.select(&key(6), 2), None);
    assert_eq!(policy.select(&key(6), 1), Some(open(6)));
    assert_eq!(policy.select(&key(6), 1), None);
    policy.forget(&key(0), 1);
    clock.advance(1);
    assert_eq!(
        clock.pump(&mut policy, Pressure::Critical).wake_at_ms,
        Some(10_010)
    );
    clock.advance(5_000);
    let batch = clock.pump(&mut policy, Pressure::Normal);
    assert_eq!(batch.starts, (1..5).map(open).collect::<Vec<_>>());
    succeed(&mut policy, batch);
    assert_eq!(
        clock.pump(&mut policy, Pressure::Normal).starts,
        [open(5), open(7)]
    );
    assert_eq!(
        clock.pump(&mut policy, Pressure::Critical),
        Batch::default()
    );
}

#[test]
fn stale_events_never_free_slots_or_double_start_a_page() {
    let mut policy = queue(12);
    assert!(matches!(
        policy.enqueue(open(1), Navigation::Get),
        Err(Error::Conflict)
    ));
    let mut wrong_kind = open(13);
    wrong_kind.kind = Kind::Restore;
    assert!(matches!(
        policy.enqueue(wrong_kind, Navigation::Get),
        Err(Error::UnsafeNavigation)
    ));
    assert_eq!(policy.pump(0, Pressure::Normal).starts.len(), 4);
    for outcome in [Outcome::Started, Outcome::Updated] {
        policy.finish(&event(&open(0), outcome));
    }
    let mut stale = open(0);
    stale.generation += 1;
    policy.finish(&event(&stale, Outcome::Succeeded));
    policy.forget(&key(0), 2);
    assert!(policy.pump(1, Pressure::Normal).starts.is_empty());
    // A hung request loses its unseen credit, but is still one concurrent load.
    assert!(policy.pump(600_001, Pressure::Normal).starts.is_empty());
    policy.finish(&event(&open(0), Outcome::Failed));
    policy.finish(&event(&open(1), Outcome::Unsupported));
    assert_eq!(
        policy.pump(600_002, Pressure::Normal).starts,
        [open(4), open(5)]
    );
    assert_eq!(policy.select(&key(2), 1), None);
    policy.finish(&event(&open(2), Outcome::Succeeded));
    assert_eq!(policy.pump(600_003, Pressure::Normal).starts, [open(6)]);
}

#[test]
fn seen_tabs_release_ahead_capacity_and_late_failures_do_not() {
    let mut policy = queue(10);
    for i in 0..2 {
        let batch = policy.pump(i, Pressure::Normal);
        succeed(&mut policy, batch);
    }
    policy.finish(&event(&open(0), Outcome::Failed));
    assert!(policy.pump(3, Pressure::Normal).starts.is_empty());
    assert_eq!(policy.select(&key(0), 1), None);
    assert_eq!(policy.pump(4, Pressure::Normal).starts, [open(8)]);
    policy.forget(&key(2), 1);
    assert_eq!(policy.pump(5, Pressure::Normal).starts, [open(9)]);
}

#[test]
fn disabling_bypasses_throttling_without_reissuing_a_start() {
    assert!(!Policy::default().enabled());
    let mut policy = queue(24);
    let first = policy.pump(100, Pressure::Normal);
    assert_eq!(first.starts.len(), 4);
    policy.set_enabled(false);
    let pass = policy.pump(101, Pressure::Critical);
    assert_eq!(pass.starts, (4..24).map(open).collect::<Vec<_>>());
    assert_eq!(pass.wake_at_ms, None);
    policy.set_enabled(true);
    assert_eq!(policy.pump(102, Pressure::Normal), Batch::default());
}
