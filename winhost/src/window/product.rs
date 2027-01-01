mod frame;
use super::*;
use crate::product::shortcut;
use crate::product_ui::{background, divider_grip, Chrome, MenuAnchor, MenuItem, Model, Regions};

struct Surface {
    id: String,
    key: u64,
    rect: RECT,
    bitmap: Option<Bitmap>,
}

#[derive(Default)]
struct Scene {
    panes: Vec<Surface>,
    divider: Option<RECT>,
    scale: f32,
}

#[derive(Clone, Copy)]
struct FocusState {
    owner: HWND,
    child: HWND,
    killed: HWND,
    inactive: bool,
    minimizing: bool,
}

impl FocusState {
    const fn empty() -> Self {
        Self {
            owner: null_mut(),
            child: null_mut(),
            killed: null_mut(),
            inactive: false,
            minimizing: false,
        }
    }
}

thread_local! {
    static CONTENT:RefCell<Option<Scene>>=const { RefCell::new(None) };
    static FOCUS: Cell<FocusState> = const { Cell::new(FocusState::empty()) };
}

pub(super) fn begin() {
    CONTENT.with_borrow_mut(|slot| *slot = Some(Scene::default()));
    FOCUS.set(FocusState::empty());
}
pub(super) fn end() {
    CONTENT.with_borrow_mut(|slot| *slot = None);
    FOCUS.set(FocusState::empty());
}
pub(super) fn active() -> bool {
    CONTENT.with_borrow(Option::is_some)
}

fn attach_focus(owner: HWND) {
    FOCUS.set(FocusState {
        owner,
        child: null_mut(),
        killed: null_mut(),
        inactive: false,
        minimizing: false,
    });
}

pub(super) fn destroy_focus(hwnd: HWND) {
    if FOCUS.get().owner == hwnd {
        FOCUS.set(FocusState::empty());
    }
}

unsafe fn is_owned_child(owner: HWND, child: HWND) -> bool {
    !owner.is_null()
        && !child.is_null()
        && child != owner
        && IsWindow(owner) != 0
        && IsWindow(child) != 0
        && IsChild(owner, child) != 0
}

unsafe fn is_restorable_child(owner: HWND, child: HWND) -> bool {
    if !is_owned_child(owner, child) {
        return false;
    }
    let mut current = child;
    while !current.is_null() && current != owner {
        if (GetWindowLongW(current, GWL_STYLE) as u32 & WS_VISIBLE) == 0
            || IsWindowEnabled(current) == 0
        {
            return false;
        }
        current = GetAncestor(current, GA_PARENT);
    }
    current == owner
}

unsafe fn retain_focus(hwnd: HWND) {
    let mut state = FOCUS.get();
    if state.owner != hwnd {
        return;
    }
    let focused = GetFocus();
    let candidate = if is_owned_child(hwnd, focused) {
        focused
    } else if focused.is_null() && is_restorable_child(hwnd, state.killed) {
        state.killed
    } else {
        null_mut()
    };
    state.killed = null_mut();
    if !candidate.is_null() {
        state.child = candidate;
    } else if !state.inactive {
        state.child = null_mut();
    }
    state.inactive = true;
    FOCUS.set(state);
}

pub(super) unsafe fn begin_minimize(hwnd: HWND) {
    retain_focus(hwnd);
    let mut state = FOCUS.get();
    if state.owner == hwnd {
        state.minimizing = true;
        FOCUS.set(state);
    }
}

pub(super) unsafe fn finish_restore(hwnd: HWND) {
    let mut state = FOCUS.get();
    if state.owner != hwnd || !state.minimizing || IsIconic(hwnd) != 0 {
        return;
    }
    state.minimizing = false;
    FOCUS.set(state);
    if GetActiveWindow() != hwnd || IsWindowEnabled(hwnd) == 0 {
        return;
    }
    let saved = state.child;
    state.child = null_mut();
    state.killed = null_mut();
    state.inactive = false;
    FOCUS.set(state);
    let now = GetFocus();
    if (now.is_null() || now == hwnd) && is_restorable_child(hwnd, saved) {
        SetFocus(saved);
    }
}

unsafe fn restore_focus(hwnd: HWND) -> bool {
    let mut state = FOCUS.get();
    if state.owner != hwnd {
        return false;
    }
    let saved = state.child;
    state.child = null_mut();
    state.killed = null_mut();
    state.inactive = false;
    FOCUS.set(state);
    if is_restorable_child(hwnd, saved) {
        SetFocus(saved);
        let now = GetFocus();
        return now == saved || is_owned_child(hwnd, now);
    }
    false
}

pub(super) unsafe fn handle_activate(hwnd: HWND, wp: WPARAM) -> bool {
    let state = FOCUS.get();
    if state.owner != hwnd {
        return false;
    }
    let activation = (wp & 0xffff) as u32;
    let minimized = ((wp >> 16) & 0xffff) != 0;
    if activation == WA_INACTIVE {
        retain_focus(hwnd);
        return false;
    }
    if state.minimizing || minimized || IsIconic(hwnd) != 0 || IsWindowEnabled(hwnd) == 0 {
        return false;
    }
    restore_focus(hwnd) || is_restorable_child(hwnd, GetFocus())
}

pub(super) unsafe fn handle_enable(hwnd: HWND, enabled: bool) {
    let state = FOCUS.get();
    if state.owner != hwnd {
        return;
    }
    if !enabled {
        retain_focus(hwnd);
    } else if state.inactive
        && !state.minimizing
        && IsIconic(hwnd) == 0
        && GetActiveWindow() == hwnd
    {
        restore_focus(hwnd);
    }
}

pub(super) fn is_retained_child(owner: HWND, child: HWND) -> bool {
    let state = FOCUS.get();
    !owner.is_null()
        && !child.is_null()
        && state.owner == owner
        && state.inactive
        && state.child == child
        && unsafe { is_restorable_child(owner, child) }
}

pub(super) fn clear_retained_child(child: HWND) {
    if child.is_null() {
        return;
    }
    let mut state = FOCUS.get();
    let mut changed = false;
    if state.child == child {
        state.child = null_mut();
        changed = true;
    }
    if state.killed == child {
        state.killed = null_mut();
        changed = true;
    }
    if changed {
        FOCUS.set(state);
    }
}

pub(super) fn clear_focus(owner: HWND) {
    let mut state = FOCUS.get();
    if state.owner == owner && (!state.child.is_null() || !state.killed.is_null()) {
        state.child = null_mut();
        state.killed = null_mut();
        FOCUS.set(state);
    }
}

pub(super) fn note_focus(owner: HWND, child: HWND) {
    let mut state = FOCUS.get();
    if state.owner != owner {
        return;
    }
    state.killed = null_mut();
    if state.inactive {
        state.child = if unsafe { is_restorable_child(owner, child) } {
            child
        } else {
            null_mut()
        };
        FOCUS.set(state);
    } else if !state.child.is_null() {
        state.child = null_mut();
        FOCUS.set(state);
    } else {
        FOCUS.set(state);
    }
}

pub(super) fn note_disabled_focus(owner: HWND, child: HWND) {
    let mut state = FOCUS.get();
    if state.owner != owner {
        return;
    }
    if unsafe { is_owned_child(owner, child) } {
        state.child = child;
        state.killed = null_mut();
        state.inactive = true;
        if unsafe { IsIconic(owner) != 0 } {
            state.minimizing = true;
        }
        FOCUS.set(state);
    }
}

pub(super) fn note_child_focus_change(owner: HWND, child: HWND, gaining: bool, next_focus: HWND) {
    let mut state = FOCUS.get();
    if state.owner != owner {
        return;
    }
    if gaining {
        if !state.killed.is_null() {
            state.killed = null_mut();
            FOCUS.set(state);
        }
    } else if next_focus.is_null() && unsafe { is_restorable_child(owner, child) } {
        state.killed = child;
        FOCUS.set(state);
    } else if !state.killed.is_null() {
        state.killed = null_mut();
        FOCUS.set(state);
    }
}

pub(super) struct ModalFocusGuard(HWND);

