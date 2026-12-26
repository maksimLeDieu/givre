//! The windows as the window manager tells them: which are open, put away, active, and on which workspace.
//! It speaks of a change at most every 150 ms (its `refresh`), so a program that has just started waits for the first answer.
use crate::{Res, etat::Vue};
use cosmic_protocols::{
    toplevel_info::v1::client::{zcosmic_toplevel_handle_v1::{self as poignee, ZcosmicToplevelHandleV1}, zcosmic_toplevel_info_v1::{self as info, ZcosmicToplevelInfoV1}},
    toplevel_management::v1::client::zcosmic_toplevel_manager_v1::{self as gestion, ZcosmicToplevelManagerV1},
};
use std::collections::HashMap;
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, backend::ObjectId, delegate_noop, event_created_child,
    globals::{GlobalList, GlobalListContents, registry_queue_init},
    protocol::{wl_registry::WlRegistry, wl_seat::{self, WlSeat}},
};
use wayland_protocols::ext::{
    foreign_toplevel_list::v1::client::{ext_foreign_toplevel_handle_v1::{self as fen, ExtForeignToplevelHandleV1}, ext_foreign_toplevel_list_v1::{self as liste, ExtForeignToplevelListV1}},
    workspace::v1::client::{ext_workspace_group_handle_v1::ExtWorkspaceGroupHandleV1, ext_workspace_handle_v1::{self as bureau, ExtWorkspaceHandleV1}, ext_workspace_manager_v1::{self as bureaux, ExtWorkspaceManagerV1}},
};

pub struct Fenetre {
    /// The same name for every program, as long as the window lives.
    pub id: String,
    pub app: String,
    pub titre: String,
    pub reduite: bool,
    pub active: bool,
    pub plein: bool,
    pub grande: bool,
    pub collee: bool,
    /// The window manager has told its state.
    pub connue: bool,
    sur: Vec<ObjectId>,
    ext: ExtForeignToplevelHandleV1,
    cosmic: ZcosmicToplevelHandleV1,
}

pub struct Monde {
    /// From the bottom one to the top one, as far as it is known: the window used last is on top (COSMIC raises the one it activates).
    pub fenetres: Vec<Fenetre>,
    bureaux: HashMap<ObjectId, bool>,
    info: ZcosmicToplevelInfoV1,
    gestion: ZcosmicToplevelManagerV1,
    pub siege: WlSeat,
}

impl Monde {
    /// The workspaces are asked first, or the windows could not name theirs.
    pub fn ouvre(conn: &Connection) -> Res<(GlobalList, EventQueue<Monde>, Monde)> {
        let (g, q) = registry_queue_init::<Monde>(conn)?;
        let h = q.handle();
        let _: ExtWorkspaceManagerV1 = g.bind(&h, 1..=1, ())?;
        let m = Monde { fenetres: vec![], bureaux: HashMap::new(), info: g.bind(&h, 3..=3, ())?, gestion: g.bind(&h, 2..=4, ())?, siege: g.bind(&h, 1..=7, ())? };
        let _: ExtForeignToplevelListV1 = g.bind(&h, 1..=1, ())?;
        Ok((g, q, m))
    }
    pub fn pret(&self) -> bool { self.fenetres.iter().all(|f| f.connue && !f.id.is_empty()) }
    pub fn active(&self) -> Option<&Fenetre> { self.fenetres.iter().find(|f| f.active && !f.reduite) }
    fn ici(&self, f: &Fenetre) -> bool { f.collee || f.sur.iter().any(|b| self.bureaux.get(b) == Some(&true)) }
    pub fn vues(&self) -> Vec<Vue> {
        let mut v: Vec<Vue> = self.fenetres.iter().filter(|f| f.connue).map(|f| Vue { id: f.id.clone(), ici: self.ici(f), reduite: f.reduite, active: f.active }).collect();
        v.sort_by_key(|v| v.active); // stable: only the active one goes to the top
        v
    }
    fn vers(&self, id: &str, f: impl Fn(&ZcosmicToplevelManagerV1, &ZcosmicToplevelHandleV1)) { if let Some(x) = self.fenetres.iter().find(|x| x.id == id) { f(&self.gestion, &x.cosmic) } }
    /// From the top one down: a dialog goes before its window, which COSMIC refuses to put away as long as its dialog is there.
    /// Our list changes at once, so that two quick presses are one round trip even before the window manager has answered.
    pub fn range(&mut self, ids: &[String]) {
        for i in ids.iter().rev() { self.vers(i, |g, c| g.set_minimized(c)) }
        for f in self.fenetres.iter_mut().filter(|f| ids.contains(&f.id)) { (f.reduite, f.active) = (true, false) }
    }
    /// From the bottom one up: each one that comes back is put on top.
    pub fn remet(&mut self, ids: &[String], active: Option<&str>) {
        for i in ids { self.vers(i, |g, c| g.unset_minimized(c)) }
        if let Some(a) = active { self.vers(a, |g, c| g.activate(c, &self.siege)) }
        for i in ids.iter().map(String::as_str).chain(active) { self.dessus(|f| f.id == i) }
        for f in self.fenetres.iter_mut().filter(|f| ids.contains(&f.id)) { (f.reduite, f.active) = (false, active == Some(f.id.as_str())) }
    }
    fn dessus(&mut self, q: impl Fn(&Fenetre) -> bool) { if let Some(i) = self.fenetres.iter().position(q) { let f = self.fenetres.remove(i); self.fenetres.push(f) } }
    fn ext(&mut self, o: &ExtForeignToplevelHandleV1) -> Option<&mut Fenetre> { self.fenetres.iter_mut().find(|f| &f.ext == o) }
    fn cosmic(&mut self, o: &ZcosmicToplevelHandleV1) -> Option<&mut Fenetre> { self.fenetres.iter_mut().find(|f| &f.cosmic == o) }
}

