//! Stanje aplikacije i sve što ga menja. Izgled je u `view.rs`.

use crate::curves::{Chart, Curve, StartPoint};
use crate::geometry::{self, Point, Viewport};
use crate::paint::{Overlay, Severity};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::notification::Notification;
use gpui_kit::*;
use openetap_core::catalog::{self, catalog, defaults};
use openetap_core::checks::{self, Check, CheckKind, Checks};
use openetap_core::loadflow::{self, LoadFlow};
use openetap_core::model::{VectorGroup, parse_quantity};
use openetap_core::report::{self, num};
use openetap_core::shortcircuit::{self, Case, ShortCircuit};
use openetap_core::standard::{Standard, key, shown};
use openetap_core::starting::{self, Start};
use openetap_core::{Id, Kind, Network, db};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

gpui_kit::actions!([
    New,
    Open,
    Save,
    SaveAs,
    ExportReport,
    Quit,
    Undo,
    Redo,
    Delete,
    Cancel,
    ZoomToFit,
    ZoomIn,
    ZoomOut,
    RunLoadFlow,
    RunShortCircuit,
    RunCableCheck,
    RunMotorStart,
]);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tool {
    Select,
    Bus,
    Grid,
    Generator,
    Load,
    Motor,
    Capacitor,
    Line,
    Transformer,
}