impl ModalFocusGuard {
    pub(super) fn enter(hwnd: HWND) -> Self {
        if !hwnd.is_null() {
            unsafe {
                retain_focus(hwnd);
            }
        }
        Self(hwnd)
    }
}

impl Drop for ModalFocusGuard {
    fn drop(&mut self) {
        let state = FOCUS.get();
        if self.0.is_null() || state.owner != self.0 || !state.inactive || state.minimizing {
            return;
        }
        if unsafe {
            GetActiveWindow() == self.0 && IsWindowEnabled(self.0) != 0 && IsIconic(self.0) == 0
        } {
            if unsafe { GetFocus().is_null() } {
                unsafe {
                    restore_focus(self.0);
                }
            } else {
                let mut next = FOCUS.get();
                next.child = null_mut();
                next.inactive = false;
                FOCUS.set(next);
            }
        }
    }
}

pub(super) fn over_divider(hwnd: HWND) -> bool {
    let divider = CONTENT.with_borrow(|slot| slot.as_ref().and_then(|scene| scene.divider));
    divider.is_some_and(|rect| unsafe {
        let mut pt = POINT::default();
        GetCursorPos(&mut pt) != 0
            && ScreenToClient(hwnd, &mut pt) != 0
            && PointerState::inside(rect, pt)
    })
}

pub(super) unsafe fn paint(dc: HDC, bounds: &RECT) {
    if dc.is_null() {
        return;
    }
    let brush = GetStockObject(DC_BRUSH);
    let old = SetDCBrushColor(dc, background());
    FillRect(dc, bounds, brush);
    CONTENT.with_borrow(|slot| {
        let Some(scene) = slot else { return };
        for pane in &scene.panes {
            if let Some(bitmap) = &pane.bitmap {
                let r = pane.rect;
                bitmap.paint(dc, r.left, r.top, r.right - r.left, r.bottom - r.top);
            }
        }
        if let Some(r) = scene.divider {
            let x = (r.left + r.right) / 2;
            let y = (r.top + r.bottom) / 2;
            let a = px(2, scene.scale);
            let b = px(18, scene.scale);
            SetDCBrushColor(dc, divider_grip());
            FillRect(
                dc,
                &RECT {
                    left: x - a,
                    right: x + a,
                    top: y - b,
                    bottom: y + b,
                },
                brush,
            );
        }
    });
    SetDCBrushColor(dc, old);
}

pub(super) fn capture(id: &str, key: u64) -> Result<Value, String> {
    CONTENT.with_borrow(|slot| {
        let pane = slot
            .as_ref()
            .and_then(|scene| scene.panes.iter().find(|p| p.id == id && p.key == key))
            .ok_or("No current fixture frame")?;
        match &pane.bitmap {
            Some(bitmap) => bitmap.capture(),
            None => Ok(serde_json::json!({"ink":0})),
        }
    })
}

pub(super) struct ProductView {
    pub controls: Chrome,
    pub size: (i32, i32),
    pub dragging: bool,
    link_press: Option<(u16, String, POINT)>,
    pressed_tab: Option<(HWND, String)>,
    regions: Regions,
    selected: Option<String>,
}

impl ProductView {
    pub fn new(parent: HWND) -> Result<Self, String> {
        let controls = Chrome::new(parent)?;
        attach_focus(parent);
        Ok(Self {
            controls,
            size: (0, 0),
            dragging: false,
            link_press: None,
            pressed_tab: None,
            regions: Regions::default(),
            selected: None,
        })
    }
}

fn rect_eq(a: RECT, b: RECT) -> bool {
    a.left == b.left && a.top == b.top && a.right == b.right && a.bottom == b.bottom
}

fn opt_rect_eq(a: Option<RECT>, b: Option<RECT>) -> bool {
    match (a, b) {
        (Some(x), Some(y)) => rect_eq(x, y),
        (None, None) => true,
        _ => false,
    }
}

pub(crate) fn anchor_point(rect: RECT, align_right: bool) -> (POINT, u32) {
    if align_right {
        (
            POINT {
                x: rect.right,
                y: rect.bottom,
            },
            TPM_RIGHTALIGN,
        )
    } else {
        (
            POINT {
                x: rect.left,
                y: rect.bottom,
            },
            TPM_LEFTALIGN,
        )
    }
}

fn viewport(r: RECT, scale: f32) -> Viewport {
    Viewport {
        width: (r.right - r.left).max(1) as u32,
        height: (r.bottom - r.top).max(1) as u32,
        scale,
    }
}

impl Window {
    pub fn product(&self) -> &Chrome {
        &self.product.as_ref().expect("Full window").controls
    }

    pub fn mounted_product(&self, id: &str) -> bool {
        self.product
            .as_ref()
            .is_some_and(|view| view.regions.panes.iter().any(|(key, _)| key == id))
    }

    pub fn page_viewport(&self, id: &str) -> Viewport {
        self.product
            .as_ref()
            .and_then(|view| view.regions.panes.iter().find(|(key, _)| key == id))
            .map(|(_, rect)| viewport(*rect, self.viewport.scale))
            .unwrap_or(self.viewport)
    }

    pub fn update_product(
        &mut self,
        model: &Model,
        selected: Option<&str>,
        engine: &mut Managed,
    ) -> Result<(), String> {
        let layout_changed = self.sync_layout()?;
        let view = self.product.as_mut().ok_or("Full window required")?;
        let scale = self.viewport.scale;
        let (w, h) = view.size;
        let (regions, chrome_changed) = view.controls.sync(model, w, h, scale);
        let page = selected.filter(|id| engine.generation(id).is_some());
        if let Some(id) = page {
            let other = regions
                .panes
                .iter()
                .find(|(key, _)| key != id)
                .map(|(key, _)| key.as_str());
            if let Some((_, r)) = regions.panes.iter().find(|(key, _)| key == id) {
                self.area = *r;
                self.viewport = viewport(*r, scale);
                engine.set_viewport(self.viewport);
            } else {
                self.area = RECT::default();
            }
            engine.display_pair(id, other)?;
        } else {
            self.area = RECT::default();
            engine.hide_all()?;
        }
        let mut surfaces = Vec::new();
        for (id, r) in &regions.panes {
            if engine.visible(id) {
                engine.resize(id, viewport(*r, scale))?;
                if let Some(key) = engine.surface(id) {
                    surfaces.push(Surface {
                        id: id.clone(),
                        key,
                        rect: *r,
                        bitmap: None,
                    });
                }
            }
        }
        let scene_dirty = apply_scene(surfaces, regions.divider, scale);
        let selected_changed = view.selected.as_deref() != page;
        view.selected = page.map(str::to_owned);
        view.regions = regions;
        if layout_changed || chrome_changed || selected_changed || scene_dirty {
            unsafe {
                InvalidateRect(self.hwnd, null(), 0);
            }
        }
        Ok(())
    }

    pub fn paint_product(&self, engine: &mut Managed) -> Result<(), String> {
        let Some(view) = &self.product else {
            return Ok(());
        };
        let mut changed = false;
        for (id, r) in &view.regions.panes {
            if !engine.visible(id) {
                continue;
            }
            let surface = engine.surface(id);
            let Some(frame) = engine.frame(id)? else {
                continue;
            };
            CONTENT.with_borrow_mut(|slot| {
                if let Some(item) = slot.as_mut().and_then(|s| {
                    s.panes
                        .iter_mut()
                        .find(|p| &p.id == id && Some(p.key) == surface)
                }) {
                    item.bitmap = Some(Bitmap::update(item.bitmap.take(), frame));
                }
            });
            unsafe {
                InvalidateRect(self.hwnd, r, 0);
            }
            changed = true;
        }
        if changed {
            unsafe {
                UpdateWindow(self.hwnd);
            }
        }
        Ok(())
    }

    pub fn submit_location(&mut self) -> Result<Command, String> {
        let input = unsafe { GetDlgItem(self.hwnd, 143) };
        let view = self.product.as_mut().ok_or("Full window required")?;
        view.controls
            .key(input, VK_RETURN, 0)
            .ok_or("No address action".into())
    }

