use super::*;

#[derive(Default)]
pub(super) struct PageTools {
    sequence: u64,
    links: HashMap<u64, (Target, Option<MenuAnchor>)>,
    find: Option<Find>,
    results: Vec<(u64, Result<String, String>)>,
    pub(super) label: String,
}

struct Target {
    id: String,
    generation: u64,
    url: String,
}

struct Find {
    target: Target,
    index: i32,
    ticket: u64,
    due: Option<Instant>,
    searched: bool,
}

impl Target {
    fn active(product: &Product, engine: &Managed) -> Result<Self, String> {
        let id = product.id()?;
        if !engine.ready(&id) || !engine.visible(&id) {
            return Err("Wait for this page to load.".into());
        }
        Ok(Self {
            generation: engine.generation(&id).ok_or("No page")?,
            url: engine.url(&id).ok_or("No address")?.into(),
            id,
        })
    }

    fn matches(&self, engine: &Managed) -> bool {
        engine.generation(&self.id) == Some(self.generation)
            && engine.url(&self.id) == Some(&self.url)
            && engine.ready(&self.id)
    }
}

impl PageTools {
    fn ticket(&mut self) -> u64 {
        self.sequence += 1;
        u64::MAX - self.sequence
    }

    pub(super) fn reply(&mut self, id: &str, request: u64, result: &Result<String, String>) {
        if self
            .links
            .get(&request)
            .is_some_and(|(target, _)| target.id == id)
            || self
                .find
                .as_ref()
                .is_some_and(|f| f.ticket == request && f.target.id == id)
        {
            self.results.push((request, result.clone()));
        }
    }
}

impl Product {
    pub(super) fn start_find(&mut self, engine: &Managed) -> Result<(), String> {
        let target = Target::active(self, engine)?;
        if self
            .tools
            .find
            .as_ref()
            .is_some_and(|f| f.target.id == target.id && f.target.matches(engine))
            && self.panel.as_ref().is_some_and(|p| p.kind == Panel::Find)
        {
            self.focus = Some(Focus::Panel);
            return Ok(());
        }
        self.show_panel(Panel::Find);
        self.tools.label.clear();
        self.tools.find = Some(Find {
            target,
            index: 0,
            ticket: 0,
            due: None,
            searched: false,
        });
        Ok(())
    }

    pub(super) fn find_step(&mut self, engine: &mut Managed, delta: i32) -> Result<(), String> {
        let ticket = self.tools.ticket();
        let Some(find) = self.tools.find.as_mut() else {
            return Ok(());
        };
        let Some(panel) = self.panel.as_ref().filter(|p| p.kind == Panel::Find) else {
            return Ok(());
        };
        if !find.target.matches(engine) {
            return Err("Page changed.".into());
        }
        if delta == 0 {
            find.ticket = ticket;
            find.index = 0;
            find.due = Some(Instant::now() + Duration::from_millis(120));
            self.tools.label.clear();
        } else {
            if find.due.is_none() {
                find.index = find.index.saturating_add(delta);
            }
            find.due = Some(Instant::now());
            find.ticket = ticket;
        }
        if panel.query.is_empty() && !find.searched {
            find.due = None;
        }
        Ok(())
    }

    pub(super) fn link_at(
        &mut self,
        window: &Window,
        engine: &mut Managed,
        x: i32,
        y: i32,
        menu: bool,
    ) -> Result<(), String> {
        let target = Target::active(self, engine)?;
        let ticket = self.tools.ticket();
        let (px, py) = window.link_position(x, y);
        let script = odin_shell::link_script(px.into(), py.into())?;
        engine.evaluate(&target.id, ticket, &script)?;
        self.tools
            .links
            .insert(ticket, (target, menu.then_some(MenuAnchor::Point(x, y))));
        Ok(())
    }

    fn use_link(
        &mut self,
        window: &Window,
        engine: &mut Managed,
        target: Target,
        anchor: Option<MenuAnchor>,
        url: &str,
    ) -> Result<(), String> {
        if !target.matches(engine) || self.current() != Some(&target.id) || url.is_empty() {
            return Ok(());
        }
        if url.len() > 16384 || url == "about:blank" {
            return Err("Unsupported link.".into());
        }
        let url = web_address(url)?;
        let action = if let Some(anchor) = anchor {
            let options = [
                "Open in background tab",
                "Open beside this page",
                "Save link to Visit Later",
            ]
            .map(MenuItem::plain);
            self.choose_modal(window, engine, anchor, &options)
        } else {
            Some(0)
        };
        match action {
            Some(0 | 1) => {
                let id = identifier()?;
                let mut next = self.space().clone();
                next.apply(Action::Open { id: id.clone() })?;
                next.apply(Action::Select {
                    id: target.id.clone(),
                })?;
                if action == Some(1) {
                    next.apply(Action::Split { id: id.clone() })?;
                }
                engine.open_background(&id, &url, None)?;
                if action == Some(1) {
                    engine.set_split(&target.id, true)?;
                    engine.set_split(&id, true)?;
                }
                *self.space_mut() = next;
                self.touched.insert(id, Instant::now());
                self.changed();
            }
            Some(2) => {
                self.library_mut()?.add(&url, &url, false, None)?;
                self.inform("Link saved to Visit Later.");
            }
            _ => (),
        }
        Ok(())
    }

    pub(super) fn update_tools(
        &mut self,
        window: &Window,
        engine: &mut Managed,
    ) -> Result<(), String> {
        if let Some(find) = &self.tools.find {
            let showing = self.panel.as_ref().is_some_and(|p| p.kind == Panel::Find);
            if !showing || self.current() != Some(&find.target.id) || !find.target.matches(engine) {
                if find.searched && find.target.matches(engine) {
                    let _ = engine.evaluate(
                        &find.target.id,
                        u64::MAX,
                        &odin_shell::find_script("", 0)?,
                    );
                }
                self.tools.find = None;
                if showing {
                    self.close_panel(true);
                }
            }
        }
        self.tools
            .links
            .retain(|_, (target, _)| target.matches(engine));
        if let (Some(find), Some(panel)) = (&mut self.tools.find, &self.panel) {
            if find.due.is_some_and(|t| t <= Instant::now()) {
                find.due = None;
                let script = odin_shell::find_script(&panel.query, find.index)?;
                engine.evaluate(&find.target.id, find.ticket, &script)?;
                find.searched = !panel.query.is_empty();
            }
        }
        for (ticket, result) in std::mem::take(&mut self.tools.results) {
            if let Some((target, anchor)) = self.tools.links.remove(&ticket) {
                if let Err(error) =
                    result.and_then(|url| self.use_link(window, engine, target, anchor, &url))
                {
                    self.inform(error);
                }
            } else if let Some(find) = self.tools.find.as_mut().filter(|f| f.ticket == ticket) {
                #[derive(serde::Deserialize)]
                struct Hits {
                    index: i32,
                    count: i32,
                }
                self.tools.label = match result
                    .ok()
                    .and_then(|s| serde_json::from_str::<Hits>(&s).ok())
                {
                    Some(Hits { count: 0, .. }) if !find.searched => String::new(),
                    Some(Hits { count: 0, .. }) => "No matches".into(),
                    Some(Hits { index, count }) if (0..count).contains(&index) => {
                        find.index = index;
                        format!("{} of {count}", index + 1)
                    }
                    _ => "Unavailable".into(),
                };
                self.dirty = true;
            }
        }
        Ok(())
    }
}
