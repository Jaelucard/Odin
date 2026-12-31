impl HTMLMediaElement {
    pub(crate) fn has_media_source(&self) -> bool {
        self.media_source.get().is_some()
    }

    pub(crate) fn mse_has_error(&self) -> bool {
        self.mse_failed.get() || self.in_error_state()
    }

    pub(crate) fn media_source_activation(&self, id: u32) -> Option<impl FnOnce() + Send + use<>> {
        let handler = self.event_handler.borrow().as_ref().map(Arc::downgrade)?;
        let tasks = self
            .owner_global()
            .task_manager()
            .media_element_task_source()
            .to_sendable();
        Some(move || {
            tasks.queue(task!(media_source_activation: move |_cx| {
                if let Some(handler) = handler.upgrade()
                    && let Ok(handler) = handler.lock()
                    && let Some(element) = handler.element.root()
                    && let Some(source) = element.media_source.get()
                {
                    source.activate(id);
                }
            }));
        })
    }

    fn allows_media_source(&self, cx: &mut JSContext, url: &ServoUrl) -> bool {
        use content_security_policy::{CheckResult, Initiator, ParserMetadata, Request};
        let global = self.owner_global();
        let policies = global.policy_container();
        let Some(list) = policies.csp_list.as_ref() else {
            return true;
        };
        let request = Request {
            url: url.clone().into_url(),
            current_url: url.clone().into_url(),
            origin: global.origin().immutable().clone().into_url_origin(),
            redirect_count: 0,
            destination: match self.media_type_id() {
                HTMLMediaElementTypeId::HTMLAudioElement => Destination::Audio,
                HTMLMediaElementTypeId::HTMLVideoElement => Destination::Video,
            },
            initiator: Initiator::None,
            nonce: String::new(),
            integrity_metadata: String::new(),
            parser_metadata: ParserMetadata::None,
        };
        let (result, mut violations) = list.should_request_be_blocked(&request);
        violations.extend(list.report_violations_for_request(&request));
        global.report_csp_violations(cx, violations, Some(self.upcast()), None);
        result == CheckResult::Allowed
    }

    fn media_duration(&self, duration: Option<Duration>) -> f64 {
        self.media_source
            .get()
            .map(|source| source.duration_seconds())
            .filter(|seconds| !seconds.is_nan())
            .unwrap_or_else(|| duration.map_or(f64::INFINITY, |d| d.as_secs_f64()))
    }

    pub(crate) fn mse_duration_changed(&self, seconds: f64) {
        if self.media_source.get().is_some() && seconds >= 0. {
            self.update_playback_duration(seconds);
        }
    }

    pub(crate) fn mse_ended(&self, error: u32) {
        self.network_state.set(NetworkState::Idle);
        if error == 0 || self.mse_failed.replace(true) {
            return;
        }
        let this = Trusted::new(self);
        let generation_id = self.generation_id.get();
        self.owner_global()
            .task_manager()
            .media_element_task_source()
            .queue(task!(media_source_failure: move |cx| {
                let this = this.root();
                if generation_id != this.generation_id.get() || this.in_error_state() {
                    return;
                }
                if this.ready_state.get() == ReadyState::HaveNothing {
                    this.media_data_processing_failure_steps(cx);
                } else {
                    let code = if error == 1 { MEDIA_ERR_NETWORK } else { MEDIA_ERR_DECODE };
                    this.media_data_processing_fatal_steps(cx, code);
                }
            }));
    }
}