impl Tool {
    pub const ALL: [Tool; 9] = [
        Tool::Select,
        Tool::Bus,
        Tool::Grid,
        Tool::Generator,
        Tool::Load,
        Tool::Motor,
        Tool::Capacitor,
        Tool::Line,
        Tool::Transformer,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Tool::Select => "Izbor",
            Tool::Bus => "Sabirnica",
            Tool::Grid => "Kruta mreža",
            Tool::Generator => "Generator",
            Tool::Load => "Potrošač",
            Tool::Motor => "Motor",
            Tool::Capacitor => "Kondenzator",
            Tool::Line => "Vod",
            Tool::Transformer => "Transformator",
        }
    }

    /// Element koji alat pravi, sa početnim vrednostima za dati napon.
    pub fn kind(self, bus: Id, vn_kv: f64) -> Option<Kind> {
        Some(match self {
            Tool::Select => return None,
            Tool::Bus => defaults::bus(vn_kv),
            Tool::Grid => defaults::grid(bus, vn_kv),
            Tool::Generator => defaults::generator(bus, vn_kv),
            Tool::Load => defaults::load(bus, vn_kv),
            Tool::Motor => defaults::motor(bus, vn_kv),
            Tool::Capacitor => defaults::capacitor(bus, vn_kv),
            Tool::Line => defaults::line(bus, bus, vn_kv),
            Tool::Transformer => defaults::transformer(bus, bus, vn_kv, vn_kv),
        })
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Study {
    LoadFlow,
    ShortCircuit(Case),
    Cables,
    Starting,
}

pub enum Outcome {
    LoadFlow(Box<LoadFlow>),
    ShortCircuit(ShortCircuit),
    Cables(Box<Checks>),
    Starting(Vec<Start>),
}

pub enum Drag {
    Pan {
        last: Point,
        moved: bool,
    },
    /// `grab` je razmak između miša i centra elementa.
    Move {
        id: Id,
        grab: Point,
        before: Box<Network>,
    },
}

/// Polje panela sa osobinama vezano za polje elementa.
pub struct FieldInput {
    pub label: SharedString,
    pub unit: &'static str,
    /// Prikazuje se samo uz `show_extra`.
    pub extra: bool,
    pub input: Entity<InputState>,
    pub error: Option<SharedString>,
}

pub struct Workspace {
    pub net: Network,
    saved: Network,
    pub path: Option<PathBuf>,
    undo: Vec<Network>,
    redo: Vec<Network>,
    /// Uzastopno kucanje u isto polje je jedan korak za poništavanje.
    typing_in: Option<(Option<Id>, usize)>,

    pub tool: Tool,
    pub selection: Option<Id>,
    pub hovered: Option<Id>,
    pub pending: Option<Id>,
    pub mouse: Point,
    pub drag: Option<Drag>,
    pub view: Viewport,
    pub canvas_bounds: Rc<Cell<Bounds<Pixels>>>,
    pub fit_requested: bool,
    pub canvas_focus: FocusHandle,
    new_bus_kv: f64,

    /// Dok je proračun izabran, rezultati prate svaku izmenu mreže.
    pub study: Option<Study>,
    pub outcome: Option<Result<Outcome, SharedString>>,
    pub steps: SharedString,
    /// Mesto kvara za metodu impedansi: poslednja izabrana sabirnica.
    pub fault_bus: Option<Id>,
    pub tab: usize,

    /// Zašto baza nije otvorena.
    pub database_error: Option<String>,
    /// Prikazane su i pojedinačne vrednosti standarda.
    pub show_standard: bool,
    /// Prikazani su i ređe korišćeni podaci voda.
    pub show_extra: bool,
    pub standard_name: Entity<InputState>,
    pub name_input: Entity<InputState>,
    pub fields: Vec<FieldInput>,
    input_subscriptions: Vec<Subscription>,
}

impl Workspace {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let net: Network = catalog().examples[0].build().unwrap_or_default();
        let canvas_focus = cx.focus_handle();
        canvas_focus.focus(window, cx);
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            this.update(cx, |this, cx| {
                if !this.is_dirty() {
                    return true;
                }
                this.confirm_discard(window, cx, |_, window, _| window.remove_window());
                false
            })
            .unwrap_or(true)
        });
        let new_bus_kv = net.standard.value(key::BUS_KV);
        let mut this = Self {
            saved: net.clone(),
            net,
            path: None,
            undo: vec![],
            redo: vec![],
            typing_in: None,
            tool: Tool::Select,
            selection: None,
            hovered: None,
            pending: None,
            mouse: (0.0, 0.0),
            drag: None,
            view: Viewport { pan: (0.0, 0.0), zoom: 1.0 },
            canvas_bounds: Rc::default(),
            fit_requested: true,
            canvas_focus,
            new_bus_kv,
            study: Some(Study::LoadFlow),
            outcome: None,
            steps: "".into(),
            fault_bus: None,
            tab: 0,
            database_error: None,
            show_standard: false,
            show_extra: false,
            standard_name: cx.new(|cx| InputState::new(window, cx)),
            name_input: cx.new(|cx| InputState::new(window, cx)),
            fields: vec![],
            input_subscriptions: vec![],
        };
        this.rebuild_inspector(window, cx);
        this.recompute();
        this
    }

    pub fn is_dirty(&self) -> bool {
        self.net != self.saved
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    // --- Izmene mreže ---

    /// Jedini put kojim se mreža menja: pamti prethodno stanje i ponovo računa.
    pub fn edit(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Network)) {
        let before = self.net.clone();
        change(&mut self.net);
        self.typing_in = None;
        self.commit(before, cx);
    }

    fn commit(&mut self, before: Network, cx: &mut Context<Self>) {
        if before != self.net {
            self.undo.push(before);
            self.redo.clear();
            self.recompute();
        }
        cx.notify();
    }

    fn step_history(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (from, to) =
            if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        let Some(net) = from.pop() else { return };
        to.push(std::mem::replace(&mut self.net, net));
        self.typing_in = None;
        self.drag = None;
        self.pending = None;
        let selection = self.selection.filter(|&id| self.net.get(id).is_some());
        self.select(selection, window, cx);
        self.recompute();
    }

    pub fn undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        self.step_history(true, window, cx);
    }

    pub fn redo(&mut self, _: &Redo, window: &mut Window, cx: &mut Context<Self>) {
        self.step_history(false, window, cx);
    }

    pub fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.selection {
            self.drag = None;
            self.pending = None;
            self.edit(cx, |net| net.remove(id));
            self.select(None, window, cx);
        }
    }

    pub fn cancel(&mut self, _: &Cancel, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Drag::Move { before, .. }) = self.drag.take() {
            self.net = *before;
        } else if self.pending.take().is_none() {
            if self.tool == Tool::Select {
                self.select(None, window, cx);
            }
            self.tool = Tool::Select;
        }
        cx.notify();
    }

    pub fn pick_tool(&mut self, tool: Tool, window: &mut Window, cx: &mut Context<Self>) {
        self.tool = tool;
        self.pending = None;
        self.canvas_focus.focus(window, cx);
        cx.notify();
    }

    pub fn select(&mut self, id: Option<Id>, window: &mut Window, cx: &mut Context<Self>) {
        self.selection = id;
        if let Some(bus) = id.filter(|&id| self.net.get(id).is_some_and(|e| e.bus_vn().is_some())) {
            self.fault_bus = Some(bus);
        }
        self.typing_in = None;
        self.rebuild_inspector(window, cx);
        cx.notify();
    }

    // --- Panel sa osobinama ---

    pub fn rebuild_inspector(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let element = self.selection.and_then(|id| self.net.get(id).cloned());
        let id = element.as_ref().map(|e| e.id);
        let name = element.as_ref().map_or(self.net.name.clone(), |e| e.name.clone());
        self.input_subscriptions.clear();
        self.name_input = cx.new(|cx| InputState::new(window, cx).default_value(name));
        self.input_subscriptions.push(cx.subscribe(
            &self.name_input,
            move |this, input, event, cx| {
                if !matches!(event, InputEvent::Change) {
                    return;
                }
                let name = input.read(cx).value().trim().to_string();
                if name.is_empty() {
                    return;
                }
                this.edit_typing::<()>((id, usize::MAX), cx, |net| {
                    match id {
                        Some(id) => {
                            if let Some(e) = net.get_mut(id) {
                                e.name = name;
                            }
                        }
                        None => net.name = name,
                    }
                    Ok(())
                })
                .ok();
            },
        ));
        self.fields.clear();
        let Some(mut element) = element else {
            return self.rebuild_standard_inputs(window, cx);
        };
        let vn = self.net.vn_at(&element);
        for (index, field) in element.fields(vn).into_iter().enumerate() {
            self.add_field(index, field.label.into(), field.unit, field.text(), window, cx);
            self.fields[index].extra = field.extra;
        }
    }

    fn add_field(
        &mut self,
        index: usize,
        label: SharedString,
        unit: &'static str,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(value));
        let on_change = move |this: &mut Self,
                              input: &Entity<InputState>,
                              event: &InputEvent,
                              window: &mut Window,
                              cx: &mut Context<Self>| {
            if matches!(event, InputEvent::Change) {
                let text = input.read(cx).value();
                this.field_changed(index, &text, window, cx);
            }
        };
        self.input_subscriptions.push(cx.subscribe_in(&input, window, on_change));
        self.fields.push(FieldInput { label, unit, extra: false, input, error: None });
    }

    // --- Standard ---

    /// Polja za vrednosti standarda, dok nije izabran nijedan element.
    fn rebuild_standard_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.net.standard.name.clone();
        self.standard_name = cx.new(|cx| InputState::new(window, cx).default_value(name));
        self.input_subscriptions.push(cx.subscribe(
            &self.standard_name,
            |this, input, event, cx| {
                let name = input.read(cx).value().trim().to_string();
                if matches!(event, InputEvent::Change) && !name.is_empty() {
                    this.edit_typing::<()>((None, usize::MAX - 1), cx, |net| {
                        net.standard.name = name;
                        Ok(())
                    })
                    .ok();
                }
            },
        ));
        if self.show_standard {
            for (i, f) in self.net.standard.fields(&catalog().parameters).into_iter().enumerate() {
                self.add_field(i, f.label.into(), f.unit, shown(f.value), window, cx);
            }
        }
    }

    fn standard_field_changed(
        &mut self,
        index: usize,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let fields = self.net.standard.fields(&catalog().parameters);
        let Some(field) = fields.into_iter().nth(index) else { return };
        let result = match parse_quantity(text, field.unit) {
            Some(value) => self.edit_typing((None, index), cx, |net| {
                net.set_standard_value(field.key, field.step, value)
            }),
            None => Err("mora biti broj".into()),
        };
        self.fields[index].error = result.err().map(Into::into);
        self.new_bus_kv = self.net.standard.value(key::BUS_KV);
        let name = self.net.standard.name.clone();
        if self.standard_name.read(cx).value() != name {
            self.standard_name.update(cx, |input, cx| input.set_value(name, window, cx));
        }
        cx.notify();
    }

    pub fn toggle_standard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_standard = !self.show_standard;
        self.rebuild_inspector(window, cx);
        cx.notify();
    }

    pub fn use_standard(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(standard) = catalog().standard(id) else { return };
        self.edit(cx, |net| net.use_standard(standard));
        self.new_bus_kv = standard.value(key::BUS_KV);
        self.rebuild_inspector(window, cx);
    }

    /// Standard iz mreže je isti kao u bazi.
    pub fn standard_is_saved(&self) -> bool {
        catalog().standards.contains(&self.net.standard)
    }

    pub fn save_standard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let saved = database().and_then(|path| db::save_standard(path, &self.net.standard));
        match saved {
            Ok(id) => {
                self.edit(cx, |net| net.standard.id = id);
                self.reload_database(window, cx);
            }
            Err(e) => window.push_notification(Notification::error(e), cx),
        }
    }

    pub fn make_standard_default(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match database().and_then(|path| db::set_default_standard(path, &self.net.standard.id)) {
            Ok(()) => self.reload_database(window, cx),
            Err(e) => window.push_notification(Notification::error(e), cx),
        }
    }

    /// Čita bazu ponovo, npr. pošto su u nju upisani novi kablovi ili uređaji.
    pub fn reload_database(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match database().and_then(db::load) {
            Ok(new) => {
                catalog::install(new);
                self.recompute();
                self.rebuild_inspector(window, cx);
            }
            Err(e) => window.push_notification(Notification::error(e), cx),
        }
        cx.notify();
    }

    fn field_changed(
        &mut self,
        index: usize,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.selection else {
            return self.standard_field_changed(index, text, window, cx);
        };
        let unit = self.fields.get(index).map_or("", |f| f.unit);
        let result = match parse_quantity(text, unit) {
            Some(value) => {
                self.edit_typing((Some(id), index), cx, |net| net.set_field(id, index, value))
            }
            None => Err("mora biti broj"),
        };
        if let Some(Kind::Bus { vn_kv, .. }) = self.net.get(id).map(|e| &e.kind) {
            self.new_bus_kv = *vn_kv;
        }
        if let Some(field) = self.fields.get_mut(index) {
            field.error = result.err().map(Into::into);
        }
        self.refresh_linked_fields(index, window, cx);
        cx.notify();
    }

    /// Polja vezana za isto podešavanje (struja i snaga, naponi i prenosni odnos)
    /// prate ono u koje se kuca. Samo to polje se ne dira.
    fn refresh_linked_fields(
        &mut self,
        edited: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.fields.get(edited).is_none_or(|f| f.error.is_some()) {
            return;
        }
        let Some(mut element) = self.selection.and_then(|id| self.net.get(id).cloned()) else {
            return;
        };
        let vn = self.net.vn_at(&element);
        for (i, field) in element.fields(vn).iter().enumerate() {
            let Some(shown) = self.fields.get_mut(i).filter(|_| i != edited) else { continue };
            let current = parse_quantity(&shown.input.read(cx).value(), shown.unit);
            let value = field.value();
            if current.is_none_or(|c| (c - value).abs() > 1e-6 * value.abs()) {
                shown.input.update(cx, |input, cx| input.set_value(field.text(), window, cx));
                shown.error = None;
            }
        }
    }

    /// Menja spregu i uz nju uobičajen odnos Z0/Z1.
    pub fn set_vector_group(
        &mut self,
        new: VectorGroup,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_selected(window, cx, |e| {
            if let Kind::Transformer { group, z0z1, .. } = &mut e.kind
                && *group != new
            {
                (*group, *z0z1) = (new, catalog().typical_z0z1(new));
            }
        });
    }

    /// Krive uređaja iz provere kablova, i zaleti motora iza njih.
    pub fn chart(&self) -> Option<Chart> {
        let Some(Ok(Outcome::Cables(checks))) = &self.outcome else { return None };
        // Zaštićeni elementi: kablovi sa svojom izdržljivošću, i prekidači.
        let cables = checks.lines.iter().map(|(id, c)| {
            (*id, c.protection, c.ik_max_a, c.get(CheckKind::Thermal).map_or(0.0, |t| t.right))
        });
        let breakers = checks.breakers.iter().map(|(id, c)| (*id, c.protection, c.ik_max_a, 0.0));
        let all: Vec<_> = cables.chain(breakers).collect();
        // Uz izabrani idu samo on i susedi sa kojima mora biti selektivan.
        let near = |id: Id| match self.selection {
            Some(chosen) if all.iter().any(|(l, p, ..)| *l == chosen && p.is_some()) => {
                id == chosen
                    || checks.selectivity.iter().any(|s| {
                        [(s.upstream, s.downstream), (s.downstream, s.upstream)]
                            .contains(&(id, chosen))
                    })
            }
            _ => true,
        };
        let curves: Vec<Curve> = all
            .iter()
            .filter(|(id, ..)| near(*id))
            .filter_map(|&(id, protection, ik_max_a, cable)| {
                let protection = protection?;
                Some(Curve {
                    name: format!(
                        "{}: {}, Ir = {} A",
                        self.net.name_of(id),
                        protection.device.name,
                        shown(protection.ir_a)
                    ),
                    protection,
                    ik_max_a,
                    cable,
                })
            })
            .collect();
        if curves.is_empty() {
            return None;
        }
        let visible = |s: &&Start| {
            near(s.motor) || checks.lines.iter().any(|(id, c)| near(*id) && c.end == s.bus)
        };
        let starts = starting::solve(&self.net)
            .unwrap_or_default()
            .iter()
            .filter(visible)
            .map(|s| StartPoint {
                name: self.net.name_of(s.motor).into(),
                in_a: s.in_a,
                start_a: s.start_a,
                time_s: s.time_s,
            })
            .collect();
        Some(Chart { curves, starts })
    }

    /// Uz izabrani potrošač ili motor dodaje kondenzator potrebne snage.
    pub fn add_compensation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.selection.and_then(|id| self.net.get(id)) else { return };
        let Some(c) = checks::compensation(&self.net, e) else { return };
        let (bus, x) = (e.kind.buses()[0], e.x);
        let (x, y) = geometry::place_on_bus(&self.net, bus, x, false);
        let vn_kv = self.net.vn(bus);
        // Na 0,1 kvar, kao što se i upisuje u polje.
        let q_mvar = (c.qc_mvar * 1e4).round() / 1e4;
        self.edit(cx, |net| {
            net.add(defaults::capacitor_of(bus, vn_kv, q_mvar), x, y);
        });
        self.rebuild_inspector(window, cx);
    }

    pub fn set_conductor(
        &mut self,
        material: &str,
        section_mm2: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.selection else { return };
        self.edit(cx, |net| net.set_conductor(id, material, section_mm2));
        self.rebuild_inspector(window, cx);
    }

    pub fn match_transformer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.selection else { return };
        self.edit(cx, |net| net.match_transformer_to_buses(id));
        self.rebuild_inspector(window, cx);
    }

    /// Mesto kvara i ceo postupak metode impedansi za njega.
    pub fn impedance_method(&self) -> Option<(Id, String)> {
        let Some(Ok(Outcome::ShortCircuit(sc))) = &self.outcome else { return None };
        let bus = self
            .fault_bus
            .filter(|&b| self.net.get(b).is_some())
            .or_else(|| sc.buses.keys().next_back().copied())?;
        Some((bus, report::to_markdown(&report::impedance_method(&self.net, sc, bus))))
    }

    fn edit_typing<E>(
        &mut self,
        target: (Option<Id>, usize),
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Network) -> Result<(), E>,
    ) -> Result<(), E> {
        let before = self.net.clone();
        change(&mut self.net)?;
        if self.typing_in == Some(target) {
            self.redo.clear();
            self.recompute();
            cx.notify();
        } else if before != self.net {
            self.commit(before, cx);
            self.typing_in = Some(target);
        }
        Ok(())
    }

    /// Izmena izabranog elementa van polja za unos (tip, uključenost).
    pub fn edit_selected(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut openetap_core::Element),
    ) {
        let Some(id) = self.selection else { return };
        self.edit(cx, |net| {
            if let Some(e) = net.get_mut(id) {
                change(e);
            }
            net.update_resistances();
        });
        if let Some(Kind::Bus { vn_kv, .. }) = self.net.get(id).map(|e| &e.kind) {
            self.new_bus_kv = *vn_kv;
        }
        self.rebuild_inspector(window, cx);
    }

    // --- Miš na platnu ---

    fn local(&self, position: gpui_kit::Point<Pixels>) -> Point {
        let origin = self.canvas_bounds.get().origin;
        ((position.x - origin.x).into(), (position.y - origin.y).into())
    }

    fn tolerance(&self) -> f32 {
        6.0 / self.view.zoom
    }

    pub fn mouse_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.canvas_focus.focus(window, cx);
        let screen = self.local(e.position);
        let world = self.view.to_world(screen);
        self.mouse = world;
        if e.button == MouseButton::Middle {
            self.drag = Some(Drag::Pan { last: screen, moved: true });
            return;
        }
        if self.tool != Tool::Select {
            self.place(world, e.modifiers.shift, window, cx);
            return;
        }
        match geometry::hit(&self.net, world, self.tolerance()) {
            Some(id) => {
                let center = self.net.get(id).map_or((0.0, 0.0), |e| (e.x, e.y));
                self.drag = Some(Drag::Move {
                    id,
                    grab: (world.0 - center.0, world.1 - center.1),
                    before: Box::new(self.net.clone()),
                });
                if self.selection != Some(id) {
                    self.select(Some(id), window, cx);
                }
            }
            None => self.drag = Some(Drag::Pan { last: screen, moved: false }),
        }
    }

    pub fn mouse_move(&mut self, e: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let screen = self.local(e.position);
        let world = self.view.to_world(screen);
        self.mouse = world;
        if e.pressed_button.is_none() && self.drag.is_some() {
            // Dugme je pušteno van prozora.
            self.finish_drag(cx);
        }
        match &mut self.drag {
            Some(Drag::Pan { last, moved }) => {
                let delta = (screen.0 - last.0, screen.1 - last.1);
                *moved |= delta.0.abs() + delta.1.abs() > 0.0;
                *last = screen;
                self.view.pan.0 += delta.0;
                self.view.pan.1 += delta.1;
                cx.notify();
            }
            Some(Drag::Move { id, grab, .. }) => {
                let (id, target) = (*id, geometry::snap((world.0 - grab.0, world.1 - grab.1)));
                let Some(element) = self.net.get(id) else { return };
                let delta = (target.0 - element.x, target.1 - element.y);
                if delta != (0.0, 0.0) {
                    geometry::move_by(&mut self.net, id, delta);
                    cx.notify();
                }
            }
            None => {
                let hovered = match self.tool {
                    Tool::Select => geometry::hit(&self.net, world, self.tolerance()),
                    Tool::Bus => None,
                    _ => geometry::hit_bus(&self.net, world, self.tolerance() * 2.0),
                };
                if hovered != self.hovered || self.pending.is_some() {
                    self.hovered = hovered;
                    cx.notify();
                }
            }
        }
    }

    pub fn mouse_up(&mut self, _: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Drag::Pan { moved: false, .. }) = self.drag {
            self.select(None, window, cx);
        }
        self.finish_drag(cx);
    }

    fn finish_drag(&mut self, cx: &mut Context<Self>) {
        if let Some(Drag::Move { before, .. }) = self.drag.take() {
            self.commit(*before, cx);
        }
    }

    pub fn scroll(&mut self, e: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let delta = e.delta.pixel_delta(px(20.0));
        let (dx, dy): (f32, f32) = (delta.x.into(), delta.y.into());
        // Točkić miša zumira, a dva prsta po tačpedu pomeraju.
        if e.modifiers.secondary(cx) || !e.delta.precise() {
            let at = self.local(e.position);
            self.view.zoom_at(at, (dy * 0.005).exp());
        } else {
            self.view.pan.0 += dx;
            self.view.pan.1 += dy;
        }
        cx.notify();
    }

    pub fn pinch(&mut self, e: &PinchEvent, _: &mut Window, cx: &mut Context<Self>) {
        let at = self.local(e.position);
        self.view.zoom_at(at, 1.0 + e.delta);
        cx.notify();
    }

    pub fn zoom(&mut self, factor: f32, cx: &mut Context<Self>) {
        let size = self.canvas_bounds.get().size;
        self.view.zoom_at((f32::from(size.width) / 2.0, f32::from(size.height) / 2.0), factor);
        cx.notify();
    }

    fn place(&mut self, world: Point, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
        let tool = self.tool;
        if tool == Tool::Bus {
            let (x, y) = geometry::snap(world);
            let kind = defaults::bus(self.new_bus_kv);
            return self.insert(kind, x, y, keep, window, cx);
        }
        let Some(bus) = geometry::hit_bus(&self.net, world, self.tolerance() * 2.0) else {
            let hint = match self.net.active_buses().is_empty() {
                true => "Prvo postavi sabirnicu, pa element veži na nju.",
                false => "Klikni na sabirnicu na koju ide element.",
            };
            window.push_notification(Notification::info(hint), cx);
            return;
        };
        let vn = self.net.vn(bus);
        if !matches!(tool, Tool::Line | Tool::Transformer) {
            let above = matches!(tool, Tool::Grid | Tool::Generator);
            let (x, y) = geometry::place_on_bus(&self.net, bus, world.0, above);
            if let Some(kind) = tool.kind(bus, vn) {
                self.insert(kind, x, y, keep, window, cx);
            }
            return;
        }
        let Some(first) = self.pending else {
            self.pending = Some(bus);
            cx.notify();
            return;
        };
        if first == bus {
            return;
        }
        let first_vn = self.net.vn(first);
        let problem = match tool {
            Tool::Line if first_vn != vn => Some(
                "Vod spaja sabirnice istog napona. Između različitih napona ide transformator.",
            ),
            Tool::Transformer if first_vn == vn => Some(
                "Transformator spaja sabirnice različitog napona. Promeni napon jedne od njih, ili stavi vod.",
            ),
            _ => None,
        };
        if let Some(problem) = problem {
            window.push_notification(Notification::warning(problem), cx);
            return;
        }
        self.pending = None;
        let kind = if tool == Tool::Line {
            defaults::line(first, bus, vn)
        } else if first_vn > vn {
            defaults::transformer(first, bus, first_vn, vn)
        } else {
            defaults::transformer(bus, first, vn, first_vn)
        };
        let (x, y) = geometry::place_between(&self.net, first, bus);
        self.insert(kind, x, y, keep, window, cx);
    }

    fn insert(
        &mut self,
        kind: Kind,
        x: f32,
        y: f32,
        keep_tool: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut id = None;
        self.edit(cx, |net| id = Some(net.add(kind, x, y)));
        if !keep_tool {
            self.tool = Tool::Select;
        }
        self.hovered = None;
        self.select(id, window, cx);
    }

    // --- Proračuni ---

    pub fn run(&mut self, study: Study, cx: &mut Context<Self>) {
        if self.study.map(|s| std::mem::discriminant(&s)) != Some(std::mem::discriminant(&study)) {
            self.tab = 0;
        }
        self.study = Some(study);
        self.recompute();
        cx.notify();
    }

    fn recompute(&mut self) {
        let Some(study) = self.study else { return };
        let outcome = match study {
            Study::LoadFlow => loadflow::solve(&self.net).map(|lf| Outcome::LoadFlow(Box::new(lf))),
            Study::ShortCircuit(case) => {
                shortcircuit::solve(&self.net, case).map(Outcome::ShortCircuit)
            }
            Study::Cables => checks::solve(&self.net).map(|c| Outcome::Cables(Box::new(c))),
            Study::Starting => starting::solve(&self.net).map(Outcome::Starting),
        };
        self.steps = match &outcome {
            Ok(Outcome::LoadFlow(lf)) => report::to_markdown(&report::load_flow(&self.net, lf)),
            Ok(Outcome::ShortCircuit(sc)) => {
                report::to_markdown(&report::short_circuit(&self.net, sc))
            }
            Ok(Outcome::Cables(c)) => report::to_markdown(&report::cable_checks(&self.net, c)),
            Ok(Outcome::Starting(s)) => report::to_markdown(&report::motor_starts(&self.net, s)),
            Err(_) => String::new(),
        }
        .into();
        self.outcome = Some(outcome.map_err(Into::into));
    }

    pub fn unsupplied(&self) -> HashSet<Id> {
        let supplied = |id: &Id| match &self.outcome {
            Some(Ok(Outcome::LoadFlow(lf))) => lf.buses.contains_key(id),
            Some(Ok(Outcome::ShortCircuit(sc))) => sc.buses.contains_key(id),
            Some(Ok(Outcome::Cables(c))) => c.max.buses.contains_key(id),
            _ => true,
        };
        self.net.active_buses().iter().map(|b| b.id).filter(|id| !supplied(id)).collect()
    }

    /// Rezultati za ispis na šemi i u panelu sa osobinama.
    pub fn overlays(&self) -> HashMap<Id, Overlay> {
        let mut out = HashMap::new();
        match &self.outcome {
            Some(Ok(Outcome::LoadFlow(lf))) => {
                for (&id, b) in &lf.buses {
                    out.insert(
                        id,
                        Overlay {
                            lines: vec![
                                format!("{} V", report::volts(b.vm_pu * b.vn_kv)),
                                format!("θ = {}°", num(b.va_deg, 2)),
                            ],
                            severity: voltage_severity(&self.net.standard, b.vm_pu),
                            flow: None,
                        },
                    );
                }
                for (&id, b) in &lf.branches {
                    // Snaga na strani sa koje se šalje; smer pokazuje strelica.
                    let (p, q) = match b.p_from_mw < 0.0 {
                        true => (b.p_to_mw, b.q_to_mvar),
                        false => (b.p_from_mw, b.q_from_mvar),
                    };
                    out.insert(
                        id,
                        Overlay {
                            lines: vec![
                                power(p, "W"),
                                power(q, "var"),
                                format!("{} %", num(b.loading_percent, 1)),
                            ],
                            severity: loading_severity(&self.net.standard, b.loading_percent),
                            flow: Some(b.p_from_mw),
                        },
                    );
                }
                for (&id, s) in &lf.sources {
                    out.insert(
                        id,
                        Overlay {
                            lines: vec![power(s.re, "W"), power(s.im, "var")],
                            severity: Severity::Normal,
                            flow: None,
                        },
                    );
                }
                for e in self.net.active().filter(|e| {
                    lf.buses.contains_key(&e.kind.buses().first().copied().unwrap_or(0))
                }) {
                    let lines = match e.kind {
                        Kind::Load { .. } | Kind::Motor { .. } => {
                            let (p, q) = e.kind.demand().unwrap_or_default();
                            vec![power(p, "W"), power(q, "var")]
                        }
                        Kind::Capacitor { bus, q_mvar, .. } => {
                            vec![power(q_mvar * lf.buses[&bus].vm_pu.powi(2), "var")]
                        }
                        _ => continue,
                    };
                    out.insert(e.id, Overlay { lines, severity: Severity::Normal, flow: None });
                }
            }
            Some(Ok(Outcome::ShortCircuit(sc))) => {
                for (&id, f) in &sc.buses {
                    out.insert(
                        id,
                        Overlay {
                            lines: vec![
                                format!("Ik3″ = {} kA", num(f.ikss_ka, 2)),
                                format!("Ik2″ = {} kA", num(f.ikss2_ka, 2)),
                                format!("Ik1″ = {} kA", num(f.ikss1_ka, 2)),
                                format!("ip = {} kA", num(f.ip_ka, 2)),
                            ],
                            severity: Severity::Normal,
                            flow: None,
                        },
                    );
                }
                for e in self.net.active() {
                    if let Some(z) = shortcircuit::impedance_ohm(&self.net, e, sc.case, false) {
                        let lines = match e.kind {
                            Kind::Line { r_ohm_km, x_ohm_km, .. } => vec![
                                format!("r = {} Ω/km", num(r_ohm_km, 4)),
                                format!("x = {} Ω/km", num(x_ohm_km, 4)),
                            ],
                            _ => vec![format!("Z = {}", report::impedance(z))],
                        };
                        out.insert(e.id, Overlay { lines, severity: Severity::Normal, flow: None });
                    }
                }
            }
            Some(Ok(Outcome::Cables(checks))) => {
                for (id, c) in &checks.lines {
                    let mut lines =
                        vec![format!("{} / {} A", num(c.load_a, 0), num(c.capacity_a, 0))];
                    if c.get(CheckKind::VoltageDrop).is_some() {
                        lines.push(format!("Σu = {} %", num(c.total_drop_percent, 2)));
                    }
                    let severity = if c.failed() { Severity::Danger } else { Severity::Normal };
                    lines.push(if c.failed() { "ne zadovoljava" } else { "zadovoljava" }.into());
                    out.insert(*id, Overlay { lines, severity, flow: None });
                }
                for (id, c) in &checks.breakers {
                    let severity = if c.failed() { Severity::Danger } else { Severity::Normal };
                    let device = c.protection.map_or("prekidač", |p| &p.device.name);
                    let lines = vec![
                        format!("{device}, Ir = {} A", shown(c.breaker.ir_a)),
                        if c.failed() { "ne zadovoljava" } else { "zadovoljava" }.into(),
                    ];
                    out.insert(*id, Overlay { lines, severity, flow: None });
                }
            }
            Some(Ok(Outcome::Starting(starts))) => {
                for s in starts {
                    let lines = vec![
                        format!("Ip = {} A", num(s.start_a, 0)),
                        format!("U = {} %", num(s.during_pu * 100.0, 1)),
                    ];
                    let severity = if s.failed() { Severity::Danger } else { Severity::Normal };
                    out.insert(s.motor, Overlay { lines, severity, flow: None });
                }
            }
            _ => {}
        }
        for problem in self.problems() {
            if let Some(overlay) = out.get_mut(&problem.id) {
                overlay.lines.push(problem.short);
            }
        }
        out
    }

    /// Zašto je nešto na šemi žuto ili crveno.
    pub fn problems(&self) -> Vec<Problem> {
        let mut out = vec![];
        let standard = &self.net.standard;
        let mut add = |id: Id, severity: Severity, short: String, long: String| {
            out.push(Problem { id, severity, short, long });
        };
        let failed = |checks: &[Check]| -> Vec<(String, String)> {
            let failed = checks.iter().filter(|c| c.ok == Some(false));
            failed
                .map(|c| {
                    let [left, right] = [c.left, c.right].map(|v| report::check_value(c, v));
                    (
                        c.kind.failure().to_string(),
                        format!(
                            "{}. Uslov „{}“ nije ispunjen: {left} prema {right}.",
                            capitalized(c.kind.failure()),
                            c.kind.label()
                        ),
                    )
                })
                .collect()
        };
        match &self.outcome {
            Some(Ok(Outcome::LoadFlow(lf))) => {
                for (&id, b) in &lf.buses {
                    let severity = voltage_severity(standard, b.vm_pu);
                    let limit = match severity {
                        Severity::Normal => continue,
                        Severity::Warning => key::V_WARN,
                        Severity::Danger => key::V_LIMIT,
                    };
                    let what = if b.vm_pu < 1.0 { "nizak napon" } else { "visok napon" };
                    let off = num((b.vm_pu - 1.0).abs() * 100.0, 2);
                    let (side, limit) = (
                        if b.vm_pu < 1.0 { "ispod" } else { "iznad" },
                        shown(standard.value(limit)),
                    );
                    add(
                        id,
                        severity,
                        format!("{what}: {off} % > {limit} %"),
                        format!(
                            "{}: {} V je {off} % {side} nazivnih {} V, a {} je {limit} %.",
                            capitalized(what),
                            report::volts(b.vm_pu * b.vn_kv),
                            report::volts(b.vn_kv),
                            limit_name(severity),
                        ),
                    );
                }
                for (&id, b) in &lf.branches {
                    let severity = loading_severity(standard, b.loading_percent);
                    let (limit, what) = match severity {
                        Severity::Normal => continue,
                        Severity::Warning => (key::LOAD_WARN, "blizu pune struje"),
                        Severity::Danger => (key::LOAD_LIMIT, "preopterećen"),
                    };
                    let limit = shown(standard.value(limit));
                    let load = num(b.loading_percent, 1);
                    let detail = match self.net.get(id).map(|e| &e.kind) {
                        Some(Kind::Line { .. }) => {
                            let i = b.i_from_ka.max(b.i_to_ka) * 1000.0;
                            let allowed = i / b.loading_percent * 100.0;
                            format!(
                                "kroz vod ide {} A, a dozvoljeno je {} A",
                                num(i, 1),
                                num(allowed, 1)
                            )
                        }
                        _ => "opterećenje prema nazivnoj struji".into(),
                    };
                    add(
                        id,
                        severity,
                        format!("{what}: > {limit} %"),
                        format!(
                            "{}: {detail} ({load} %), a {} je {limit} %.",
                            capitalized(what),
                            limit_name(severity)
                        ),
                    );
                }
            }
            Some(Ok(Outcome::Cables(checks))) => {
                let lines = checks.lines.iter().map(|(id, c)| (*id, &c.checks));
                let breakers = checks.breakers.iter().map(|(id, c)| (*id, &c.checks));
                for (id, checks) in lines.chain(breakers) {
                    for (short, long) in failed(checks) {
                        add(id, Severity::Danger, short, long);
                    }
                }
            }
            Some(Ok(Outcome::Starting(starts))) => {
                for s in starts {
                    if s.trips() {
                        let t = num(s.trips_after_s.unwrap_or(0.0), 2);
                        let at = s.trips_at.map_or("", |id| self.net.name_of(id));
                        add(
                            s.motor,
                            Severity::Danger,
                            "zaštita prekida zalet".into(),
                            format!(
                                "Zaštita {at} može da isključi već posle {t} s, a zalet traje {} s.",
                                num(s.time_s, 2)
                            ),
                        );
                    }
                    if s.drop_percent() > s.motor_limit_percent {
                        let limit = shown(s.motor_limit_percent);
                        let drop = num(s.drop_percent(), 2);
                        add(
                            s.motor,
                            Severity::Danger,
                            format!("pad napona > {limit} %"),
                            format!(
                                "Pri polasku je pad napona na motoru {drop} %, a dozvoljeno je {limit} %."
                            ),
                        );
                    }
                    if let Some((bus, v)) = s.worst_other
                        && (1.0 - v) * 100.0 > s.bus_limit_percent
                    {
                        let (bus, limit) = (self.net.name_of(bus), shown(s.bus_limit_percent));
                        add(
                            s.motor,
                            Severity::Danger,
                            format!("pad na {bus} > {limit} %"),
                            format!(
                                "Dok motor polazi, na sabirnici {bus} je pad napona {} %, a dozvoljeno je {limit} %.",
                                num((1.0 - v) * 100.0, 2)
                            ),
                        );
                    }
                }
            }
            _ => {}
        }
        // Prvo ono što je preko granice.
        out.sort_by_key(|p| p.severity != Severity::Danger);
        out
    }

    // --- Fajlovi ---

    fn replace_document(
        &mut self,
        net: Network,
        path: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.saved = net.clone();
        self.new_bus_kv = net.standard.value(key::BUS_KV);
        self.net = net;
        self.path = path;
        self.undo.clear();
        self.redo.clear();
        self.tool = Tool::Select;
        self.pending = None;
        self.hovered = None;
        self.drag = None;
        self.fit_requested = true;
        self.recompute();
        self.select(None, window, cx);
        self.canvas_focus.focus(window, cx);
    }

    /// Izvršava `then` odmah, ili posle potvrde ako ima nesačuvanih izmena.
    fn confirm_discard(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if !self.is_dirty() {
            return then(self, window, cx);
        }
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("„{}“ ima nesačuvane izmene.", self.net.name),
            Some("Ako nastaviš, izmene se gube."),
            &["Odbaci izmene", "Otkaži"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(0) {
                this.update_in(cx, then).ok();
            }
        })
        .detach();
    }

    pub fn new_document(&mut self, _: &New, window: &mut Window, cx: &mut Context<Self>) {
        self.confirm_discard(window, cx, |this, window, cx| {
            this.replace_document(Network::default(), None, window, cx);
        });
    }

    pub fn open_example(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.confirm_discard(window, cx, move |this, window, cx| {
            match catalog().examples[index].build() {
                Ok(net) => this.replace_document(net, None, window, cx),
                Err(e) => window.push_notification(Notification::error(e), cx),
            }
        });
    }

    pub fn open(&mut self, _: &Open, window: &mut Window, cx: &mut Context<Self>) {
        self.confirm_discard(window, cx, |_, window, cx| {
            let paths = cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: None,
            });
            cx.spawn_in(window, async move |this, cx| {
                let Ok(Ok(Some(paths))) = paths.await else { return };
                let Some(path) = paths.into_iter().next() else { return };
                let net = std::fs::read_to_string(&path)
                    .map_err(|e| format!("Fajl ne može da se pročita: {e}"))
                    .and_then(|text| Network::from_json(&text));
                this.update_in(cx, |this, window, cx| match net {
                    Ok(net) => this.replace_document(net, Some(path), window, cx),
                    Err(e) => window.push_notification(Notification::error(e), cx),
                })
                .ok();
            })
            .detach();
        });
    }

    pub fn save(&mut self, _: &Save, window: &mut Window, cx: &mut Context<Self>) {
        match self.path.clone() {
            Some(path) => self.write_to(path, window, cx),
            None => self.save_as(&SaveAs, window, cx),
        }
    }

    pub fn save_as(&mut self, _: &SaveAs, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_path("json", window, cx, |this, path, window, cx| this.write_to(path, window, cx));
    }

    fn write_to(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        match write_file(&path, &self.net.to_json()) {
            Ok(()) => {
                self.saved = self.net.clone();
                self.path = Some(path);
            }
            Err(e) => window
                .push_notification(Notification::error(format!("Mreža nije sačuvana: {e}")), cx),
        }
        cx.notify();
    }

    pub fn export_report(&mut self, _: &ExportReport, window: &mut Window, cx: &mut Context<Self>) {
        let mut sections = vec![];
        let mut problems = vec![];
        match loadflow::solve(&self.net) {
            Ok(lf) => sections.push(("Tokovi snaga", report::load_flow(&self.net, &lf))),
            Err(e) => problems.push(e),
        }
        for (case, title) in [
            (Case::Max, "Kratak spoj, maksimalne struje"),
            (Case::Min, "Kratak spoj, minimalne struje"),
        ] {
            match shortcircuit::solve(&self.net, case) {
                Ok(sc) => {
                    sections.push((title, report::short_circuit(&self.net, &sc)));
                    let faults = sc.buses.keys();
                    let steps = faults.flat_map(|&b| report::impedance_method(&self.net, &sc, b));
                    sections.push(("Metoda impedansi", steps.collect()));
                }
                Err(e) if !problems.contains(&e) => problems.push(e),
                Err(_) => {}
            }
        }
        if let Ok(checks) = checks::solve(&self.net) {
            sections
                .push(("Provera kablova i prekidača", report::cable_checks(&self.net, &checks)));
        }
        if let Ok(starts) = starting::solve(&self.net) {
            sections.push(("Pokretanje motora", report::motor_starts(&self.net, &starts)));
        }
        for problem in problems {
            window.push_notification(Notification::warning(problem), cx);
        }
        if sections.is_empty() {
            return;
        }
        let html = report::to_html(&self.net, &sections);
        self.ask_path("html", window, cx, move |_, path, window, cx| {
            match write_file(&path, &html) {
                Ok(()) => cx.open_with_system(&path),
                Err(e) => window.push_notification(
                    Notification::error(format!("Izveštaj nije sačuvan: {e}")),
                    cx,
                ),
            }
        });
    }

    fn ask_path(
        &mut self,
        extension: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let folder = self
            .path
            .as_deref()
            .and_then(Path::parent)
            .map(Path::to_path_buf)
            .or_else(std::env::home_dir)
            .unwrap_or_default();
        let name = self.net.name.replace(['/', '\\', ':'], "-");
        let path = cx.prompt_for_new_path(&folder, Some(&format!("{name}.{extension}")));
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(path))) = path.await {
                this.update_in(cx, |this, window, cx| then(this, path, window, cx)).ok();
            }
        })
        .detach();
    }

    pub fn quit(&mut self, _: &Quit, window: &mut Window, cx: &mut Context<Self>) {
        self.confirm_discard(window, cx, |_, _, cx| cx.quit());
    }
}

