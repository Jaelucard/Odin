use super::*;
use serde_json::json;

impl Product {
    pub fn workflow(&self) -> bool {
        self.workflow.is_some()
    }

    fn snapshot(&self, engine: &Managed, window: &Window) -> Value {
        let mut pages = Vec::new();
        for id in engine.ids() {
            let mounted = engine.mounted(&id) && window.mounted_product(&id);
            let failure = engine
                .failure(&id)
                .or_else(|| self.attempts.get(&id).and_then(|a| a.failure.as_deref()));
            pages.push(json!({
                "id":id,"url":engine.url(&id),"title":engine.title(&id),
                "load":match engine.load(&id) {
                    Some("ready")=>"Loaded", Some("failed")=>"Failed",Some("unloaded")=>"Unloaded",_=>"Loading"
                },
                "keep":engine.keep(&id),"generation":engine.generation(&id),
                "possibleEdits":engine.edited(&id),"visible":engine.visible(&id),
                "mounted":mounted,"focused":mounted && window.focused() && engine.selected()==Some(&id),
                "failure":failure.unwrap_or("")
            }));
        }
        let links = self
            .library
            .as_ref()
            .into_iter()
            .flat_map(|lib| lib.records())
            .map(|item| json!({"id":item.id,"url":item.url}))
            .collect::<Vec<_>>();
        let view = window.product();
        json!({
            "pages":pages,"current":self.current().unwrap_or(""),"stripTitle":view.strip_title(),
            "links":links,"split":self.space().peer().is_some(),
            "address":view.address(),"editingAddress":view.editing_address(),
            "switcher":self.panel.as_ref().is_some_and(|p|matches!(p.kind,Panel::Overview|Panel::Palette)),
            "notice":self.notice
        })
    }

    pub fn workflow_action(
        &mut self,
        op: &str,
        id: Option<&str>,
        text: Option<&str>,
        tasks: &[Value],
        window: &mut Window,
        engine: &mut Managed,
    ) -> Result<Option<Value>, String> {
        let Some(origin) = self.workflow.as_ref() else {
            return Ok(None);
        };
        let id = id.unwrap_or("");
        let selected = self.current() == Some(id);
        match op {
            "workspace" => return Ok(Some(self.snapshot(engine, window))),
            "shortcut" => {
                if !selected {
                    return Err("Wrong keyboard target".into());
                }
                let command = if text == Some("cancel") {
                    Command::Dismiss
                } else {
                    let (mods, key) = match text.unwrap_or_default() {
                        "new-tab" => (2, b'T'),
                        "close-tab" => (2, b'W'),
                        "reload" => (2, b'R'),
                        "bookmark" => (2, b'D'),
                        "address" => (2, b'L'),
                        "pane" => (6, b'P'),
                        "overview" => (3, b'O'),
                        _ => return Err("Unsupported fixture shortcut".into()),
                    };
                    super::shortcut(mods, key as u16).ok_or("Shortcut unavailable")?
                };
                self.dispatch(command, window, engine)?;
            }
            "review-address" => {
                self.select(engine, id)?;
                self.review(engine, id)?;
            }
            "enter-address" | "accept-address" => {
                let task = tasks
                    .iter()
                    .find(|task| task["id"] == id)
                    .ok_or("Unknown task")?;
                let url = format!(
                    "{origin}{}",
                    task["page"].as_str().ok_or("Missing fixture path")?
                );
                if self
                    .current()
                    .and_then(|key| engine.generation(key))
                    .is_some()
                    || !window.product().editing_address()
                {
                    return Err("The address field must own focus on a new tab.".into());
                }
                if op == "enter-address" {
                    window.product().focus_address(Some(&url));
                }
                if window.product().address() != url {
                    return Err("The requested address differs from the reviewed URL".into());
                }
                let action = window.submit_location()?;
                self.dispatch(action, window, engine)?;
            }
            "restart-retry" => {
                if !selected
                    || !engine.needs_restore(id)
                    || engine.review_address(id)
                    || engine.failure(id).is_none()
                {
                    return Err("No failed restart for this page.".into());
                }
                engine.restore(id)?;
                self.focus_current();
            }
            "split" => self.split(engine, id)?,
            "unlink" => self.unlink(engine)?,
            "keep" => self.set_keep(engine, id, text.ok_or("Missing Keep value")?)?,
            "library-save" if selected => self.save(engine, id)?,
            "library-open" => {
                self.reopen(engine, id, false)?;
            }
            "library-retry" => {
                self.retry_entry(engine, id)?;
            }
            "workspace-frame" => {
                if !selected || !engine.verified(id) || !engine.visible(id) || !window.visible() {
                    return Err("Select a confirmed visible fixture".into());
                }
                return window.workspace_frame().map(Some);
            }
            _ => return Ok(None),
        }
        self.update(window, engine, true)?;
        Ok(Some(json!(self.current().unwrap_or(""))))
    }
}
