//! Servo sends document readiness and session history over different channels.
//! Neither signal alone confirms a navigation. A probe checks the active document
//! after both arrive, with a ticket invalidated by any subsequent document change.

/// Session restart only. A GET alone is insufficient since forms can use GET.
/// Match the single main request to a URL explicitly opened by the host.
#[derive(Default)]
pub struct GetIntent {
    requested: Option<String>,
    observed: Option<String>,
}

impl GetIntent {
    pub fn address(&mut self, url: &str) {
        self.requested = Some(url.to_owned());
        self.observed = None;
    }

    pub fn request(&mut self, method: &str, url: &str) {
        self.observed = self
            .requested
            .take()
            .filter(|u| method == "GET" && u == url);
    }

    pub fn matches(&self, url: &str) -> bool {
        self.observed.as_deref() == Some(url)
    }
}

#[test]
fn restart_requires_one_observed_get_from_the_address_field() {
    let url = "https://example.invalid/notes";
    let mut intent = GetIntent::default();
    intent.address(url);
    assert!(!intent.matches(url));
    intent.request("GET", url);
    assert!(intent.matches(url));
    assert!(!intent.matches("https://example.invalid/other"));
    intent.request("GET", url); // A subsequent form or script, even at the same address.
    assert!(!intent.matches(url));
    intent.address(url);
    intent.request("POST", url);
    assert!(!intent.matches(url));
    intent.address(url);
    intent.request("GET", "https://example.invalid/redirect");
    assert!(!intent.matches(url));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ticket {
    generation: u64,
    revision: u64,
}

/// A URL change invalidates a pending URL verification, but pushState and
/// fragment changes on a ready document must not discard the script's result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DocumentToken {
    generation: u64,
    load: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    Success(String),
    Updated,
    Failed(String),
}

#[derive(Debug, PartialEq, Eq)]
enum InputState {
    Waiting,
    Parsed,
    Checking,
    Interactive,
}

#[derive(Debug)]
pub struct Navigation {
    pub generation: u64,
    pub committed: Option<String>,
    restore_url: Option<String>,
    revision: u64,
    load: u64,
    complete: bool,
    waiting_for_traversal: bool,
    checking: bool,
    input: InputState,
    input_attempts: u16,
    checks_deferred: u16,
    followup: bool,
    result: Option<bool>,
}

impl Navigation {
    pub fn new(generation: u64, restore_url: Option<String>) -> Self {
        Self {
            generation,
            committed: None,
            restore_url,
            revision: 0,
            load: 0,
            complete: false,
            waiting_for_traversal: false,
            checking: false,
            input: InputState::Waiting,
            input_attempts: 0,
            checks_deferred: 0,
            followup: false,
            result: None,
        }
    }

    pub fn pending(&self) -> bool {
        self.result.is_none()
    }

    pub fn ready(&self) -> bool {
        self.result == Some(true)
    }

    pub fn restoring(&self) -> bool {
        self.restore_url.is_some()
    }

    pub fn body_available(&mut self) {
        if self.input == InputState::Waiting {
            self.input = InputState::Parsed;
        }
    }

    pub fn input_probe(&mut self) -> Option<Ticket> {
        if self.input != InputState::Parsed
            || self.input_attempts >= 600
            || self.committed.is_none()
            || !self.pending()
            || self.complete
            || self.restoring()
            || self.waiting_for_traversal
        {
            return None;
        }
        self.input = InputState::Checking;
        self.input_attempts += 1;
        Some(self.ticket())
    }

    pub fn confirm_input(&mut self, ticket: Ticket, url: &str) -> bool {
        if ticket != self.ticket() || self.input != InputState::Checking || !self.pending() {
            return false;
        }
        if !url.is_empty() && self.committed.as_deref() == Some(url) {
            self.input = InputState::Interactive;
            false
        } else {
            self.input = InputState::Parsed;
            !self.complete
        }
    }

    pub fn early_input(&self) -> bool {
        self.pending() && self.input == InputState::Interactive && !self.waiting_for_traversal
    }

    // An unavailable Back/Forward action still consumes the command generation.
    // The already-verified document remains interactive with that new stamp.
    pub fn advance(&mut self, generation: u64) -> bool {
        if self.pending() || generation <= self.generation {
            return false;
        }
        self.generation = generation;
        self.invalidate();
        true
    }

    pub fn ticket(&self) -> Ticket {
        Ticket {
            generation: self.generation,
            revision: self.revision,
        }
    }

    pub fn document_token(&self) -> DocumentToken {
        DocumentToken {
            generation: self.generation,
            load: self.load,
        }
    }

    fn invalidate(&mut self) {
        self.revision += 1;
        self.input_attempts = 0;
        self.checking = false;
        self.checks_deferred = 0;
    }