    pub(super) fn tab_actions(&mut self, msg: &MSG, actions: &mut Vec<Action>) -> bool {
        let Some(view) = &mut self.product else {
            return false;
        };
        match msg.message {
            WM_LBUTTONDOWN => {
                view.pressed_tab = view.controls.tab_key(msg.hwnd).map(|id| (msg.hwnd, id));
            }
            WM_LBUTTONUP => {
                let Some((hwnd, id)) = view.pressed_tab.take() else {
                    return false;
                };
                if msg.hwnd != hwnd
                    || unsafe { GetCapture() } != hwnd
                    || view.controls.tab_key(hwnd).as_ref() != Some(&id)
                {
                    return false;
                }
                let mut point = POINT {
                    x: msg.lParam as i16 as i32,
                    y: (msg.lParam >> 16) as i16 as i32,
                };
                let hit = unsafe {
                    MapWindowPoints(hwnd, self.hwnd, &mut point, 1);
                    ChildWindowFromPointEx(self.hwnd, point, CWP_SKIPINVISIBLE | CWP_SKIPDISABLED)
                };
                if let Some(target) = view.controls.tab_key(hit).filter(|tab| *tab != id) {
                    unsafe {
                        SendMessageW(hwnd, WM_CANCELMODE, 0, 0);
                        if GetCapture() == hwnd {
                            ReleaseCapture();
                        }
                    }
                    actions.push(Action::Product(Command::DropTab(id, target)));
                    return true;
                }
            }
            WM_RBUTTONUP => {
                if let Some(id) = view.controls.tab_key(msg.hwnd) {
                    actions.push(Action::Product(Command::TabMenu(id)));
                    return true;
                }
            }
            _ => (),
        }
        false
    }

    pub(super) fn product_key(&mut self, msg: &MSG, key: u16, mods: u32) -> Option<Action> {
        if let Some(action) = self.product.as_mut()?.controls.key(msg.hwnd, key, mods) {
            return Some(Action::Product(action));
        }
        match (mods, key) {
            (2 | 3, VK_TAB) => Some(Action::Next(mods == 3)),
            (3, VK_LEFT | VK_RIGHT) if msg.hwnd == self.hwnd => {
                Some(Action::Product(Command::Reorder(if key == VK_LEFT {
                    -1
                } else {
                    1
                })))
            }
            (2, VK_1..=VK_9) => Some(Action::Index((key - VK_1).into())),
            _ => shortcut(mods, key).map(Action::Product),
        }
    }

    pub(super) fn product_pointer(
        &mut self,
        point: POINT,
        input: Pointer,
        actions: &mut Vec<Action>,
    ) -> bool {
        let Some(view) = &mut self.product else {
            return false;
        };
        if self.pointer.captured != 0 {
            return false;
        }
        let regions = &view.regions;
        if view.dragging {
            if matches!(input.action, 1 | 3) {
                if let (Some((_, first)), Some((_, last)), Some(gap)) =
                    (regions.panes.first(), regions.panes.last(), regions.divider)
                {
                    let width = gap.right - gap.left;
                    let span = (last.right - first.left - width).max(1);
                    actions.push(Action::Ratio(
                        f64::from(point.x - first.left - width / 2) / f64::from(span),
                    ));
                }
                if input.action == 3 {
                    view.dragging = false;
                    unsafe {
                        ReleaseCapture();
                    }
                }
            }
            return true;
        }
        if input.action == 2
            && input.button == 0
            && regions
                .divider
                .is_some_and(|r| PointerState::inside(r, point))
        {
            view.dragging = true;
            unsafe {
                SetCapture(self.hwnd);
            }
            return true;
        }
        if input.action == 3 {
            if let Some((button, id, start)) = view.link_press.take() {
                if button == input.button
                    && view.selected.as_ref() == Some(&id)
                    && (point.x - start.x).abs() <= 6
                    && (point.y - start.y).abs() <= 6
                    && PointerState::inside(self.area, point)
                {
                    actions.push(Action::Product(Command::LinkAt(
                        point.x,
                        point.y,
                        button == 2,
                    )));
                }
                return true;
            }
        }
        if matches!(input.action, 2 | 5) {
            if let Some((id, r)) = regions
                .panes
                .iter()
                .find(|(_, r)| PointerState::inside(*r, point))
            {
                if view.selected.as_ref() != Some(id) {
                    if let Some(event) = self.pointer.leave(input.modifiers) {
                        actions.push(Action::Input(event));
                    }
                    self.area = *r;
                    self.viewport = viewport(*r, self.viewport.scale);
                    view.selected = Some(id.clone());
                    actions.push(Action::Product(Command::Select(id.clone())));
                }
                if input.action == 2 {
                    view.link_press = None;
                    if input.button != 0 || input.modifiers & 2 != 0 {
                        view.link_press = Some((input.button, id.clone(), point));
                        return true;
                    }
                }
            }
        }
        false
    }

    pub(crate) fn link_position(&self, x: i32, y: i32) -> (f32, f32) {
        PointerState::clamp(self.area, self.viewport, POINT { x, y })
    }

    pub(crate) fn menu_position(&self, anchor: &MenuAnchor) -> (POINT, u32) {
        if let MenuAnchor::Point(x, y) = *anchor {
            let mut pt = POINT { x, y };
            unsafe {
                ClientToScreen(self.hwnd, &mut pt);
            }
            return (pt, TPM_LEFTALIGN);
        }
        if let Some((target, align_right)) = self
            .product
            .as_ref()
            .and_then(|view| view.controls.menu_anchor(anchor))
        {
            let mut rect = RECT::default();
            if unsafe { GetWindowRect(target, &mut rect) } != 0 {
                return anchor_point(rect, align_right);
            }
        }
        let mut rect = RECT::default();
        if unsafe { GetClientRect(self.hwnd, &mut rect) } != 0 {
            let align_right = matches!(
                anchor,
                MenuAnchor::More | MenuAnchor::Split | MenuAnchor::Context
            );
            let mut pt = POINT {
                x: if align_right { rect.right } else { rect.left },
                y: rect.top,
            };
            unsafe {
                ClientToScreen(self.hwnd, &mut pt);
            }
            return (
                pt,
                if align_right {
                    TPM_RIGHTALIGN
                } else {
                    TPM_LEFTALIGN
                },
            );
        }
        (POINT::default(), TPM_LEFTALIGN)
    }

    pub fn choose(&self, items: &[MenuItem], anchor: &MenuAnchor) -> Option<usize> {
        if self.session_ending() {
            return None;
        }
        unsafe {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return None;
            }
            let (pt, align) = self.menu_position(anchor);
            let added = items.iter().enumerate().all(|(i, item)| {
                let label = item
                    .label
                    .replace('&', "&&")
                    .replace(['\r', '\n', '\t', '\0'], " ");
                let flags = MF_STRING
                    | if item.checked {
                        MF_CHECKED
                    } else {
                        MF_UNCHECKED
                    };
                AppendMenuW(menu, flags, i + 1, wide(&label).as_ptr()) != 0
            });
            let chosen = if added {
                TrackPopupMenu(
                    menu,
                    TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | align,
                    pt.x,
                    pt.y,
                    0,
                    self.hwnd,
                    null(),
                )
            } else {
                0
            };
            DestroyMenu(menu);
            menu_selection(self.session_ending(), chosen, items.len())
        }
    }

    pub fn details(&self, text: &str) {
        self.message_box(
            wide(text).as_ptr(),
            w!("Tab information"),
            MB_OK | MB_ICONINFORMATION,
        );
    }

    pub fn confirm_history_clear(&self) -> bool {
        self.confirm("Clear this session's history? Open tabs and saved links will stay.")
    }

    pub fn confirm_removal(&self, title: &str, url: &str) -> bool {
        self.confirm(&removal_confirmation(title, url))
    }

    fn confirm(&self, text: &str) -> bool {
        self.message_box(wide(text).as_ptr(), w!("Odin"), CONFIRM_FLAGS) == IDYES
    }
}

