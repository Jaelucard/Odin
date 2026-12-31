from pathlib import Path

SOURCES = Path(__file__).with_name("servo_mse") / "backend"
CONTRACT = "mse.rs"
BACKEND = "mse_backend.rs"
INPUTS = {
    "servo-media-player-0.9.0": ("lib.rs", CONTRACT),
    "servo-media-gstreamer-0.9.0": ("player.rs", BACKEND),
}
ADDITIONS = (CONTRACT, BACKEND)


def addition(path):
    if path == CONTRACT:
        return (SOURCES / "contract.rs").read_text(encoding="utf-8")
    if path == BACKEND:
        return (SOURCES / "source.rs").read_text(encoding="utf-8")
    raise ValueError("unexpected media source addition " + path)


def patch(path, source, change):
    if path == "lib.rs":
        anchor = "pub mod metadata;"
        source = change(source, anchor, anchor + "\npub mod mse;")
        anchor = "pub trait Player: Send + MediaInstance + MallocSizeOf {"
        return change(source, anchor, anchor + """
    fn open_media_source(&self) -> Result<std::sync::Arc<dyn mse::Source>, PlayerError> {
        Err(PlayerError::SetStreamFailed)
    }
""")
    if path == "player.rs":
        anchor = "use std::cell::{Cell, RefCell};"
        source = change(source, anchor, '#[path = "mse_backend.rs"]\nmod mse_backend;\n\n' + anchor)
        anchor = "enum PlayerSource {"
        source = change(source, anchor, anchor + "\n    MediaSource,")
        source = change(source, "            source: None,",
                        "            source: media.map(|_| PlayerSource::MediaSource),")
        source = change(source, "    inner_player_proxy!(stop, ());", """    fn stop(&self) -> Result<(), PlayerError> {
        self.setup()?;
        let data = self.inner.borrow();
        let mut inner = data.as_ref().unwrap().lock().unwrap();
        if !matches!(inner.source, Some(PlayerSource::MediaSource)) {
            return inner.stop();
        }
        let adapter = inner.signal_adapter.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        let handler = adapter.connect_state_changed(move |_, state| {
            if state == gstreamer_play::PlayState::Stopped {
                let _ = tx.try_send(());
            }
        });
        let result = inner.stop();
        drop(inner);
        let stopped = rx.recv_timeout(time::Duration::from_secs(2));
        adapter.disconnect(handler);
        result?;
        stopped.map_err(|_| PlayerError::Backend("MediaSource stop timed out".into()))
    }""")
        source = change(source, """        let time = time * 1_000_000_000.;
        self.player
            .seek(gstreamer::ClockTime::from_nseconds(time as u64));""",
                        """        let time = gstreamer::ClockTime::try_from_seconds_f64(time)
            .map_err(|_| PlayerError::SeekOutOfRange)?;
        self.player.seek(time);""")
        anchor = "    fn setup(&self) -> Result<(), PlayerError> {"
        source = change(source, anchor, anchor + """
        self.setup_for(None)
    }

    fn setup_for(&self, media: Option<&Arc<mse_backend::NativeSource>>) -> Result<(), PlayerError> {""")
        anchor = "            StreamType::Seekable => {\n                register_servo_src()"
        source = change(source, anchor, '            StreamType::Seekable if media.is_some() => "odinmse://".to_value(),\n' + anchor)
        anchor = '            pipeline.connect("source-setup", false, move |args| {'
        source = change(source, anchor, "            let media = media.map(Arc::downgrade);\n" + anchor)
        anchor = "                let source = args[1].get::<gstreamer::Element>().unwrap();"
        source = change(source, anchor, anchor + """
                if let Some(media) = &media {
                    is_ready_clone.call_once(|| {
                        let result = media.upgrade().ok_or(PlayerError::SetStreamFailed)
                            .and_then(|ms| ms.attach(&source));
                        let _ = notify!(sender, result);
                    });
                    return None;
                }""")
        source = change(source, "        let result = receiver.recv().unwrap();", """        let result = if media.is_some() {
            receiver.recv_timeout(time::Duration::from_secs(4))
                .unwrap_or(Err(PlayerError::SetStreamFailed))
        } else {
            receiver.recv().unwrap()
        };""")
        anchor = "impl Player for GStreamerPlayer {"
        return change(source, anchor, anchor + """
    fn open_media_source(&self) -> Result<Arc<dyn servo_media_player::mse::Source>, PlayerError> {
        if self.inner.borrow().is_some() || self.stream_type != StreamType::Seekable {
            return Err(PlayerError::SetStreamFailed);
        }
        let media = mse_backend::NativeSource::new()?;
        self.setup_for(Some(&media))?;
        Ok(media)
    }
""")
    raise ValueError("unexpected media source input " + path)