    pub fn started(&mut self) {
        self.load += 1;
        self.input = InputState::Waiting;
        // Links and script can replace a verified document without a host
        // command. Verify the new document before allowing input or release,
        // but never report a second success for the old command.
        if self.ready() {
            self.result = None;
            self.restore_url = None;
            self.followup = true;
        }
        self.invalidate();
        self.complete = false;
    }

    pub fn commit(&mut self, url: String) {
        if self.committed.as_ref() == Some(&url) {
            if self.complete || self.restoring() || self.waiting_for_traversal {
                self.invalidate();
            }
            return;
        }
        if self.input != InputState::Waiting {
            self.input = InputState::Parsed;
        }
        self.invalidate();
        self.committed = Some(url);
    }

    pub fn complete(&mut self) {
        self.complete = true;
    }

    pub fn wait_for_traversal(&mut self) {
        self.waiting_for_traversal = true;
    }

    pub fn traversed(&mut self, document_complete: bool) {
        self.waiting_for_traversal = false;
        // A traversal to a live history entry need not emit a new Complete.
        self.complete = document_complete;
    }

    pub fn probe(&mut self) -> Option<Ticket> {
        if !self.pending()
            || self.checking
            || self.waiting_for_traversal
            || !self.complete
            || self.committed.is_none()
        {
            return None;
        }
        self.checking = true;
        Some(self.ticket())
    }

    /// A load notification can precede the document's readyState transition.
    /// Retry the read on the same ticket only. Never repeat a navigation.
    pub fn wait_for_document(&mut self, ticket: Ticket) -> bool {
        if self.ticket() != ticket
            || !self.pending()
            || !self.checking
            || self.checks_deferred >= 360
        {
            return false;
        }
        self.checking = false;
        self.checks_deferred += 1;
        true
    }

    pub fn fail(&mut self, reason: impl Into<String>) -> Option<Verdict> {
        if !self.pending() {
            return None;
        }
        self.result = Some(false);
        Some(Verdict::Failed(reason.into()))
    }