/// Fajl baze, ako je otvorena.
fn database() -> Result<&'static Path, String> {
    catalog().path.as_deref().ok_or_else(|| "Baza nije otvorena, pa nema gde da se upiše.".into())
}

/// Upis preko privremenog fajla, da prekid ne ostavi pola mreže na disku.
fn write_file(path: &Path, text: &str) -> std::io::Result<()> {
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".tmp");
    let temporary = PathBuf::from(temporary);
    std::fs::write(&temporary, text)?;
    std::fs::rename(&temporary, path)
}

/// Snaga u jedinici koja se lako čita: 250 kW umesto 0,25 MW.
pub fn power(mega: f64, unit: &str) -> String {
    if mega != 0.0 && mega.abs() < 1.0 {
        format!("{} k{unit}", num(mega * 1000.0, 1))
    } else {
        format!("{} M{unit}", num(mega, 2))
    }
}

/// Razlog upozorenja: kratko za šemu, a celom rečenicom za panel i spisak.
pub struct Problem {
    pub id: Id,
    pub severity: Severity,
    pub short: String,
    pub long: String,
}

fn limit_name(severity: Severity) -> &'static str {
    if severity == Severity::Danger { "granica" } else { "prag upozorenja" }
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or(String::new(), |c| c.to_uppercase().chain(chars).collect())
}

pub fn voltage_severity(standard: &Standard, vm_pu: f64) -> Severity {
    match (vm_pu - 1.0).abs() * 100.0 {
        d if d > standard.value(key::V_LIMIT) => Severity::Danger,
        d if d > standard.value(key::V_WARN) => Severity::Warning,
        _ => Severity::Normal,
    }
}

pub fn loading_severity(standard: &Standard, percent: f64) -> Severity {
    if percent > standard.value(key::LOAD_LIMIT) {
        Severity::Danger
    } else if percent > standard.value(key::LOAD_WARN) {
        Severity::Warning
    } else {
        Severity::Normal
    }
}