fn menu_selection(ending: bool, chosen: i32, len: usize) -> Option<usize> {
    if ending {
        return None;
    }
    usize::try_from(chosen)
        .ok()
        .and_then(|value| value.checked_sub(1))
        .filter(|index| *index < len)
}

const CONFIRM_FLAGS: u32 = MB_YESNO | MB_DEFBUTTON2 | MB_ICONQUESTION;

fn apply_scene(mut surfaces: Vec<Surface>, divider: Option<RECT>, scale: f32) -> bool {
    CONTENT.with_borrow_mut(|slot| {
        let dirty =
            match slot.as_ref() {
                None => true,
                Some(previous) => {
                    previous.scale != scale
                        || !opt_rect_eq(previous.divider, divider)
                        || previous.panes.len() != surfaces.len()
                        || previous.panes.iter().zip(&surfaces).any(|(a, b)| {
                            a.id != b.id || a.key != b.key || !rect_eq(a.rect, b.rect)
                        })
                }
            };
        if let Some(previous) = slot {
            for pane in &mut surfaces {
                if let Some(old) = previous
                    .panes
                    .iter_mut()
                    .find(|p| p.key == pane.key && p.id == pane.id)
                {
                    pane.bitmap = old.bitmap.take();
                }
            }
        }
        *slot = Some(Scene {
            panes: surfaces,
            divider,
            scale,
        });
        dirty
    })
}