    pub fn verify(&mut self, ticket: Ticket, result: Result<String, String>) -> Option<Verdict> {
        if ticket != self.ticket() || !self.pending() || !self.checking {
            return None;
        }
        let actual = match result {
            Ok(url) => url,
            Err(reason) => return self.fail(reason),
        };
        if self.committed.as_ref() != Some(&actual) {
            return self.fail("Document URL disagrees with Servo history");
        }
        if let Some(expected) = &self.restore_url {
            if *expected != actual {
                return self.fail("Restored page redirected. Keep the recovery record.");
            }
        }
        self.result = Some(true);
        if self.followup {
            Some(Verdict::Updated)
        } else {
            Some(Verdict::Success(actual))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = "http://127.0.0.1:8000/a?query=1";

    #[test]
    fn repeated_history_notifications_preserve_input_but_recheck_final_verification() {
        let mut nav = Navigation::new(3, None);
        nav.commit(PAGE.into());
        nav.body_available();
        let input = nav.input_probe().unwrap();
        nav.commit(PAGE.into());
        assert!(!nav.confirm_input(input, PAGE));
        for _ in 0..8 {
            nav.commit(PAGE.into());
            assert!(nav.early_input());
            assert!(!nav.ready());
            assert!(nav.input_probe().is_none());
        }
        nav.complete();
        let final_check = nav.probe().unwrap();
        nav.commit(PAGE.into());
        assert!(nav.early_input());
        assert!(nav.verify(final_check, Ok(PAGE.into())).is_none());
        let current = nav.probe().unwrap();
        assert!(matches!(
            nav.verify(current, Ok(PAGE.into())),
            Some(Verdict::Success(_))
        ));
    }

    #[test]
    fn same_address_replacement_needs_fresh_input_confirmation() {
        let mut nav = Navigation::new(4, None);
        nav.commit(PAGE.into());
        nav.body_available();
        let original = nav.input_probe().unwrap();
        nav.confirm_input(original, PAGE);
        assert!(nav.early_input());
        let token = nav.document_token();
        nav.started();
        nav.commit(PAGE.into());
        assert_ne!(nav.document_token(), token);
        assert!(!nav.early_input());
        assert!(nav.input_probe().is_none());
        nav.body_available();
        let replacement = nav.input_probe().unwrap();
        nav.confirm_input(original, PAGE);
        assert!(!nav.early_input());
        nav.confirm_input(replacement, PAGE);
        assert!(nav.early_input());
        nav.commit(format!("{PAGE}#other"));
        assert!(!nav.early_input());
    }

    #[test]
    fn long_running_parsers_do_not_poll_forever_or_use_final_verification_retries() {
        let mut nav = Navigation::new(3, None);
        nav.commit(PAGE.into());
        nav.body_available();
        for _ in 0..600 {
            let check = nav.input_probe().unwrap();
            assert!(nav.confirm_input(check, ""));
        }
        assert_eq!(nav.input_probe(), None);
        nav.complete();
        let final_check = nav.probe().unwrap();
        assert!(nav.wait_for_document(final_check));
        assert_eq!(nav.probe(), Some(final_check));
    }

    #[test]
    fn input_does_not_finish_a_load_or_authorize_restore() {
        let mut nav = Navigation::new(3, None);
        nav.body_available();
        assert_eq!(nav.input_probe(), None);
        nav.commit(PAGE.into());
        let first = nav.input_probe().unwrap();
        assert_eq!(nav.input_probe(), None);
        assert!(nav.confirm_input(first, ""));
        assert!(!nav.early_input());
        let next = nav.input_probe().unwrap();
        assert!(!nav.confirm_input(next, PAGE));
        assert!(nav.early_input());
        assert!(!nav.ready());
        assert_eq!(nav.probe(), None);
        nav.complete();
        let check = nav.probe().unwrap();
        assert!(nav.early_input());
        assert!(matches!(
            nav.verify(check, Ok(PAGE.into())),
            Some(Verdict::Success(_))
        ));
        assert!(nav.ready());
        assert!(!nav.early_input());

        let mut restore = Navigation::new(1, Some(PAGE.into()));
        restore.commit(PAGE.into());
        restore.body_available();
        assert_eq!(restore.input_probe(), None);
        assert!(!restore.early_input());
    }

    #[test]
    fn stale_input_probes_cannot_target_a_replacement_or_failed_page() {
        let mut nav = Navigation::new(1, None);
        nav.commit(PAGE.into());
        nav.body_available();
        let stale = nav.input_probe().unwrap();
        nav.commit(format!("{PAGE}#updated"));
        let current = nav.input_probe().unwrap();
        assert!(!nav.confirm_input(stale, PAGE));
        assert!(!nav.early_input());
        assert!(nav.confirm_input(current, PAGE));
        let stale = nav.input_probe().unwrap();
        nav.started();
        assert_eq!(nav.input_probe(), None);
        nav.body_available();
        nav.commit(PAGE.into());
        let current = nav.input_probe().unwrap();
        assert!(!nav.confirm_input(stale, PAGE));
        assert!(!nav.early_input());
        assert!(!nav.confirm_input(current, PAGE));
        assert!(nav.early_input());
        nav.fail("stopped");
        assert!(!nav.early_input());
        assert_eq!(nav.input_probe(), None);
    }

    #[test]
    fn pending_traversals_hold_input_until_their_document_is_known() {
        let mut nav = Navigation::new(2, None);
        nav.wait_for_traversal();
        nav.commit(PAGE.into());
        nav.body_available();
        assert_eq!(nav.input_probe(), None);
        nav.traversed(false);
        let current = nav.input_probe().unwrap();
        assert!(!nav.confirm_input(current, PAGE));
        assert!(nav.early_input());
        nav.started();
        assert!(!nav.early_input());
    }

    #[test]
    fn wait_for_document_is_bounded_and_cannot_revive_old_probes() {
        let mut nav = Navigation::new(3, None);
        nav.commit(PAGE.into());
        nav.complete();
        let probe = nav.probe().unwrap();
        assert!(nav.wait_for_document(probe));
        assert!(!nav.wait_for_document(probe));
        nav.commit(format!("{PAGE}#next"));
        let current = nav.probe().unwrap();
        assert!(!nav.wait_for_document(probe));
        for _ in 0..360 {
            assert!(nav.wait_for_document(current));
            assert_eq!(Some(current), nav.probe());
        }
        assert!(!nav.wait_for_document(current));
        assert!(matches!(
            nav.verify(current, Err("incomplete".into())),
            Some(Verdict::Failed(_))
        ));
    }

    #[test]
    fn script_results_survive_same_document_routes_only() {
        let mut nav = Navigation::new(1, None);
        nav.commit(PAGE.into());
        nav.complete();
        let verification = nav.probe().unwrap();
        nav.verify(verification, Ok(PAGE.into()));
        let first = nav.document_token();
        nav.commit(format!("{PAGE}#stop"));
        assert_ne!(verification, nav.ticket());
        assert_eq!(first, nav.document_token());
        nav.started();
        nav.commit(PAGE.into());
        nav.complete();
        let probe = nav.probe().unwrap();
        nav.verify(probe, Ok(PAGE.into()));
        assert_ne!(first, nav.document_token());
        let next = nav.document_token();
        assert!(nav.advance(2));
        assert_ne!(next, nav.document_token());
    }

    #[test]
    fn readiness_and_commit_can_arrive_in_either_order() {
        for commit_first in [false, true] {
            let mut n = Navigation::new(1, None);
            if commit_first {
                n.commit(PAGE.into());
            } else {
                n.complete();
            }
            assert_eq!(n.probe(), None);
            if commit_first {
                n.complete();
            } else {
                n.commit(PAGE.into());
            }
            let ticket = n.probe().unwrap();
            assert_eq!(n.probe(), None);
            assert_eq!(
                n.verify(ticket, Ok(PAGE.into())),
                Some(Verdict::Success(PAGE.into()))
            );
            assert!(n.ready());
            assert_eq!(n.verify(ticket, Ok(PAGE.into())), None);
            assert_eq!(n.fail("late failure"), None);
        }
    }

    #[test]
    fn same_url_supersession_and_old_document_reply_cannot_finish_a_retry() {
        let mut n = Navigation::new(1, Some(PAGE.into()));
        n.commit(PAGE.into());
        n.complete();
        let first = n.probe().unwrap();
        let mut retry = Navigation::new(2, Some(PAGE.into()));
        retry.commit(PAGE.into());
        retry.complete();
        let second = retry.probe().unwrap();
        assert_eq!(retry.verify(first, Ok(PAGE.into())), None);
        retry.started();
        assert_eq!(retry.verify(second, Ok(PAGE.into())), None);
        assert_eq!(retry.probe(), None);
        retry.complete();
        let current = retry.probe().unwrap();
        assert_eq!(
            retry.verify(current, Ok(PAGE.into())),
            Some(Verdict::Success(PAGE.into()))
        );
    }

    #[test]
    fn redirects_report_actual_url_but_never_confirm_a_different_restore_target() {
        for restoring in [false, true] {
            let mut n = Navigation::new(7, restoring.then(|| PAGE.into()));
            let other = "http://127.0.0.1:8000/sign-in".to_string();
            n.commit(other.clone());
            n.complete();
            let ticket = n.probe().unwrap();
            let verdict = n.verify(ticket, Ok(other.clone())).unwrap();
            if restoring {
                assert!(matches!(verdict, Verdict::Failed(_)));
            } else {
                assert_eq!(verdict, Verdict::Success(other));
            }
            assert_eq!(n.ready(), !restoring);
        }
    }

    #[test]
    fn failed_document_and_mismatched_location_are_not_success() {
        for result in [Err("Network error".into()), Ok("about:blank".into())] {
            let mut n = Navigation::new(2, Some(PAGE.into()));
            n.complete();
            n.commit(PAGE.into());
            let ticket = n.probe().unwrap();
            assert!(matches!(n.verify(ticket, result), Some(Verdict::Failed(_))));
            assert!(!n.ready());
            assert!(!n.pending());
        }
    }

    #[test]
    fn live_traversal_waits_for_its_own_completion() {
        let mut n = Navigation::new(2, None);
        n.wait_for_traversal();
        n.commit(PAGE.into());
        n.complete();
        assert_eq!(n.probe(), None);
        n.traversed(false);
        assert_eq!(n.probe(), None);
        n.complete();
        assert!(n.probe().is_some());
        let mut cached = Navigation::new(3, None);
        cached.wait_for_traversal();
        cached.commit(PAGE.into());
        cached.traversed(true);
        assert!(cached.probe().is_some());
    }

    #[test]
    fn unavailable_traversal_keeps_ready_page_and_invalidates_old_javascript() {
        let mut nav = Navigation::new(1, None);
        assert!(!nav.restoring());
        assert!(!nav.advance(2));
        nav.commit(PAGE.into());
        nav.complete();
        let first = nav.probe().unwrap();
        nav.verify(first, Ok(PAGE.into()));
        assert!(nav.advance(2));
        assert_ne!(nav.ticket(), first);
        assert!(!nav.advance(2));
        assert!(nav.ready());
        assert_eq!(nav.committed.as_deref(), Some(PAGE));
        assert!(nav.probe().is_none());
    }

    #[test]
    fn link_after_restore_rechecks_the_document_without_confirming_restore_again() {
        let mut nav = Navigation::new(1, Some(PAGE.into()));
        nav.commit(PAGE.into());
        nav.complete();
        let first = nav.probe().unwrap();
        nav.verify(first, Ok(PAGE.into()));
        nav.started();
        assert!(!nav.ready());
        assert!(!nav.restoring());
        assert_eq!(nav.verify(first, Ok(PAGE.into())), None);
        let linked = "https://example.org/next";
        nav.commit(linked.into());
        nav.complete();
        assert!(!nav.ready());
        let ticket = nav.probe().unwrap();
        assert_eq!(
            nav.verify(ticket, Ok(linked.into())),
            Some(Verdict::Updated)
        );
        assert!(nav.ready());
        nav.started();
        nav.commit(PAGE.into());
        nav.complete();
        let ticket = nav.probe().unwrap();
        assert!(matches!(
            nav.verify(ticket, Err("Network error".into())),
            Some(Verdict::Failed(_))
        ));
        assert!(!nav.ready());
    }
}
