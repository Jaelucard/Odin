PACKAGES = {
    "servo-0.9.0": ("5de0c1cc3153484a47e50d950e9e03c2b9137e38bb18914005bdb0b141973e4f",
                    ("webview.rs",)),
    "servo-paint-0.9.0": ("3064ec11d6b5f140d12acfc96b5eee186ec23a1c59b8b3c13a23df59354c11d8",
                          ("paint.rs", "painter.rs", "webview_renderer.rs")),
}

WEBVIEW = [
    ("    rendering_context: Rc<dyn RenderingContext>,\n    user_content_manager:",
     "    viewport_size: DeviceSize,\n    rendering_context: Rc<dyn RenderingContext>,\n    user_content_manager:"),
    ("            rendering_context: builder.rendering_context,",
     "            viewport_size: builder.viewport_size,\n            rendering_context: builder.rendering_context,"),
    ("let viewport_size = inner.rendering_context.size2d().to_f32();",
     "let viewport_size = inner.viewport_size;"),
    ("self.inner().rendering_context.size2d().to_f32()", "self.inner().viewport_size"),
    ("        self.servo()\n            .paint()\n            .resize_rendering_context(self.id(), new_size);",
     """        self.inner_mut().viewport_size = DeviceSize::new(new_size.width as f32, new_size.height as f32);
        self.servo().paint().resize_rendering_context(self.id(), new_size);
    }

    pub fn frame_rect(&self) -> Option<DeviceIntRect> {
        self.servo().paint().frame_rect(self.id())"""),
    ("pub struct WebViewBuilder {\n    servo: Servo,",
     "pub struct WebViewBuilder {\n    servo: Servo,\n    viewport_size: DeviceSize,"),
    ("            rendering_context,\n            url: None,",
     "            viewport_size: rendering_context.size2d().to_f32(),\n            rendering_context,\n            url: None,"),
    ("impl WebViewBuilder {", """impl WebViewBuilder {
    pub fn viewport_size(mut self, size: PhysicalSize<u32>) -> Self {
        self.viewport_size = DeviceSize::new(size.width as f32, size.height as f32);
        self
    }
"""),
]

PAINT = [
    ("            .resize_rendering_context(new_size);", """            .resize_rendering_context(webview_id, new_size);
    }

    pub fn frame_rect(&self, webview_id: WebViewId) -> Option<webrender_api::units::DeviceIntRect> {
        let painter = self.painter(webview_id.into());
        let view = painter.webview_renderer(webview_id)?;
        if view.hidden() {
            return None;
        }
        let size = view.rect.size().round().to_i32();
        let y = painter.rendering_context.size().height as i32 - size.height;
        let origin = euclid::Point2D::new(view.surface_x, y);
        Some(webrender_api::units::DeviceIntRect::from_origin_and_size(origin, size))"""),
]

RENDERER = [
    ("    pub rect: DeviceRect,", "    pub rect: DeviceRect,\n    pub(crate) surface_x: i32,"),
    ("            rect,\n            pipelines:", "            rect,\n            surface_x: 0,\n            pipelines:"),
    ("""        Painter::hit_test_at_point_with_api_and_document(
            webrender_api,
            self.webrender_document,
            point,
        )""", """        if self.hidden() || !self.rect.contains(point) {
            return Vec::new();
        }
        Painter::hit_test_at_point_with_api_and_document(
            webrender_api,
            self.webrender_document,
            self.surface_point(point),
        )
        .into_iter()
        .filter(|hit| self.pipelines.contains_key(&hit.pipeline_id))
        .collect()
    }

    pub(crate) fn surface_point(&self, point: DevicePoint) -> DevicePoint {
        DevicePoint::new(point.x + self.surface_x as f32, point.y)"""),
]

