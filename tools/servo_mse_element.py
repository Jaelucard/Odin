from pathlib import Path

TARGET = "dom/html/embedded_content/htmlmediaelement.rs"
METHODS = Path(__file__).with_name("servo_mse") / "element" / "element.rs"


def patch(path, source, change):
    if path != TARGET:
        raise ValueError("unexpected media element input " + path)

    def replace(old, new):
        nonlocal source
        source = change(source, old, new)

    replace("use crate::dom::bindings::codegen::Bindings::URLBinding::URLMethods;\n", "")
    replace("URL::CreateObjectURL(&self.global(), blob)", "URL::create_blob_url(&self.global(), blob)")
    anchor = "use crate::dom::medialist::MediaList;"
    replace(anchor, anchor + "\nuse crate::dom::mediasource::MediaSource;")
    replace("        if self.is_potentially_playing() && !is_playing {",
            """        let should_play = self.is_potentially_playing();
        if should_play && !is_playing {""")
    replace("        } else if is_playing &&", "        } else if !should_play && is_playing &&")
    anchor = "    src_object: DomRefCell<Option<SrcObject>>,"
    replace(anchor, anchor + """
    media_source: MutNullableDom<MediaSource>,
    mse_tracked: Cell<bool>,
    mse_failed: Cell<bool>,""")
    anchor = "            src_object: Default::default(),"
    replace(anchor, anchor + """
            media_source: Default::default(),
            mse_tracked: Cell::new(false),
            mse_failed: Cell::new(false),""")
    anchor = "        if self.ended_playback(LoopCondition::Included) {"
    replace(anchor, """        if self.media_source.get().is_some() && self.upcast::<Node>().is_connected() {
            return true;
        }

""" + anchor)
    for name in ("load_from_src_object", "load_from_src_attribute", "load_from_source_child", "resource_fetch_algorithm"):
        anchor = "    fn " + name + "(&self, cx: &JSContext"
        replace(anchor, anchor.replace("&JSContext", "&mut JSContext"))
    replace("        if let Err(e) = self.create_media_player(&resource) {", """        let media_source = match &resource {
            Resource::Url(url) if url.scheme() == "blob" => {
                let source = MediaSource::lookup(&self.owner_window(), url.as_str());
                if let Some(source) = &source
                    && (!source.can_attach() || !self.allows_media_source(cx, url))
                {
                    self.resource_selection_algorithm_failure_steps(cx);
                    return;
                }
                source
            },
            _ => None,
        };
        if let Err(e) = self.create_media_player(&resource, media_source.as_deref()) {""")
    anchor = '            error!("Create media player error {:?}", e);\n            self.resource_selection_algorithm_failure_steps(cx);\n            return;\n        }'
    replace(anchor, anchor + """
        if media_source.is_some() {
            self.delay_load_event(cx, false);
            return;
        }""")
    replace("    fn create_media_player(&self, resource: &Resource) -> Result<(), ()> {",
            """    fn create_media_player(
        &self,
        resource: &Resource,
        media_source: Option<&MediaSource>,
    ) -> Result<(), ()> {""")
    replace("        let player_id = {\n            let player_guard = player.lock().unwrap();",
            "        let (player_id, attachment) = {\n            let player_guard = player.lock().unwrap();")
    replace("""            if let Err(error) =
                player_guard.set_download_buffering_enabled(should_enable_download_buffering)
            {
                warn!("Could not set download buffering: {error:?}");
            }""", """            let attachment = if let Some(source) = media_source {
                let backend = player_guard.open_media_source().map_err(|error| {
                    warn!("Could not attach MediaSource: {error:?}");
                    self.event_handler.borrow_mut().take();
                })?;
                Some((source, backend))
            } else {
                if let Err(error) =
                    player_guard.set_download_buffering_enabled(should_enable_download_buffering)
                {
                    warn!("Could not set download buffering: {error:?}");
                }
                None
            };""")
    replace("            id\n        };\n\n        *self.player.borrow_mut() = Some(player);",
            "            (id, attachment)\n        };\n\n        *self.player.borrow_mut() = Some(player);")
    anchor = "            .setup(player_id, task_source, weak_video_renderer);"
    replace(anchor, anchor + """
        if let Some((source, backend)) = attachment {
            self.current_fetch_context.borrow_mut().take();
            self.resource_url.borrow_mut().take();
            self.blob_url.borrow_mut().take();
            self.media_source.set(Some(source));
            if !self.mse_tracked.replace(true) {
                self.owner_document().track_media_source_element(self);
            }
            source.attach(self, backend);
            self.update_keep_alive();
        }""")
    replace("        *self.player.borrow_mut() = None;", """        if let Some(source) = self.media_source.take() {
            self.mse_failed.set(false);
            source.detach();
            self.owner_document().unregister_active_media_element(self);
        }
        *self.player.borrow_mut() = None;""")
    anchor = "        old_doc.unregister_active_media_element(self);"
    replace(anchor, anchor + """
        self.mse_tracked.set(self.has_media_source());
        if self.mse_tracked.get() {
            self.owner_document().track_media_source_element(self);
        }""")
    anchor = "    fn load_from_source_child_failure_steps(&self, cx: &JSContext, source: &HTMLSourceElement) {"
    replace(anchor, anchor + """
        if self.has_media_source() {
            self.reset_media_player(cx.no_gc());
        }""")
    replace("""                    if let Some(ref player) = *this.player.borrow()
                        && let Err(error) = player.lock().unwrap().stop() {""", """                    if this.media_source.get().is_some() {
                        this.reset_media_player(cx.no_gc());
                    } else if let Some(ref player) = *this.player.borrow()
                        && let Err(error) = player.lock().unwrap().stop() {""")
    anchor = '        error!("Player error: {:?}", error);'
    replace(anchor, anchor + """
        if self.media_source.get().is_some() && self.mse_failed.replace(true) {
            return;
        }""")
    replace("""        self.duration.set(
            metadata
                .duration
                .map_or(f64::INFINITY, |duration| duration.as_secs_f64()),
        );
        self.queue_media_element_task_to_fire_event(atom!("durationchange"));""",
            """        let duration = self.media_duration(metadata.duration);
        if self.media_source.get().is_none() || self.duration.get() != duration {
            self.duration.set(duration);
            self.queue_media_element_task_to_fire_event(atom!("durationchange"));
        }""")
    replace("        let duration = duration.map_or(f64::INFINITY, |duration| duration.as_secs_f64());\n",
            """        self.update_playback_duration(self.media_duration(duration));
    }

    fn update_playback_duration(&self, duration: f64) {""")
    anchor = "        let mut seekable = TimeRangesContainer::default();"
    replace(anchor, anchor + """
        if let Some(source) = self.media_source.get() {
            let duration = self.duration.get();
            if duration.is_finite() {
                let _ = seekable.add(0., duration);
            } else if duration == f64::INFINITY && let Some(last) = source.ranges().last() {
                let _ = seekable.add(0., last.end);
            }
            return seekable;
        }""")
    replace("""        if let Some(ref player) = *self.player.borrow() {
            let ranges = player.lock().unwrap().buffered();""", """        if let Some(source) = self.media_source.get() {
            for range in source.ranges() {
                let _ = buffered.add(range.start, range.end);
            }
        } else if let Some(ref player) = *self.player.borrow() {
            let ranges = player.lock().unwrap().buffered();""")
    replace("        self.current_playback_position.set(time);",
            "        let previous_position = self.current_playback_position.replace(time);")
    anchor = '            error!("Could not seek player: {error:?}");'
    replace(anchor, anchor + """
            if self.media_source.get().is_some() {
                self.seeking.set(false);
                self.current_playback_position.set(previous_position);
                self.official_playback_position.set(previous_position);
                self.queue_media_element_task_to_fire_event(atom!("seeked"));
                return;
            }""")
    replace("            PlaybackDirection::Forwards => self.end_of_playback_in_forwards_direction(cx),",
            """            PlaybackDirection::Forwards => {
                if self.mse_failed.get() {
                    return;
                }
                if self.media_source.get().is_some() && self.duration.get().is_finite() {
                    self.current_playback_position.set(self.duration.get());
                    self.official_playback_position.set(self.duration.get());
                }
                self.end_of_playback_in_forwards_direction(cx);
            },""")
    return source + "\n" + METHODS.read_text(encoding="utf-8")