pub(crate) fn removal_confirmation(title: &str, url: &str) -> String {
    let label = title
        .replace(['\r', '\n', '\t', '\0'], " ")
        .trim()
        .to_owned();
    if label.is_empty() || label == url {
        format!("Remove this saved link from the library?\n\n{url}")
    } else {
        format!("Remove this saved link from the library?\n\n{label}\n{url}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_or_replaced_panes_do_not_reuse_old_images() {
        let pane = |id: &str, key, bitmap| Surface {
            id: id.into(),
            key,
            rect: RECT::default(),
            bitmap,
        };
        begin();
        let left = Bitmap::from_bgra(1, 1, vec![0, 0, 255, 255]);
        let right = Bitmap::from_bgra(1, 1, vec![255, 0, 0, 255]);
        apply_scene(
            vec![pane("a", 1, Some(left)), pane("b", 2, Some(right))],
            None,
            1.0,
        );
        let before = capture("b", 2).unwrap();
        assert_ne!(capture("a", 1).unwrap(), before);
        apply_scene(vec![pane("b", 2, None)], None, 1.0);
        assert!(capture("a", 1).is_err());
        assert_eq!(capture("b", 2).unwrap(), before);
        apply_scene(vec![pane("a", 1, None), pane("b", 3, None)], None, 1.0);
        assert_eq!(capture("a", 1).unwrap()["ink"], 0);
        assert_eq!(capture("b", 3).unwrap()["ink"], 0);
        assert!(capture("b", 2).is_err());
        end();
    }

    #[test]
    fn removal_confirmation_names_title_and_url_and_defaults_to_no() {
        let prompt = removal_confirmation("Atlas notes", "http://127.0.0.1:8080/page/t01");
        assert!(prompt.contains("Atlas notes"));
        assert!(prompt.contains("http://127.0.0.1:8080/page/t01"));

        let same = removal_confirmation(
            "http://127.0.0.1:8080/page/t01",
            "http://127.0.0.1:8080/page/t01",
        );
        assert!(same.contains("http://127.0.0.1:8080/page/t01"));
        assert_eq!(same.matches("http://127.0.0.1:8080/page/t01").count(), 1);

        assert_ne!(CONFIRM_FLAGS & MB_YESNO, 0);
        assert_ne!(CONFIRM_FLAGS & MB_DEFBUTTON2, 0);
    }

    #[test]
    fn menu_anchor_uses_control_bounds_and_scene_update_skips_unchanged_invalidation() {
        let left_anchor = anchor_point(
            RECT {
                left: 20,
                top: 10,
                right: 120,
                bottom: 44,
            },
            false,
        );
        assert_eq!(
            (left_anchor.0.x, left_anchor.0.y, left_anchor.1),
            (20, 44, TPM_LEFTALIGN)
        );
        let right_anchor = anchor_point(
            RECT {
                left: 1200,
                top: 44,
                right: 1232,
                bottom: 76,
            },
            true,
        );
        assert_eq!(
            (right_anchor.0.x, right_anchor.0.y, right_anchor.1),
            (1232, 76, TPM_RIGHTALIGN)
        );

        begin();
        let rect = RECT {
            left: 0,
            top: 80,
            right: 1280,
            bottom: 800,
        };
        let make_pane = |id: &str, key: u64, r: RECT| Surface {
            id: id.into(),
            key,
            rect: r,
            bitmap: None,
        };
        assert!(apply_scene(vec![make_pane("t01", 1, rect)], None, 1.0));
        CONTENT.with_borrow_mut(|slot| {
            slot.as_mut().unwrap().panes[0].bitmap =
                Some(Bitmap::from_bgra(1, 1, vec![30, 20, 10, 255]));
        });
        assert!(!apply_scene(vec![make_pane("t01", 1, rect)], None, 1.0));
        assert!(CONTENT.with_borrow(|slot| slot.as_ref().unwrap().panes[0].bitmap.is_some()));
        assert!(apply_scene(vec![make_pane("t01", 2, rect)], None, 1.0));
        assert!(apply_scene(
            vec![make_pane("t01", 2, RECT { right: 960, ..rect })],
            None,
            1.0
        ));
        assert!(apply_scene(
            vec![make_pane("t01", 2, RECT { right: 960, ..rect })],
            Some(RECT {
                left: 635,
                top: 80,
                right: 645,
                bottom: 800,
            }),
            1.0
        ));
        assert!(apply_scene(Vec::new(), None, 1.0));
        assert!(!apply_scene(Vec::new(), None, 1.0));
        end();

        unsafe {
            let class = WNDCLASSW {
                lpfnWndProc: Some(DefWindowProcW),
                hInstance: GetModuleHandleW(null()),
                lpszClassName: w!("OdinProductWindowAnchorFixture"),
                ..Default::default()
            };
            let _ = RegisterClassW(&class);
            let hwnd = CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                class.lpszClassName,
                w!(""),
                WS_POPUP | WS_CLIPCHILDREN,
                -32000,
                -32000,
                1280,
                800,
                null_mut(),
                null_mut(),
                class.hInstance,
                null(),
            );
            assert!(!hwnd.is_null());
            let mut win = Window {
                hwnd,
                toolbar: None,
                product: Some(Box::new(ProductView::new(hwnd).unwrap())),
                viewport: Viewport {
                    width: 1280,
                    height: 800,
                    scale: 1.0,
                },
                area: RECT::default(),
                mounted: None,
                high_surrogate: None,
                swallowed_escape: false,
                pointer: PointerState::default(),
            };
            let mut model = Model {
                project: "Workspace".into(),
                tabs: vec![crate::product_ui::Item {
                    id: "t01".into(),
                    title: "Atlas".into(),
                    active: true,
                    pinned: false,
                }],
                url: "http://127.0.0.1:8080/page/t01".into(),
                panes: vec![crate::product_ui::Item {
                    id: "t01".into(),
                    title: "Atlas".into(),
                    active: true,
                    pinned: false,
                }],
                ..Default::default()
            };
            let (_, first_changed) = win
                .product
                .as_mut()
                .unwrap()
                .controls
                .sync(&model, 1280, 800, 1.0);
            assert!(first_changed);

            let mut more_rect = RECT::default();
            assert_ne!(GetWindowRect(GetDlgItem(hwnd, 146), &mut more_rect), 0);
            let (more_pt, more_align) = win.menu_position(&MenuAnchor::More);
            assert_eq!(
                (more_pt.x, more_pt.y, more_align),
                (more_rect.right, more_rect.bottom, TPM_RIGHTALIGN)
            );

            let mut tab_rect = RECT::default();
            assert_ne!(GetWindowRect(GetDlgItem(hwnd, 103), &mut tab_rect), 0);
            let (tab_pt, tab_align) = win.menu_position(&MenuAnchor::Tab("t01".into()));
            assert_eq!(
                (tab_pt.x, tab_pt.y, tab_align),
                (tab_rect.left, tab_rect.bottom, TPM_LEFTALIGN)
            );

            ValidateRect(hwnd, null());
            let (_, unchanged) = win
                .product
                .as_mut()
                .unwrap()
                .controls
                .sync(&model, 1280, 800, 1.0);
            assert!(!unchanged);
            assert_eq!(GetUpdateRect(hwnd, null_mut(), 0), 0);

            model.status = "Saved".into();
            let (_, status_changed) = win
                .product
                .as_mut()
                .unwrap()
                .controls
                .sync(&model, 1280, 800, 1.0);
            assert!(status_changed);
        }
    }

    unsafe fn hidden_procedure_window(class_name: &str, full: bool) -> Window {
        let wide_name = wide(class_name);
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: GetModuleHandleW(null()),
            lpszClassName: wide_name.as_ptr(),
            ..Default::default()
        };
        let _ = RegisterClassW(&class);
        if full {
            begin();
        }
        let hwnd = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            class.lpszClassName,
            w!(""),
            WS_POPUP | WS_CLIPCHILDREN,
            -32000,
            -32000,
            1280,
            800,
            null_mut(),
            null_mut(),
            class.hInstance,
            null(),
        );
        assert!(!hwnd.is_null());
        let (toolbar, product) = if full {
            (None, Some(Box::new(ProductView::new(hwnd).unwrap())))
        } else {
            (Some(Toolbar::new(hwnd).unwrap()), None)
        };
        Window {
            hwnd,
            toolbar,
            product,
            viewport: Viewport {
                width: 1280,
                height: 800,
                scale: 1.0,
            },
            area: RECT::default(),
            mounted: None,
            high_surrogate: None,
            swallowed_escape: false,
            pointer: PointerState::default(),
        }
    }

    unsafe fn hidden_aux_window(class_name: &str, owner: HWND) -> HWND {
        let wide_name = wide(class_name);
        let class = WNDCLASSW {
            lpfnWndProc: Some(DefWindowProcW),
            hInstance: GetModuleHandleW(null()),
            lpszClassName: wide_name.as_ptr(),
            ..Default::default()
        };
        let _ = RegisterClassW(&class);
        let hwnd = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            class.lpszClassName,
            w!(""),
            WS_POPUP | WS_CLIPCHILDREN,
            -32000,
            -32000,
            320,
            240,
            owner,
            null_mut(),
            class.hInstance,
            null(),
        );
        assert!(!hwnd.is_null());
        hwnd
    }

    fn sample_model() -> Model {
        Model {
            project: "Workspace".into(),
            tabs: vec![
                crate::product_ui::Item {
                    id: "t01".into(),
                    title: "Atlas".into(),
                    active: true,
                    pinned: false,
                },
                crate::product_ui::Item {
                    id: "t02".into(),
                    title: "Notes".into(),
                    active: false,
                    pinned: false,
                },
            ],
            url: "http://127.0.0.1:8080/page/t01".into(),
            panes: vec![crate::product_ui::Item {
                id: "t01".into(),
                title: "Atlas".into(),
                active: true,
                pinned: false,
            }],
            ..Default::default()
        }
    }

    static FOCUS_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn product_activation_preserves_address_draft_panel_editor_and_modal_cancel_focus() {
        let _lock = FOCUS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe {
            let mut win = hidden_procedure_window("OdinActivatePreserveFixture", true);
            let other = hidden_aux_window("OdinActivateOtherWindow", null_mut());
            let mut model = sample_model();
            win.product
                .as_mut()
                .unwrap()
                .controls
                .sync(&model, 1280, 800, 1.0);
            let hwnd = win.hwnd;
            let child = |id: i32| GetDlgItem(hwnd, id);
            let address = child(143);

            win.product().focus_address(Some(""));
            assert_eq!(GetFocus(), address);
            for ch in "draft query".chars() {
                SendMessageW(address, WM_CHAR, ch as usize, 1);
            }
            assert_eq!(win.product().address(), "draft query");

            SendMessageW(win.hwnd, WM_ACTIVATE, WA_INACTIVE as usize, other as isize);
            SetFocus(other);
            assert_eq!(GetFocus(), other);

            let mut drained = Vec::new();
            win.drain_commands(&mut drained);
            assert_eq!(win.product().address(), "draft query");

            model.status = "Background update".into();
            win.product
                .as_mut()
                .unwrap()
                .controls
                .sync(&model, 1280, 800, 1.0);
            assert_eq!(win.product().address(), "draft query");

            SendMessageW(win.hwnd, WM_ACTIVATE, WA_ACTIVE as usize, other as isize);
            assert_eq!(GetFocus(), address);
            assert_eq!(win.product().address(), "draft query");
            SendMessageW(address, WM_CHAR, '!' as usize, 1);
            assert_eq!(win.product().address(), "draft query!");

            model.panel = Some(crate::product_ui::Section {
                kind: crate::product_ui::Panel::Edit,
                query: "Field notes".into(),
                items: vec![crate::product_ui::RowItem {
                    id: "edit:submit".into(),
                    label: "Group name".into(),
                }],
                selected: 0,
                pinned: false,
            });
            win.product
                .as_mut()
                .unwrap()
                .controls
                .sync(&model, 1280, 800, 1.0);
            win.product().focus_panel();
            let query = child(158);
            assert_eq!(GetFocus(), query);
            SendMessageW(win.hwnd, WM_ACTIVATE, WA_INACTIVE as usize, other as isize);
            SetFocus(other);
            SendMessageW(win.hwnd, WM_ACTIVATE, WA_ACTIVE as usize, other as isize);
            assert_eq!(GetFocus(), query);

            model.panel = Some(crate::product_ui::Section {
                kind: crate::product_ui::Panel::Later,
                query: String::new(),
                items: vec![crate::product_ui::RowItem {
                    id: "link:a".into(),
                    label: "Saved trail".into(),
                }],
                selected: 0,
                pinned: false,
            });
            win.product
                .as_mut()
                .unwrap()
                .controls
                .sync(&model, 1280, 800, 1.0);
            let results = child(163);
            let remove = child(167);
            for target in [results, remove] {
                SetFocus(target);
                assert_eq!(GetFocus(), target);
                {
                    let _modal = ModalFocusGuard::enter(win.hwnd);
                    EnableWindow(win.hwnd, 0);
                    SendMessageW(win.hwnd, WM_ACTIVATE, WA_INACTIVE as usize, other as isize);
                    SetFocus(other);
                    EnableWindow(win.hwnd, 1);
                    SendMessageW(win.hwnd, WM_ACTIVATE, WA_ACTIVE as usize, other as isize);
                }
                assert_eq!(GetFocus(), target);
            }

            SetFocus(results);
            assert_eq!(GetFocus(), results);
            EnableWindow(win.hwnd, 0);
            SendMessageW(win.hwnd, WM_ACTIVATE, WA_INACTIVE as usize, other as isize);
            SetFocus(other);
            EnableWindow(win.hwnd, 1);
            SendMessageW(win.hwnd, WM_ACTIVATE, WA_ACTIVE as usize, other as isize);
            assert_eq!(GetFocus(), results);

            model.panel = Some(crate::product_ui::Section {
                kind: crate::product_ui::Panel::Settings,
                query: String::new(),
                items: vec![crate::product_ui::RowItem {
                    id: "setting:2".into(),
                    label: "Clear session history".into(),
                }],
                selected: 0,
                pinned: false,
            });
            win.product
                .as_mut()
                .unwrap()
                .controls
                .sync(&model, 1280, 800, 1.0);
            let accept = child(165);
            for target in [results, accept] {
                SetFocus(target);
                assert_eq!(GetFocus(), target);
                {
                    let _modal = ModalFocusGuard::enter(win.hwnd);
                    EnableWindow(win.hwnd, 0);
                    SendMessageW(win.hwnd, WM_ACTIVATE, WA_INACTIVE as usize, other as isize);
                    SetFocus(other);
                    EnableWindow(win.hwnd, 1);
                    SendMessageW(win.hwnd, WM_ACTIVATE, WA_ACTIVE as usize, other as isize);
                }
                assert_eq!(GetFocus(), target);
            }

            DestroyWindow(other);
            drop(win);
            assert!(FOCUS.get().owner.is_null());
            assert!(FOCUS.get().child.is_null());
            assert!(!FOCUS.get().inactive);
        }
    }

    #[test]
    fn product_activation_guards_owned_only_minimized_invalid_and_ordinary_transitions() {
        let _lock = FOCUS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe {
            let mut win = hidden_procedure_window("OdinActivateGuardsFixture", true);
            let other = hidden_aux_window("OdinActivateForeignWindow", null_mut());
            let foreign_child = CreateWindowExW(
                0,
                w!("EDIT"),
                w!(""),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP,
                0,
                0,
                100,
                24,
                other,
                1 as HMENU,
                GetModuleHandleW(null()),
                null(),
            );
            assert!(!foreign_child.is_null());
            let owned_popup = hidden_aux_window("OdinActivateOwnedPopup", win.hwnd);

            let mut model = sample_model();
            model.panel = Some(crate::product_ui::Section {
                kind: crate::product_ui::Panel::Later,
                query: String::new(),
                items: vec![crate::product_ui::RowItem {
                    id: "link:a".into(),
                    label: "Saved trail".into(),
                }],
                selected: 0,
                pinned: false,
            });
            win.product
                .as_mut()
                .unwrap()
                .controls
                .sync(&model, 1280, 800, 1.0);
            let hwnd = win.hwnd;
            let child = |id: i32| GetDlgItem(hwnd, id);
            let address = child(143);
            let query = child(158);
            let remove = child(167);
            let library = child(100);

            for non_child in [other, foreign_child, owned_popup, win.hwnd] {
                SetFocus(non_child);
                assert_eq!(GetFocus(), non_child);
                SendMessageW(win.hwnd, WM_ACTIVATE, WA_INACTIVE as usize, other as isize);
                SetFocus(other);
                SendMessageW(win.hwnd, WM_ACTIVATE, WA_ACTIVE as usize, other as isize);
                assert_eq!(GetFocus(), win.hwnd);
            }

            SetFocus(query);
            assert_eq!(GetFocus(), query);
            ShowWindow(win.hwnd, SW_MINIMIZE);
            assert_ne!(IsIconic(win.hwnd), 0);
            SetFocus(other);
            SendMessageW(
                win.hwnd,
                WM_ACTIVATE,
                (WA_ACTIVE as usize) | (1 << 16),
                other as isize,
            );
            assert_ne!(GetFocus(), query);
            assert!(FOCUS.get().inactive && FOCUS.get().child == query);
            ShowWindow(win.hwnd, SW_RESTORE);
            assert_eq!(IsIconic(win.hwnd), 0);
            SendMessageW(win.hwnd, WM_APP + 2, 0, 0);
            if GetActiveWindow() != win.hwnd {
                SendMessageW(win.hwnd, WM_ACTIVATE, WA_ACTIVE as usize, other as isize);
            }
            assert_eq!(GetFocus(), query);
            assert!(
                !FOCUS.get().minimizing && !FOCUS.get().inactive && FOCUS.get().child.is_null()
            );

            SetFocus(query);
            SendMessageW(win.hwnd, WM_ACTIVATE, WA_INACTIVE as usize, other as isize);
            SetFocus(other);
            model.panel = None;
            win.product
                .as_mut()
                .unwrap()
                .controls
                .sync(&model, 1280, 800, 1.0);
            SendMessageW(win.hwnd, WM_ACTIVATE, WA_ACTIVE as usize, other as isize);
            assert_eq!(GetFocus(), win.hwnd);

            model.panel = Some(crate::product_ui::Section {
                kind: crate::product_ui::Panel::Later,
                query: String::new(),
                items: vec![crate::product_ui::RowItem {
                    id: "link:a".into(),
                    label: "Saved trail".into(),
                }],
                selected: 0,
                pinned: false,
            });
            win.product
                .as_mut()
                .unwrap()
                .controls
                .sync(&model, 1280, 800, 1.0);
            SetFocus(remove);
            SendMessageW(win.hwnd, WM_ACTIVATE, WA_INACTIVE as usize, other as isize);
            SetFocus(other);
            EnableWindow(remove, 0);
            SendMessageW(win.hwnd, WM_ACTIVATE, WA_ACTIVE as usize, other as isize);
            assert_eq!(GetFocus(), win.hwnd);
            EnableWindow(remove, 1);

            win.product().focus_address(Some("ordinary cancel"));
            assert_eq!(GetFocus(), address);
            win.focus();
            let mut drained = Vec::new();
            win.drain_commands(&mut drained);
            win.product
                .as_mut()
                .unwrap()
                .controls
                .sync(&model, 1280, 800, 1.0);
            assert_eq!(GetFocus(), win.hwnd);
            assert_eq!(win.product().address(), model.url);

            win.product().focus_address(Some("click away"));
            assert_eq!(GetFocus(), address);
            SetFocus(library);
            drained.clear();
            win.drain_commands(&mut drained);
            assert_eq!(win.product().address(), model.url);

            win.product().focus_address(Some("stale draft"));
            SendMessageW(win.hwnd, WM_ACTIVATE, WA_INACTIVE as usize, other as isize);
            SetFocus(other);
            win.focus();
            SetFocus(other);
            win.product
                .as_mut()
                .unwrap()
                .controls
                .sync(&model, 1280, 800, 1.0);
            assert_eq!(win.product().address(), model.url);
            SendMessageW(win.hwnd, WM_ACTIVATE, WA_ACTIVE as usize, other as isize);
            assert_eq!(GetFocus(), win.hwnd);

            win.product().focus_address(Some("switch draft"));
            SendMessageW(win.hwnd, WM_ACTIVATE, WA_INACTIVE as usize, other as isize);
            SetFocus(other);
            model.tabs[0].active = false;
            model.tabs[1].active = true;
            model.url = "http://127.0.0.1:8080/page/t02".into();
            win.product
                .as_mut()
                .unwrap()
                .controls
                .sync(&model, 1280, 800, 1.0);
            assert_eq!(win.product().address(), model.url);
            SendMessageW(win.hwnd, WM_ACTIVATE, WA_ACTIVE as usize, other as isize);
            assert_eq!(GetFocus(), win.hwnd);

            drop(win);
            assert!(!active());

            let minimal = hidden_procedure_window("OdinActivateMinimalFixture", false);
            assert!(!active());
            let minimal_edit = GetDlgItem(minimal.hwnd, 4);
            SetFocus(minimal_edit);
            assert_eq!(GetFocus(), minimal_edit);
            SendMessageW(
                minimal.hwnd,
                WM_ACTIVATE,
                WA_INACTIVE as usize,
                other as isize,
            );
            SetFocus(other);
            SendMessageW(
                minimal.hwnd,
                WM_ACTIVATE,
                WA_ACTIVE as usize,
                other as isize,
            );
            assert_eq!(GetFocus(), minimal.hwnd);

            DestroyWindow(owned_popup);
            DestroyWindow(other);
        }
    }

    #[test]
    fn end_session_blocks_new_modals_and_discards_racing_modal_results() {
        assert_eq!(menu_selection(false, 1, 2), Some(0));
        assert_eq!(menu_selection(false, 0, 2), None);
        assert_eq!(menu_selection(false, 3, 2), None);
        assert_eq!(menu_selection(false, -1, 2), None);
        assert_eq!(menu_selection(true, 1, 2), None);

        assert_eq!(modal_result(false, IDYES), IDYES);
        assert_eq!(modal_result(false, IDCONTINUE), IDCONTINUE);
        assert_eq!(modal_result(true, IDYES), 0);
        assert_eq!(modal_result(true, IDTRYAGAIN), 0);
        assert_eq!(modal_result(true, IDCONTINUE), 0);

        unsafe {
            let drain_quit = || {
                let mut msg = MSG::default();
                let mut saw_quit = false;
                while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    if msg.message == WM_QUIT {
                        saw_quit = true;
                    }
                }
                saw_quit
            };
            let win = hidden_procedure_window("OdinEndSessionModalFixture", true);
            assert!(!drain_quit());
            assert_eq!(SendMessageW(win.hwnd, WM_QUERYENDSESSION, 0, 0), 1);
            assert!(!win.session_ending());
            assert!(!drain_quit());

            assert_eq!(SendMessageW(win.hwnd, WM_ENDSESSION, 0, 0), 0);
            assert!(!win.session_ending());
            assert!(!drain_quit());

            assert_eq!(SendMessageW(win.hwnd, WM_ENDSESSION, 1, 0), 0);
            assert!(win.session_ending());
            assert!(drain_quit());

            assert_eq!(
                win.choose(&[MenuItem::plain("Close tab")], &MenuAnchor::More),
                None
            );
            assert!(!win.confirm_removal("Atlas", "http://127.0.0.1:8080/page/t01"));
            assert!(!win.confirm_history_clear());
            assert!(!win.discard_edits());
            assert_eq!(
                win.quit_checkpoint_choice("disk full"),
                crate::runtime::QuitCheckpointChoice::Stay
            );
            win.details("Tab info");
            drop(win);
            assert!(!END_SESSION.with_borrow(|state| state.ending));
        }
    }

    #[test]
    fn product_minimize_and_restore_preserves_address_panel_and_list_focus() {
        let _lock = FOCUS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe {
            let mut win = hidden_procedure_window("OdinMinimizeRestoreFixture", true);
            let other = hidden_aux_window("OdinMinimizeOtherWindow", null_mut());
            let mut model = sample_model();
            win.product
                .as_mut()
                .unwrap()
                .controls
                .sync(&model, 1280, 800, 1.0);
            let hwnd = win.hwnd;
            let child = |id: i32| GetDlgItem(hwnd, id);
            let address = child(143);
            let library = child(100);
            let mut drained = Vec::new();

            for use_syscommand in [true, false] {
                win.product().focus_address(Some(""));
                for ch in "unfinished query".chars() {
                    SendMessageW(address, WM_CHAR, ch as usize, 1);
                }
                assert_eq!(GetFocus(), address);
                if use_syscommand {
                    SendMessageW(hwnd, WM_SYSCOMMAND, SC_MINIMIZE as usize, 0);
                } else {
                    ShowWindow(hwnd, SW_MINIMIZE);
                }
                assert_ne!(IsIconic(hwnd), 0);
                assert!(
                    FOCUS.get().minimizing && FOCUS.get().inactive && FOCUS.get().child == address
                );
                drained.clear();
                win.drain_commands(&mut drained);
                model.status = "Minimized update".into();
                win.product
                    .as_mut()
                    .unwrap()
                    .controls
                    .sync(&model, 1280, 800, 1.0);
                assert_eq!(win.product().address(), "unfinished query");

                SendMessageW(
                    hwnd,
                    WM_ACTIVATE,
                    (WA_ACTIVE as usize) | (1 << 16),
                    other as isize,
                );
                assert!(
                    FOCUS.get().minimizing && FOCUS.get().inactive && FOCUS.get().child == address
                );
                if use_syscommand {
                    SendMessageW(hwnd, WM_SYSCOMMAND, SC_RESTORE as usize, 0);
                } else {
                    ShowWindow(hwnd, SW_RESTORE);
                }
                assert_eq!(IsIconic(hwnd), 0);
                SetFocus(hwnd);
                assert_eq!(GetFocus(), hwnd);
                assert_eq!(GetActiveWindow(), hwnd);
                drained.clear();
                win.drain_commands(&mut drained);
                win.product
                    .as_mut()
                    .unwrap()
                    .controls
                    .sync(&model, 1280, 800, 1.0);
                assert_eq!(win.product().address(), "unfinished query");
                assert!(
                    FOCUS.get().minimizing && FOCUS.get().inactive && FOCUS.get().child == address
                );

                let _ = win.actions_inner().unwrap();
                assert_eq!(GetFocus(), address);
                assert!(
                    !FOCUS.get().minimizing && !FOCUS.get().inactive && FOCUS.get().child.is_null()
                );
                assert_eq!(win.product().address(), "unfinished query");
                SendMessageW(address, WM_CHAR, '!' as usize, 1);
                assert_eq!(win.product().address(), "unfinished query!");

                SetFocus(library);
                drained.clear();
                win.drain_commands(&mut drained);
                win.product
                    .as_mut()
                    .unwrap()
                    .controls
                    .sync(&model, 1280, 800, 1.0);
                assert_eq!(win.product().address(), model.url);
            }

            win.product().focus_address(Some(""));
            for ch in "inactive restore".chars() {
                SendMessageW(address, WM_CHAR, ch as usize, 1);
            }
            SendMessageW(hwnd, WM_SIZE, SIZE_MINIMIZED as usize, 0);
            SetFocus(other);
            assert_ne!(GetActiveWindow(), hwnd);
            SendMessageW(hwnd, WM_APP + 2, 0, 0);
            assert!(
                !FOCUS.get().minimizing && FOCUS.get().inactive && FOCUS.get().child == address
            );
            assert_eq!(GetFocus(), other);
            drained.clear();
            win.drain_commands(&mut drained);
            win.product
                .as_mut()
                .unwrap()
                .controls
                .sync(&model, 1280, 800, 1.0);
            assert_eq!(win.product().address(), "inactive restore");
            SendMessageW(hwnd, WM_ACTIVATE, WA_ACTIVE as usize, other as isize);
            assert_eq!(GetFocus(), address);
            assert_eq!(win.product().address(), "inactive restore");

            model.panel = Some(crate::product_ui::Section {
                kind: crate::product_ui::Panel::Edit,
                query: "unfinished query".into(),
                items: vec![crate::product_ui::RowItem {
                    id: "edit:submit".into(),
                    label: "Group name".into(),
                }],
                selected: 0,
                pinned: false,
            });
            win.product
                .as_mut()
                .unwrap()
                .controls
                .sync(&model, 1280, 800, 1.0);
            let query = child(158);
            for use_syscommand in [true, false] {
                SetFocus(query);
                assert_eq!(GetFocus(), query);
                if use_syscommand {
                    SendMessageW(hwnd, WM_SYSCOMMAND, SC_MINIMIZE as usize, 0);
                } else {
                    ShowWindow(hwnd, SW_MINIMIZE);
                }
                assert_ne!(IsIconic(hwnd), 0);
                assert!(
                    FOCUS.get().minimizing && FOCUS.get().inactive && FOCUS.get().child == query
                );
                if use_syscommand {
                    SendMessageW(hwnd, WM_SYSCOMMAND, SC_RESTORE as usize, 0);
                } else {
                    ShowWindow(hwnd, SW_RESTORE);
                }
                assert_eq!(IsIconic(hwnd), 0);
                SetFocus(hwnd);
                assert_eq!(GetFocus(), hwnd);
                SendMessageW(hwnd, WM_APP + 2, 0, 0);
                assert_eq!(GetFocus(), query);
                assert!(
                    !FOCUS.get().minimizing && !FOCUS.get().inactive && FOCUS.get().child.is_null()
                );
            }

            SetFocus(query);
            SendMessageW(hwnd, WM_SIZE, SIZE_MINIMIZED as usize, 0);
            SetFocus(other);
            model.panel = None;
            win.product
                .as_mut()
                .unwrap()
                .controls
                .sync(&model, 1280, 800, 1.0);
            SetFocus(hwnd);
            SendMessageW(hwnd, WM_APP + 2, 0, 0);
            assert_eq!(GetFocus(), hwnd);

            model.panel = Some(crate::product_ui::Section {
                kind: crate::product_ui::Panel::Settings,
                query: String::new(),
                items: vec![crate::product_ui::RowItem {
                    id: "setting:2".into(),
                    label: "Clear session history".into(),
                }],
                selected: 0,
                pinned: false,
            });
            win.product
                .as_mut()
                .unwrap()
                .controls
                .sync(&model, 1280, 800, 1.0);
            let results = child(163);
            for use_syscommand in [true, false] {
                SetFocus(results);
                assert_eq!(GetFocus(), results);
                if use_syscommand {
                    SendMessageW(hwnd, WM_SYSCOMMAND, SC_MINIMIZE as usize, 0);
                } else {
                    ShowWindow(hwnd, SW_MINIMIZE);
                }
                assert_ne!(IsIconic(hwnd), 0);
                assert!(
                    FOCUS.get().minimizing && FOCUS.get().inactive && FOCUS.get().child == results
                );
                if use_syscommand {
                    SendMessageW(hwnd, WM_SYSCOMMAND, SC_RESTORE as usize, 0);
                } else {
                    ShowWindow(hwnd, SW_RESTORE);
                }
                assert_eq!(IsIconic(hwnd), 0);
                SetFocus(hwnd);
                assert_eq!(GetFocus(), hwnd);
                if use_syscommand {
                    let _ = win.actions_inner().unwrap();
                } else {
                    SendMessageW(hwnd, WM_APP + 2, 0, 0);
                }
                assert_eq!(GetFocus(), results);
                assert!(
                    !FOCUS.get().minimizing && !FOCUS.get().inactive && FOCUS.get().child.is_null()
                );
            }

            model.panel = Some(crate::product_ui::Section {
                kind: crate::product_ui::Panel::Later,
                query: String::new(),
                items: vec![crate::product_ui::RowItem {
                    id: "link:a".into(),
                    label: "Saved trail".into(),
                }],
                selected: 0,
                pinned: false,
            });
            win.product
                .as_mut()
                .unwrap()
                .controls
                .sync(&model, 1280, 800, 1.0);
            let remove = child(167);
            SetFocus(remove);
            SendMessageW(hwnd, WM_SIZE, SIZE_MINIMIZED as usize, 0);
            SetFocus(hwnd);
            EnableWindow(remove, 0);
            SendMessageW(hwnd, WM_APP + 2, 0, 0);
            assert_eq!(GetFocus(), hwnd);
            EnableWindow(remove, 1);

            win.product().focus_address(Some("page wins"));
            SendMessageW(hwnd, WM_SIZE, SIZE_MINIMIZED as usize, 0);
            win.focus();
            SendMessageW(hwnd, WM_APP + 2, 0, 0);
            assert_eq!(GetFocus(), hwnd);
            win.product
                .as_mut()
                .unwrap()
                .controls
                .sync(&model, 1280, 800, 1.0);
            assert_eq!(win.product().address(), model.url);

            win.product().focus_address(Some("switch wins"));
            SendMessageW(hwnd, WM_SIZE, SIZE_MINIMIZED as usize, 0);
            SetFocus(hwnd);
            model.tabs[0].active = false;
            model.tabs[1].active = true;
            model.url = "http://127.0.0.1:8080/page/t02".into();
            win.product
                .as_mut()
                .unwrap()
                .controls
                .sync(&model, 1280, 800, 1.0);
            assert_eq!(win.product().address(), model.url);
            SendMessageW(hwnd, WM_APP + 2, 0, 0);
            assert_eq!(GetFocus(), hwnd);

            drop(win);
            assert!(!active());

            let minimal = hidden_procedure_window("OdinMinimizeMinimalFixture", false);
            let minimal_edit = GetDlgItem(minimal.hwnd, 4);
            SetFocus(minimal_edit);
            SendMessageW(minimal.hwnd, WM_SIZE, SIZE_MINIMIZED as usize, 0);
            assert!(FOCUS.get().owner.is_null() && FOCUS.get().child.is_null());
            DestroyWindow(other);
        }
    }

    #[test]
    fn product_late_activation_after_restore_preserves_live_child_and_guards_invalid_targets() {
        let _lock = FOCUS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        unsafe {
            let mut win = hidden_procedure_window("OdinLateActivateFixture", true);
            let other = hidden_aux_window("OdinLateActivateOtherWindow", null_mut());
            let mut model = sample_model();
            win.product
                .as_mut()
                .unwrap()
                .controls
                .sync(&model, 1280, 800, 1.0);
            let hwnd = win.hwnd;
            let child = |id: i32| GetDlgItem(hwnd, id);
            let address = child(143);
            let library = child(100);
            let mut drained = Vec::new();

            win.product().focus_address(Some(""));
            for ch in "late activation draft".chars() {
                SendMessageW(address, WM_CHAR, ch as usize, 1);
            }
            assert_eq!(GetFocus(), address);
            assert_eq!(GetActiveWindow(), hwnd);
            assert_eq!(IsIconic(hwnd), 0);
            SendMessageW(hwnd, WM_SIZE, SIZE_MINIMIZED as usize, 0);
            SendMessageW(hwnd, WM_APP + 2, 0, 0);
            assert_eq!(GetFocus(), address);
            assert!(
                !FOCUS.get().minimizing && !FOCUS.get().inactive && FOCUS.get().child.is_null()
            );

            SendMessageW(hwnd, WM_ACTIVATE, WA_ACTIVE as usize, other as isize);
            drained.clear();
            win.drain_commands(&mut drained);
            win.product
                .as_mut()
                .unwrap()
                .controls
                .sync(&model, 1280, 800, 1.0);
            assert_eq!(GetFocus(), address);
            assert_eq!(win.product().address(), "late activation draft");

            SetFocus(library);
            drained.clear();
            win.drain_commands(&mut drained);
            win.product
                .as_mut()
                .unwrap()
                .controls
                .sync(&model, 1280, 800, 1.0);
            assert_eq!(win.product().address(), model.url);

            model.panel = Some(crate::product_ui::Section {
                kind: crate::product_ui::Panel::Later,
                query: "trail".into(),
                items: vec![crate::product_ui::RowItem {
                    id: "link:a".into(),
                    label: "Saved trail".into(),
                }],
                selected: 0,
                pinned: false,
            });
            win.product
                .as_mut()
                .unwrap()
                .controls
                .sync(&model, 1280, 800, 1.0);
            let query = child(158);
            let results = child(163);
            let remove = child(167);

            for target in [query, results] {
                SetFocus(target);
                assert_eq!(GetFocus(), target);
                SendMessageW(hwnd, WM_SIZE, SIZE_MINIMIZED as usize, 0);
                SendMessageW(hwnd, WM_APP + 2, 0, 0);
                assert_eq!(GetFocus(), target);
                assert!(
                    !FOCUS.get().minimizing && !FOCUS.get().inactive && FOCUS.get().child.is_null()
                );
                SendMessageW(hwnd, WM_ACTIVATE, WA_ACTIVE as usize, other as isize);
                assert_eq!(GetFocus(), target);
            }

            SetFocus(query);
            SendMessageW(hwnd, WM_ACTIVATE, WA_INACTIVE as usize, other as isize);
            SetFocus(library);
            assert!(FOCUS.get().inactive && FOCUS.get().child == query);
            SendMessageW(hwnd, WM_ACTIVATE, WA_ACTIVE as usize, other as isize);
            assert_eq!(GetFocus(), query);

            SetFocus(query);
            ShowWindow(query, SW_HIDE);
            assert!(!is_restorable_child(hwnd, query));
            assert!(FOCUS.get().child.is_null());
            SendMessageW(hwnd, WM_ACTIVATE, WA_ACTIVE as usize, other as isize);
            assert_eq!(GetFocus(), hwnd);
            ShowWindow(query, SW_SHOWNA);

            SetFocus(remove);
            EnableWindow(remove, 0);
            assert!(!is_restorable_child(hwnd, remove));
            assert!(FOCUS.get().child.is_null());
            SendMessageW(hwnd, WM_ACTIVATE, WA_ACTIVE as usize, other as isize);
            assert_eq!(GetFocus(), hwnd);
            EnableWindow(remove, 1);

            win.focus();
            assert_eq!(GetFocus(), hwnd);
            assert!(FOCUS.get().child.is_null());
            SendMessageW(hwnd, WM_ACTIVATE, WA_ACTIVE as usize, other as isize);
            assert_eq!(GetFocus(), hwnd);

            DestroyWindow(other);
        }
    }
}