PAINTER = [
    ("    pub(crate) webview_renderers: FxHashMap<WebViewId, WebViewRenderer>,",
     """    pub(crate) webview_renderers: FxHashMap<WebViewId, WebViewRenderer>,
    surface_layout: Vec<(WebViewId, u32, u32)>,
    surface_rendered: bool,"""),
    ("            webview_renderers: Default::default(),", """            webview_renderers: Default::default(),
            surface_layout: Vec::new(),
            surface_rendered: false,"""),
    ("    pub(crate) fn perform_updates(&mut self) {",
     "    pub(crate) fn perform_updates(&mut self) {\n        self.surface_rendered = false;"),
    ("    fn send_root_pipeline_display_list(&mut self) {",
     "    fn send_root_pipeline_display_list(&mut self) {\n        self.surface_rendered = false;"),
    ("    pub(crate) fn render(&mut self, time_profiler_channel: &ProfilerChan) {",
     """    pub(crate) fn render(&mut self, time_profiler_channel: &ProfilerChan) {
        if self.surface_rendered {
            let _ = self.rendering_context.make_current();
            return;
        }"""),
    ("        self.needs_repaint.set(RepaintReason::empty());",
     "        self.surface_rendered = true;\n        self.needs_repaint.set(RepaintReason::empty());"),
    ("""        let viewport_size = self.rendering_context.size2d().to_f32().to_untyped();
        let viewport_rect = LayoutRect::from_origin_and_size(
            LayoutPoint::zero(),
            LayoutSize::from_untyped(viewport_size),
        );

        let root_clip_id = builder.define_clip_rect(root_reference_frame, viewport_rect);
        let clip_chain_id = builder.define_clip_chain(None, [root_clip_id]);
""", ""),
    ("""            let webview_reference_frame = builder.push_reference_frame(
                LayoutPoint::zero(),""", """            let origin = LayoutPoint::new(webview_renderer.surface_x as f32, 0.0);
            let size = LayoutSize::from_untyped(webview_renderer.rect.size().to_untyped());
            let clip = builder.define_clip_rect(root_reference_frame, LayoutRect::from_origin_and_size(origin, size));
            let clip_chain_id = builder.define_clip_chain(None, [clip]);
            let webview_reference_frame = builder.push_reference_frame(
                origin,"""),
    ("self.last_mouse_move_position = Some(event_point);",
     "self.last_mouse_move_position = Some(webview_renderer.surface_point(event_point));"),
    ("""        self.send_root_pipeline_display_list();
    }

    pub(crate) fn is_empty""", """        self.layout_viewports();
    }

    pub(crate) fn is_empty"""),
    ("""        self.send_root_pipeline_display_list();
        Ok(())
    }

    pub(crate) fn set_hidpi_scale_factor""", """        self.layout_viewports();
        Ok(())
    }

    pub(crate) fn set_hidpi_scale_factor"""),
    ("""    pub(crate) fn resize_rendering_context(&mut self, new_size: PhysicalSize<u32>) {
        if self.rendering_context.size() == new_size {
            return;
        }

        if let Err(error) = self.rendering_context.make_current() {
            error!("Failed to make the rendering context current: {error:?}");
        }
        self.rendering_context.resize(new_size);

        let new_size = Size2D::new(new_size.width as f32, new_size.height as f32);
        let new_viewport_rect = Rect::from(new_size).to_box2d();
        for webview_renderer in self.webview_renderers.values_mut() {
            webview_renderer.set_rect(new_viewport_rect);
            webview_renderer.webview.notify_viewport_updated();
        }

        let mut transaction = Transaction::new();
        transaction.set_document_view(new_viewport_rect.to_i32());
        self.send_transaction(transaction);

        self.send_root_pipeline_display_list();
        self.set_needs_repaint(RepaintReason::Resize);
    }""", """    pub(crate) fn resize_rendering_context(&mut self, id: WebViewId, size: PhysicalSize<u32>) {
        let Some(view) = self.webview_renderer_mut(id) else { return };
        let size = Size2D::new(size.width as f32, size.height as f32);
        if !view.set_rect(Rect::from(size).to_box2d()) {
            return;
        }
        view.webview.notify_viewport_updated();
        if !view.hidden() {
            self.layout_viewports();
        }
    }

    fn layout_viewports(&mut self) {
        let mut layout: Vec<_> = self.webview_renderers.values()
            .filter(|view| !view.hidden())
            .map(|view| {
                let pane = view.rect.size().round().to_u32();
                (view.id, pane.width, pane.height)
            })
            .collect();
        layout.sort_unstable_by_key(|entry| entry.0);
        if layout == self.surface_layout {
            return;
        }
        self.surface_rendered = false;
        self.last_mouse_move_position = None;
        let mut size = PhysicalSize::new(0u32, 0u32);
        for &(id, width, height) in &layout {
            if let Some(view) = self.webview_renderers.get_mut(&id) {
                view.surface_x = size.width as i32;
            }
            size.width += width;
            size.height = size.height.max(height);
        }
        self.surface_layout = layout;

        let mut transaction = Transaction::new();
        if size.width > 0 && size != self.rendering_context.size() {
            if let Err(error) = self.rendering_context.make_current() {
                error!("Failed to make the rendering context current: {error:?}");
            }
            self.rendering_context.resize(size);
            transaction.set_document_view(Rect::from(self.rendering_context.size2d().to_i32()).to_box2d());
        }
        self.send_root_pipeline_display_list_in_transaction(&mut transaction);
        self.generate_frame(&mut transaction, RenderReasons::SCENE);
        self.send_transaction(transaction);
        self.webrender_api.flush_scene_builder();
        self.set_needs_repaint(RepaintReason::Resize);
    }"""),
]

EDITS = {"webview.rs": WEBVIEW, "paint.rs": PAINT, "painter.rs": PAINTER, "webview_renderer.rs": RENDERER}


def patch(path, data):
    source = data.decode()
    for old, new in EDITS[path]:
        if source.count(old) != 1:
            raise ValueError(f"unexpected Servo source in {path} at {old[:64]}")
        source = source.replace(old, new)
    return source.encode()