impl Dispatch<ExtForeignToplevelListV1, ()> for Monde {
    fn event(m: &mut Self, _: &ExtForeignToplevelListV1, e: liste::Event, _: &(), _: &Connection, q: &QueueHandle<Self>) {
        if let liste::Event::Toplevel { toplevel } = e {
            let cosmic = m.info.get_cosmic_toplevel(&toplevel, q, ());
            m.fenetres.push(Fenetre { id: String::new(), app: String::new(), titre: String::new(), reduite: false, active: false, plein: false, grande: false, collee: false, connue: false, sur: vec![], ext: toplevel, cosmic });
        }
    }
    event_created_child!(Monde, ExtForeignToplevelListV1, [liste::EVT_TOPLEVEL_OPCODE => (ExtForeignToplevelHandleV1, ())]);
}
impl Dispatch<ExtForeignToplevelHandleV1, ()> for Monde {
    fn event(m: &mut Self, o: &ExtForeignToplevelHandleV1, e: fen::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match e {
            fen::Event::Closed => { if let Some(i) = m.fenetres.iter().position(|f| &f.ext == o) { let f = m.fenetres.remove(i); f.cosmic.destroy(); f.ext.destroy() } }
            fen::Event::Identifier { identifier } => { if let Some(f) = m.ext(o) { f.id = identifier } }
            fen::Event::AppId { app_id } => { if let Some(f) = m.ext(o) { f.app = app_id } }
            fen::Event::Title { title } => { if let Some(f) = m.ext(o) { f.titre = title } }
            _ => {}
        }
    }
}
impl Dispatch<ZcosmicToplevelHandleV1, ()> for Monde {
    fn event(m: &mut Self, o: &ZcosmicToplevelHandleV1, e: poignee::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match e {
            poignee::Event::State { state } => {
                let Some(f) = m.cosmic(o) else { return };
                let est = |n: poignee::State| state.chunks_exact(4).any(|c| u32::from_ne_bytes([c[0], c[1], c[2], c[3]]) == n as u32);
                let avant = f.active;
                f.connue = true;
                (f.reduite, f.active, f.plein, f.grande, f.collee) = (est(poignee::State::Minimized), est(poignee::State::Activated), est(poignee::State::Fullscreen), est(poignee::State::Maximized), est(poignee::State::Sticky));
                if f.active && !avant { m.dessus(|f| &f.cosmic == o) }
            }
            poignee::Event::ExtWorkspaceEnter { workspace } => { if let Some(f) = m.cosmic(o) { f.sur.push(workspace.id()) } }
            poignee::Event::ExtWorkspaceLeave { workspace } => { if let Some(f) = m.cosmic(o) { f.sur.retain(|b| *b != workspace.id()) } }
            _ => {}
        }
    }
}
impl Dispatch<ExtWorkspaceManagerV1, ()> for Monde {
    fn event(_: &mut Self, _: &ExtWorkspaceManagerV1, _: bureaux::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
    event_created_child!(Monde, ExtWorkspaceManagerV1, [
        bureaux::EVT_WORKSPACE_GROUP_OPCODE => (ExtWorkspaceGroupHandleV1, ()), bureaux::EVT_WORKSPACE_OPCODE => (ExtWorkspaceHandleV1, ())
    ]);
}
impl Dispatch<ExtWorkspaceHandleV1, ()> for Monde {
    fn event(m: &mut Self, o: &ExtWorkspaceHandleV1, e: bureau::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match e {
            bureau::Event::State { state } => { m.bureaux.insert(o.id(), matches!(state, WEnum::Value(s) if s.contains(bureau::State::Active))); }
            bureau::Event::Removed => { m.bureaux.remove(&o.id()); o.destroy() }
            _ => {}
        }
    }
}
// version 1 of the list only: we ask for 3, it never comes
impl Dispatch<ZcosmicToplevelInfoV1, ()> for Monde {
    fn event(_: &mut Self, _: &ZcosmicToplevelInfoV1, _: info::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
    event_created_child!(Monde, ZcosmicToplevelInfoV1, [info::EVT_TOPLEVEL_OPCODE => (ZcosmicToplevelHandleV1, ())]);
}
impl Dispatch<ZcosmicToplevelManagerV1, ()> for Monde { fn event(_: &mut Self, _: &ZcosmicToplevelManagerV1, _: gestion::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {} }
impl Dispatch<WlSeat, ()> for Monde { fn event(_: &mut Self, _: &WlSeat, _: wl_seat::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {} }
impl Dispatch<WlRegistry, GlobalListContents> for Monde { fn event(_: &mut Self, _: &WlRegistry, _: wayland_client::protocol::wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {} }
delegate_noop!(Monde: ignore ExtWorkspaceGroupHandleV1);
