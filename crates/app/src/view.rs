//! Izgled glavnog prozora: alatke, platno, osobine i rezultati.

use crate::curves;
use crate::geometry::Viewport;
use crate::paint::{self, Scene, Severity};
use crate::workspace::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::resizable::{resizable_panel, v_resizable};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tab::TabBar;
use gpui_kit::component::text::TextView;
use gpui_kit::component::theme::{Theme, ThemeMode};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use openetap_core::catalog::catalog;
use openetap_core::checks::{self, CheckKind};
use openetap_core::devices::{DeviceType, Purpose, devices_for, devices_with};
use openetap_core::loadflow;
use openetap_core::model::{Breaker, VectorGroup, nominal_voltage};
use openetap_core::report::{self, num, volts};
use openetap_core::shortcircuit::{self, Case};
use openetap_core::standard::{key, shown};
use openetap_core::starting;
use openetap_core::{Id, Kind};

fn severity_color(severity: Severity, cx: &App) -> Hsla {
    match severity {
        Severity::Danger => cx.theme().danger,
        Severity::Warning => cx.theme().warning,
        Severity::Normal => cx.theme().muted_foreground,
    }
}

type Row = (Id, Vec<String>, Severity);
type Apply = Box<dyn Fn(&mut Kind)>;

/// Stavke spiska; one bez radnje su naslovi grupa.
type Options = Vec<(SharedString, Option<std::rc::Rc<Apply>>)>;

/// Dodaje grupu prekidača podešenih na datu struju.
fn add_group(options: &mut Options, title: &str, choices: Vec<DeviceType>, ir_a: f64) {
    if choices.is_empty() {
        return;
    }
    options.push((title.to_string().into(), None));
    for d in choices {
        let apply: Apply = Box::new(move |kind| kind.set_breaker(d.set_to(ir_a)));
        options.push((d.description().into(), Some(apply.into())));
    }
}

/// Prekidači za struju `a`, ili objašnjenje kad ih u bazi nema.
fn add_fitting(options: &mut Options, title: String, choices: Vec<DeviceType>, ir_a: f64, a: f64) {
    if choices.is_empty() {
        let note = format!("U bazi nema prekidača za {} A i ovu struju KS", num(a, 1));
        options.push((note.into(), None));
    }
    add_group(options, &title, choices, ir_a);
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mark = if self.is_dirty() { " •" } else { "" };
        window.set_window_title(&format!("{}{mark} – OpenETAP", self.net.name));
        window.set_window_edited(self.is_dirty());

        v_flex()
            .key_context("Workspace")
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_sm()
            .on_action(cx.listener(Self::new_document))
            .on_action(cx.listener(Self::open))
            .on_action(cx.listener(Self::save))
            .on_action(cx.listener(Self::save_as))
            .on_action(cx.listener(Self::export_report))
            .on_action(cx.listener(Self::quit))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::cancel))
            .on_action(cx.listener(|this, _: &ZoomToFit, _, cx| {
                this.fit_requested = true;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.zoom(1.25, cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.zoom(0.8, cx)))
            .on_action(cx.listener(|this, _: &RunLoadFlow, _, cx| this.run(Study::LoadFlow, cx)))
            .on_action(cx.listener(|this, _: &RunMotorStart, _, cx| this.run(Study::Starting, cx)))
            .on_action(cx.listener(|this, _: &RunCableCheck, _, cx| this.run(Study::Cables, cx)))
            .on_action(cx.listener(|this, _: &RunShortCircuit, _, cx| {
                this.run(Study::ShortCircuit(Case::Max), cx)
            }))
            .child(self.toolbar(cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .child(self.palette(cx))
                    .child(
                        div().flex_1().min_w_0().child(
                            v_resizable("center")
                                .child(resizable_panel().child(self.canvas(cx)))
                                .child(
                                    resizable_panel()
                                        .size(px(230.0))
                                        .size_range(px(120.0)..px(600.0))
                                        .child(self.results(cx)),
                                ),
                        ),
                    )
                    .child(self.inspector(cx)),
            )
    }
}

fn separator(cx: &App) -> Div {
    div().w(px(1.0)).h(px(20.0)).mx_1().bg(cx.theme().border)
}

/// Polje sa nazivom, jedinicom i greškom.
fn field_row(field: &FieldInput, cx: &App) -> impl IntoElement + use<> {
    v_flex()
        .gap_1()
        .child(section_title(field.label.clone(), cx))
        .child(
            Input::new(&field.input)
                .small()
                .suffix(div().text_xs().text_color(cx.theme().muted_foreground).child(field.unit)),
        )
        .children(
            field
                .error
                .clone()
                .map(|error| div().text_xs().text_color(cx.theme().danger).child(error)),
        )
}

fn section_title(text: impl Into<SharedString>, cx: &App) -> Div {
    div().text_xs().text_color(cx.theme().muted_foreground).child(text.into())
}

impl Workspace {
    fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let weak = cx.weak_entity();
        let study = self.study;
        let dark = cx.theme().mode.is_dark();
        h_flex()
            .h(px(44.0))
            .flex_none()
            .px_2()
            .gap_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                Button::new("new")
                    .ghost()
                    .small()
                    .icon(IconName::FilePlus)
                    .tooltip("Nova mreža")
                    .accessibility_label("Nova mreža")
                    .on_click(
                        cx.listener(|this, _, window, cx| this.new_document(&New, window, cx)),
                    ),
            )
            .child(
                Button::new("open")
                    .ghost()
                    .small()
                    .icon(IconName::FolderOpen)
                    .tooltip("Otvori")
                    .accessibility_label("Otvori")
                    .on_click(cx.listener(|this, _, window, cx| this.open(&Open, window, cx))),
            )
            .child(
                Button::new("save")
                    .ghost()
                    .small()
                    .icon(IconName::Save)
                    .tooltip("Sačuvaj")
                    .accessibility_label("Sačuvaj")
                    .on_click(cx.listener(|this, _, window, cx| this.save(&Save, window, cx))),
            )
            .child(
                Button::new("examples")
                    .ghost()
                    .small()
                    .label("Primeri")
                    .dropdown_caret(true)
                    .dropdown_menu(move |mut menu, _, _| {
                        for (i, example) in catalog().examples.iter().enumerate() {
                            let weak = weak.clone();
                            menu = menu.item(PopupMenuItem::new(example.title.as_str()).on_click(
                                move |_, window, cx| {
                                    weak.update(cx, |this, cx| this.open_example(i, window, cx))
                                        .ok();
                                },
                            ));
                        }
                        menu
                    }),
            )
            .child(separator(cx))
            .child(
                Button::new("undo")
                    .ghost()
                    .small()
                    .icon(IconName::Undo2)
                    .tooltip("Poništi")
                    .accessibility_label("Poništi")
                    .disabled(!self.can_undo())
                    .on_click(cx.listener(|this, _, window, cx| this.undo(&Undo, window, cx))),
            )
            .child(
                Button::new("redo")
                    .ghost()
                    .small()
                    .icon(IconName::Redo2)
                    .tooltip("Ponovi")
                    .accessibility_label("Ponovi")
                    .disabled(!self.can_redo())
                    .on_click(cx.listener(|this, _, window, cx| this.redo(&Redo, window, cx))),
            )
            .child(separator(cx))
            .child(
                Button::new("load-flow")
                    .small()
                    .label("Tokovi snaga")
                    .map(|b| if study == Some(Study::LoadFlow) { b.primary() } else { b.outline() })
                    .on_click(cx.listener(|this, _, _, cx| this.run(Study::LoadFlow, cx))),
            )
            .child(
                Button::new("short-circuit")
                    .small()
                    .label("Kratak spoj")
                    .map(|b| match study {
                        Some(Study::ShortCircuit(_)) => b.primary(),
                        _ => b.outline(),
                    })
                    .on_click(
                        cx.listener(|this, _, _, cx| this.run(Study::ShortCircuit(Case::Max), cx)),
                    ),
            )
            .child(
                Button::new("cables")
                    .small()
                    .label("Provera kablova")
                    .map(|b| if study == Some(Study::Cables) { b.primary() } else { b.outline() })
                    .on_click(cx.listener(|this, _, _, cx| this.run(Study::Cables, cx))),
            )
            .child(
                Button::new("starting")
                    .small()
                    .label("Pokretanje motora")
                    .map(|b| if study == Some(Study::Starting) { b.primary() } else { b.outline() })
                    .on_click(cx.listener(|this, _, _, cx| this.run(Study::Starting, cx))),
            )
            .child(div().flex_1())
            .child(
                Button::new("export")
                    .ghost()
                    .small()
                    .icon(IconName::FileText)
                    .label("Izveštaj")
                    .tooltip("Izvezi postupak i rezultate kao stranu za štampu")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.export_report(&ExportReport, window, cx)
                    })),
            )
            .child(
                Button::new("fit")
                    .ghost()
                    .small()
                    .icon(IconName::Maximize)
                    .tooltip("Cela mreža")
                    .accessibility_label("Cela mreža")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.fit_requested = true;
                        cx.notify();
                    })),
            )
            .child(
                Button::new("theme")
                    .ghost()
                    .small()
                    .icon(if dark { IconName::Sun } else { IconName::Moon })
                    .tooltip(if dark { "Svetla tema" } else { "Tamna tema" })
                    .on_click(move |_, window, cx| {
                        let mode = if dark { ThemeMode::Light } else { ThemeMode::Dark };
                        Theme::change(mode, Some(window), cx);
                    }),
            )
    }

    fn palette(&self, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .w(px(172.0))
            .flex_none()
            .p_2()
            .gap_1()
            .border_r_1()
            .border_color(cx.theme().border)
            .children(Tool::ALL.map(|tool| {
                Button::new(tool.label())
                    .ghost()
                    .w_full()
                    .justify_start()
                    .selected(self.tool == tool)
                    .accessibility_label(tool.label())
                    .child(
                        h_flex()
                            .w_full()
                            .gap_2()
                            .child(paint::icon(match tool {
                                Tool::Bus => Some(Kind::Bus {
                                    vn_kv: 1.0,
                                    width: 28.0,
                                    breaker: Breaker::default(),
                                }),
                                _ => tool.kind(0, 10.0),
                            }))
                            .child(tool.label()),
                    )
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.pick_tool(tool, window, cx)),
                    )
            }))
    }

    fn canvas(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let bounds_cell = self.canvas_bounds.clone();
        let entity = cx.entity();
        let scene = Scene {
            net: self.net.clone(),
            view: self.view,
            selection: self.selection,
            overlays: self.overlays(),
            unsupplied: self.unsupplied(),
            pending: self.pending.map(|id| (id, self.mouse)),
            hovered: self.hovered,
        };
        let hint = match (self.tool, self.pending) {
            (Tool::Select, _) if self.net.elements.is_empty() => Some(
                "Prazna mreža. Izaberi „Sabirnica“ levo i klikni ovde, ili otvori jedan od primera.",
            ),
            (Tool::Select, _) => None,
            (Tool::Bus, _) => Some("Klikni na mesto za sabirnicu. Shift zadržava alatku."),
            (Tool::Line | Tool::Transformer, None) => Some("Klikni na prvu sabirnicu."),
            (Tool::Line | Tool::Transformer, Some(_)) => {
                Some("Klikni na drugu sabirnicu. Esc odustaje.")
            }
            _ => Some("Klikni na sabirnicu na koju ide element."),
        };
        let cursor = match (&self.drag, self.tool) {
            (Some(Drag::Pan { moved: true, .. }), _) => CursorStyle::ClosedHand,
            (_, Tool::Select) if self.hovered.is_some() => CursorStyle::PointingHand,
            (_, Tool::Select) => CursorStyle::Arrow,
            _ => CursorStyle::Crosshair,
        };
        div()
            .id("canvas")
            .key_context("Canvas")
            .track_focus(&self.canvas_focus)
            .relative()
            .size_full()
            .overflow_hidden()
            .cursor(cursor)
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up(MouseButton::Middle, cx.listener(Self::mouse_up))
            .on_scroll(cx.listener(Self::scroll))
            .on_pinch(cx.listener(Self::pinch))
            .child(
                canvas(
                    move |bounds, _, cx| {
                        bounds_cell.set(bounds);
                        // Uklapanje traži veličinu platna, poznatu tek ovde.
                        entity.update(cx, |this, _| {
                            if this.fit_requested {
                                this.fit_requested = false;
                                let size = (bounds.size.width.into(), bounds.size.height.into());
                                this.view = Viewport::fit(&this.net, size);
                            }
                            this.view
                        })
                    },
                    move |bounds, view, window, cx| {
                        window.with_content_mask(Some(ContentMask { bounds }), |window| {
                            paint::paint(&Scene { view, ..scene }, bounds, window, cx)
                        });
                    },
                )
                .size_full(),
            )
            .children(hint.map(|hint| {
                div().absolute().top_3().left_0().right_0().flex().justify_center().child(
                    div()
                        .px_3()
                        .py_1()
                        .rounded(cx.theme().radius)
                        .bg(cx.theme().popover)
                        .border_1()
                        .border_color(cx.theme().border)
                        .child(hint),
                )
            }))
    }

    fn inspector(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = v_flex()
            .id("inspector")
            .w(px(290.0))
            .flex_none()
            .p_3()
            .gap_3()
            .border_l_1()
            .border_color(cx.theme().border)
            .overflow_y_scroll();
        let Some(element) = self.selection.and_then(|id| self.net.get(id)) else {
            return panel
                .child(section_title("Naziv mreže", cx))
                .child(Input::new(&self.name_input).small())
                .child(section_title("Učestanost", cx))
                .child(h_flex().gap_1().children(self.net.standard.list(key::FREQUENCIES).map(|f| {
                    Button::new(SharedString::from(format!("f{f}")))
                        .small()
                        .label(format!("{f} Hz"))
                        .map(|b| if self.net.f_hz == f { b.primary() } else { b.outline() })
                        .on_click(cx.listener(move |this, _, _, cx| this.edit(cx, |net| net.f_hz = f)))
                })))
                .children(self.standard_panel(cx))
                .child(
                    div()
                        .pt_2()
                        .text_color(cx.theme().muted_foreground)
                        .child("Klikni na element da vidiš i promeniš njegove podatke. Prazan deo platna prevlači celu šemu, a točkić zumira."),
                );
        };
        let impedance = report::element_impedance(&self.net, element);
        let results = match self.outcome {
            // Impedansu elementa već prikazuje panel iznad.
            Some(Ok(Outcome::ShortCircuit(_))) if !impedance.is_empty() => vec![],
            _ => self.overlays().remove(&element.id).map(|o| o.lines).unwrap_or_default(),
        };
        panel
            .child(
                h_flex()
                    .justify_between()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(element.kind.label()))
                    .child(
                        Switch::new("in-service")
                            .small()
                            .checked(element.in_service)
                            .label(if element.in_service { "uključeno" } else { "isključeno" })
                            .on_change(cx.listener(|this, on: &bool, window, cx| {
                                let on = *on;
                                this.edit_selected(window, cx, |e| e.in_service = on)
                            })),
                    ),
            )
            .children(self.problem_box(element.id, cx))
            .child(section_title("Naziv", cx))
            .child(Input::new(&self.name_input).small())
            .children(self.connection(element).map(|text| section_title(text, cx)))
            .children(self.type_picker(element, cx))
            .children(self.conductor_pickers(element, cx))
            .children(self.device_picker(element, cx))
            .children(self.start_switch(element, cx))
            .children(self.match_button(element, cx))
            .children(self.earthing(element, cx))
            .children(
                self.fields
                    .iter()
                    .filter(|f| self.show_extra || !f.extra)
                    .map(|field| field_row(field, cx)),
            )
            .children(self.fields.iter().any(|f| f.extra).then(|| {
                Button::new("extra")
                    .outline()
                    .small()
                    .label(match self.show_extra {
                        true => "Sakrij kapacitivnost i nulte podatke",
                        false => "Kapacitivnost i nulti podaci",
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_extra = !this.show_extra;
                        cx.notify();
                    }))
            }))
            .when(!impedance.is_empty(), |panel| {
                panel.child(
                    v_flex()
                        .gap_1()
                        .p_2()
                        .rounded(cx.theme().radius)
                        .bg(cx.theme().muted)
                        .child(section_title(
                            match element.kind {
                                Kind::Transformer { .. } => "Impedansa, na strani sekundara",
                                Kind::Line { .. } => "Podužni otpor i reaktansa",
                                _ => "Impedansa",
                            },
                            cx,
                        ))
                        .children(impedance.into_iter().map(|line| div().text_xs().child(line))),
                )
            })
            .children(self.breaker_checks(element, cx))
            .children(self.compensation(element, cx))
            .children(self.battery(element, cx))
            .when(!results.is_empty(), |panel| {
                panel.child(
                    v_flex()
                        .gap_1()
                        .p_2()
                        .rounded(cx.theme().radius)
                        .bg(cx.theme().muted)
                        .child(section_title("Rezultat", cx))
                        .children(results),
                )
            })
            .child(
                Button::new("delete")
                    .danger()
                    .outline()
                    .small()
                    .icon(Icon::new(IconName::Trash))
                    .label("Obriši")
                    .on_click(cx.listener(|this, _, window, cx| this.delete(&Delete, window, cx))),
            )
    }

    fn connection(&self, element: &openetap_core::Element) -> Option<String> {
        let name = |id: Id| self.net.name_of(id);
        match (&element.kind, &element.kind.buses()[..]) {
            (Kind::Transformer { .. }, &[hv, lv]) => {
                let vn = |id: Id| nominal_voltage(self.net.vn(id));
                Some(format!(
                    "Primar: {}, {}\nSekundar: {}, {}",
                    name(hv),
                    vn(hv),
                    name(lv),
                    vn(lv)
                ))
            }
            (_, &[a, b]) => Some(format!("{} → {}", name(a), name(b))),
            (_, &[bus]) => Some(format!("Na sabirnici {}", name(bus))),
            _ => None,
        }
    }

    /// Kondenzator i viši harmonici.
    fn battery(
        &self,
        element: &openetap_core::Element,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let Kind::Capacitor { bus, .. } = element.kind else { return None };
        let sc = shortcircuit::solve(&self.net, Case::Max).ok();
        let sk = sc.and_then(|sc| sc.buses.get(&bus).map(|b| b.skss_mva));
        let lines = report::battery(&self.net, element, sk);
        (!lines.is_empty()).then(|| {
            v_flex()
                .gap_1()
                .p_2()
                .rounded(cx.theme().radius)
                .bg(cx.theme().muted)
                .child(section_title("Harmonici", cx))
                .children(lines.into_iter().map(|line| div().text_xs().child(line)))
        })
    }

    /// Kompenzacija za potrošač ili motor: potrebna snaga i njen učinak.
    fn compensation(
        &self,
        element: &openetap_core::Element,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let c = checks::compensation(&self.net, element)?;
        let needed = c.qc_mvar > 0.0;
        let mut lines = vec![
            format!("cos φ = {}", num(c.cos_phi, 3)),
            format!("I = {} A", num(c.current_a, 1)),
        ];
        if needed {
            lines.push(format!("Qc = P·(tg φ1 − tg φ2) = {}", power(c.qc_mvar, "var")));
            lines.push(format!("I posle = {} A", num(c.current_after_a, 1)));
            lines.push(format!("Gubici u vodu −{} %", num(c.loss_cut_percent, 1)));
        } else {
            lines.push("Kompenzacija nije potrebna.".into());
        }
        Some(
            v_flex()
                .gap_1()
                .p_2()
                .rounded(cx.theme().radius)
                .bg(cx.theme().muted)
                .child(section_title(format!("Kompenzacija na cos φ = {}", num(c.target, 2)), cx))
                .children(lines.into_iter().map(|line| div().text_xs().child(line)))
                .when(needed, |panel| {
                    panel.child(
                        Button::new("compensate")
                            .outline()
                            .small()
                            .label("Dodaj kondenzator")
                            .on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.add_compensation(window, cx)
                                }),
                            ),
                    )
                }),
        )
    }

    /// Izbor standarda, odakle su njegove vrednosti, i same vrednosti.
    fn standard_panel(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let standard = &self.net.standard;
        let built_in = catalog().built_in_standards.contains(&standard.id);
        let saved = self.standard_is_saved();
        let small =
            |text: String, color| div().text_xs().text_color(color).child(text).into_any_element();
        let (muted, danger) = (cx.theme().muted_foreground, cx.theme().danger);
        let button =
            |id: &'static str, label: &'static str| Button::new(id).outline().small().label(label);

        let (weak, current) = (cx.weak_entity(), standard.id.clone());
        let mut out = vec![
            section_title("Standard", cx).into_any_element(),
            Button::new("standard")
                .outline()
                .small()
                .label(standard.name.clone())
                .dropdown_caret(true)
                .dropdown_menu(move |menu, _, _| {
                    let mut menu = menu.scrollable(true).max_h(px(480.0));
                    for s in &catalog().standards {
                        let weak = weak.clone();
                        menu = menu.item(
                            PopupMenuItem::new(format!("{} · {}", s.name, s.region))
                                .checked(s.id == current)
                                .on_click(move |_, window, cx| {
                                    weak.update(cx, |this, cx| {
                                        this.use_standard(&s.id, window, cx)
                                    })
                                    .ok();
                                }),
                        );
                    }
                    menu
                })
                .into_any_element(),
        ];
        if !built_in {
            out.push(section_title("Naziv svog standarda", cx).into_any_element());
            out.push(Input::new(&self.standard_name).small().into_any_element());
        }
        if !saved {
            out.push(small("Ove vrednosti važe samo za ovu mrežu.".into(), muted));
            out.push(
                button("save-standard", "Sačuvaj standard u bazu")
                    .on_click(cx.listener(|this, _, window, cx| this.save_standard(window, cx)))
                    .into_any_element(),
            );
        } else if standard.id != catalog().default_standard {
            out.push(
                button("default-standard", "Koristi za nove mreže")
                    .on_click(
                        cx.listener(|this, _, window, cx| this.make_standard_default(window, cx)),
                    )
                    .into_any_element(),
            );
        }
        out.push(small(format!("Izvori: {}", standard.sources), muted));
        out.push(small(standard.note.clone(), muted));
        out.push(
            button(
                "standard-values",
                if self.show_standard { "Sakrij vrednosti" } else { "Vrednosti standarda" },
            )
            .on_click(cx.listener(|this, _, window, cx| this.toggle_standard(window, cx)))
            .into_any_element(),
        );
        if self.show_standard {
            let mut group = "";
            let fields = standard.fields(&catalog().parameters);
            for (field, input) in fields.iter().zip(&self.fields) {
                if field.group != group {
                    group = field.group;
                    out.push(
                        div()
                            .pt_2()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(group.to_string())
                            .into_any_element(),
                    );
                }
                out.push(field_row(input, cx).into_any_element());
            }
        }
        match (&self.database_error, &catalog().path) {
            (Some(e), _) => out.push(small(format!("Baza nije otvorena. {e}"), danger)),
            (None, Some(path)) => {
                out.push(small(format!("Baza: {}", path.display()), muted));
                out.push(
                    button("reload-database", "Učitaj bazu ponovo")
                        .on_click(
                            cx.listener(|this, _, window, cx| this.reload_database(window, cx)),
                        )
                        .into_any_element(),
                );
            }
            (None, None) => {}
        }
        out
    }

    /// Sprega transformatora, odnosno uzemljenje mreže: kuda ide nulta struja.
    fn earthing(
        &self,
        element: &openetap_core::Element,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        match element.kind {
            Kind::Grid { earthed, .. } => Some(
                Switch::new("earthed")
                    .small()
                    .checked(earthed)
                    .label(if earthed { "Uzemljeno zvezdište" } else { "Izolovano zvezdište" })
                    .on_change(cx.listener(|this, on: &bool, window, cx| {
                        let on = *on;
                        this.edit_selected(window, cx, |e| {
                            if let Kind::Grid { earthed, .. } = &mut e.kind {
                                *earthed = on;
                            }
                        })
                    }))
                    .into_any_element(),
            ),
            Kind::Transformer { group: current, .. } => {
                let weak = cx.weak_entity();
                Some(
                    Button::new("vector-group")
                        .outline()
                        .small()
                        .label(format!("Sprega: {}", current.name()))
                        .dropdown_caret(true)
                        .dropdown_menu(move |mut menu, _, _| {
                            for new in VectorGroup::ALL {
                                let weak = weak.clone();
                                menu = menu.item(
                                    PopupMenuItem::new(new.name())
                                        .checked(new == current)
                                        .on_click(move |_, window, cx| {
                                            weak.update(cx, |this, cx| {
                                                this.set_vector_group(new, window, cx)
                                            })
                                            .ok();
                                        }),
                                );
                            }
                            menu
                        })
                        .into_any_element(),
                )
            }
            _ => None,
        }
    }

    /// Dugme koje napone transformatora preuzima sa njegovih sabirnica.
    fn match_button(
        &self,
        element: &openetap_core::Element,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let (primary, secondary) = self.net.transformer_bus_voltages(element.id)?;
        let matches = matches!(element.kind, Kind::Transformer { vn_hv_kv, vn_lv_kv, .. }
            if vn_hv_kv == primary && vn_lv_kv == secondary);
        let voltages = format!("{} / {}", nominal_voltage(primary), nominal_voltage(secondary));
        Some(
            Button::new("match-buses")
                .outline()
                .small()
                .label(match matches {
                    true => format!("Usklađeno sa mrežom: {voltages}"),
                    false => format!("Prilagodi mreži: {voltages}"),
                })
                .disabled(matches)
                .on_click(cx.listener(|this, _, window, cx| this.match_transformer(window, cx))),
        )
    }

    /// Meni sa tipskim vrednostima za izabrani element.
    fn type_picker(
        &self,
        element: &openetap_core::Element,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // Menu se gradi pri svakom otvaranju, pa se stavke prave iz naziva.
        let (label, options): (&str, Vec<(SharedString, std::rc::Rc<Apply>)>) = match element.kind {
            Kind::Bus { .. } => (
                "Standardni napon",
                self.net
                    .standard
                    .list(key::VOLTAGES)
                    .map(|v| {
                        let apply: Apply = Box::new(move |kind| {
                            if let Kind::Bus { vn_kv, .. } = kind {
                                *vn_kv = v;
                            }
                        });
                        (nominal_voltage(v).into(), apply.into())
                    })
                    .collect(),
            ),
            Kind::Line { from, .. } => (
                "Tip voda",
                catalog()
                    .lines_for(self.net.vn(from))
                    .map(|t| {
                        let apply: Apply = Box::new(|kind| t.apply(kind));
                        (t.name.as_str().into(), apply.into())
                    })
                    .collect(),
            ),
            Kind::Transformer { hv, lv, .. } => (
                "Tip transformatora",
                catalog()
                    .transformers_for(self.net.vn(hv), self.net.vn(lv))
                    .map(|t| {
                        let apply: Apply = Box::new(|kind| t.apply(kind));
                        (t.name.as_str().into(), apply.into())
                    })
                    .collect(),
            ),
            _ => return None,
        };
        self.picker("type-picker", label.to_string(), options, cx)
    }

    /// Materijal i presek žile. Otpor onda daje tabela izabranog standarda.
    fn conductor_pickers(
        &self,
        element: &openetap_core::Element,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Kind::Line { ref material, section_mm2, k_sc, .. } = element.kind else {
            return vec![];
        };
        let materials = || catalog().parameters.iter().filter_map(|p| p.material());
        let name = materials().find(|(id, _)| id == material).map(|(_, name)| name);
        let choose = |id: &'static str,
                      label: String,
                      options: Vec<(String, String, f64)>,
                      cx: &mut Context<Self>| {
            let weak = cx.weak_entity();
            Button::new(id)
                .outline()
                .small()
                .label(label)
                .dropdown_caret(true)
                .dropdown_menu(move |menu, _, _| {
                    let mut menu = menu.scrollable(true).max_h(px(420.0));
                    for (text, material, section) in &options {
                        let (weak, material, section) = (weak.clone(), material.clone(), *section);
                        menu = menu.item(PopupMenuItem::new(text.clone()).on_click(
                            move |_, window, cx| {
                                weak.update(cx, |this, cx| {
                                    this.set_conductor(&material, section, window, cx)
                                })
                                .ok();
                            },
                        ));
                    }
                    menu
                })
                .into_any_element()
        };
        let options =
            materials().map(|(id, name)| (name.to_string(), id.to_string(), section_mm2)).collect();
        let label = format!("Materijal žile: {}", name.unwrap_or("nije zadat"));
        let mut out = vec![choose("material", label, options, cx)];
        if name.is_some() {
            let standard = &self.net.standard;
            let options = standard
                .sections(material)
                .into_iter()
                .map(|s| {
                    let r = standard.resistance_20(material, s).unwrap_or(f64::NAN);
                    (format!("{} mm²  ({} Ω/km)", shown(s), shown(r)), material.clone(), s)
                })
                .collect();
            out.push(choose("section", format!("Presek: {} mm²", shown(section_mm2)), options, cx));
            let vn = self.net.vn_at(element);
            let small = |text: String, color| {
                div().text_xs().text_color(color).child(text).into_any_element()
            };
            if standard.resistance_20(material, section_mm2).is_none() {
                let text = format!(
                    "{} nema otpor za ovaj presek; izaberi drugi ili upiši r.",
                    standard.name
                );
                out.push(small(text, cx.theme().danger));
            } else {
                let text = format!("r je iz standarda {}, za izabranu žilu.", standard.name);
                out.push(small(text, cx.theme().muted_foreground));
            }
            if !catalog().cables_with(vn, material, section_mm2).any(|t| t.k_sc == k_sc) {
                let text = "Ovaj kabl nije u katalogu: proveri reaktansu i dozvoljenu struju.";
                out.push(small(text.into(), cx.theme().danger));
            }
        }
        out
    }

    /// Prekidač na niskom naponu: na početku voda, ispred motora ili na dovodu
    /// razvodnog ormara. Nude se samo oni koji odgovaraju struji.
    fn device_picker(
        &self,
        element: &openetap_core::Element,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let current = element.kind.breaker()?;
        if self.net.vn_at(element) >= 1.0 {
            return None;
        }
        let mut options: Options = vec![];
        let enough = |bus: Id| {
            let sc = shortcircuit::solve(&self.net, Case::Max).ok();
            let ik = sc.and_then(|sc| sc.buses.get(&bus).map(|f| f.ikss_ka)).unwrap_or(0.0);
            move |d: &DeviceType| d.rating.icu_ka >= ik
        };
        let (title, manual_a) = match element.kind {
            Kind::Line { max_i_ka, k_load, .. } => {
                // Podesivi prekidač se spušta na dozvoljenu struju kabla.
                let iz = max_i_ka * 1000.0 * k_load;
                let ends = element.kind.buses();
                let feeds_motor = self
                    .net
                    .active()
                    .any(|e| matches!(e.kind, Kind::Motor { bus, .. } if ends.contains(&bus)));
                let mut group = |title, purpose| {
                    add_group(&mut options, title, devices_for(purpose, iz), iz.floor());
                };
                group("Razvodni orman i kablovi", Purpose::Distribution);
                group("Osigurači i automatski osigurači", Purpose::General);
                if feeds_motor {
                    group("Zaštita motora", Purpose::Motor);
                }
                ("Zaštitni uređaj", iz.floor())
            }
            Kind::Motor { bus, .. } => {
                let (in_a, _) = starting::rated(&self.net, &element.kind)?;
                // Na tri cifre naviše, koliko se na skali i može podesiti.
                let step = 10f64.powf(in_a.log10().floor() - 2.0);
                let ir_a = ((in_a / step - 1e-6).ceil() * step * 1e4).round() / 1e4;
                let enough = enough(bus);
                let fitting: Vec<_> = devices_with(Purpose::Motor)
                    .filter(|d| d.rating.ir_min_a <= in_a && in_a <= d.rating.ir_max_a)
                    .filter(enough)
                    .collect();
                let title = format!("Za In = {} A", num(in_a, 2));
                add_fitting(&mut options, title, fitting, ir_a, in_a);
                ("Motorna zaštitna sklopka", ir_a)
            }
            _ => {
                let lf = loadflow::solve(&self.net).ok();
                let load_a = lf.map_or(0.0, |lf| checks::incoming_a(&self.net, &lf, element.id));
                let rated = checks::transformer_a(&self.net, element.id);
                let limit = rated.map_or(f64::INFINITY, f64::floor);
                let enough = enough(element.id);
                let fitting: Vec<_> = devices_with(Purpose::Distribution)
                    .filter(|d| d.rating.ir_min_a <= limit && load_a <= d.rating.ir_max_a)
                    .filter(enough)
                    .collect();
                let title = format!("Za Ib = {} A", num(load_a, 1));
                add_fitting(&mut options, title, fitting, limit, load_a);
                ("Glavni prekidač ormara", load_a.ceil())
            }
        };
        let mut item = |name: &'static str, breaker: Breaker| {
            let apply: Apply = Box::new(move |kind| kind.set_breaker(breaker.clone()));
            options.push((name.into(), Some(apply.into())));
        };
        item(
            "Drugi, podešenja upisujem",
            Breaker { device: Breaker::OTHER.into(), ir_a: manual_a, ..current.clone() },
        );
        if !current.is_none() {
            item("Bez prekidača", Breaker::default());
        }
        let label = match catalog().device(&current.device) {
            Some(known) => known.name.clone(),
            None if current.is_none() => title.into(),
            None if current.device == Breaker::OTHER => format!("{title}: drugi"),
            None => format!("{title}: {} (nije u bazi)", current.device),
        };
        self.grouped_picker("device-picker", label, options, cx)
    }

    /// Ocena prekidača na motoru ili sabirnici, uslov po uslov.
    fn breaker_checks(
        &self,
        element: &openetap_core::Element,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        if element.kind.breaker()?.is_none() || matches!(element.kind, Kind::Line { .. }) {
            return None;
        }
        let checks = checks::solve(&self.net).ok()?;
        let (_, c) = checks.breakers.iter().find(|(id, _)| *id == element.id)?;
        let lines = c.checks.iter().map(|check| {
            let (mark, color) = match check.ok {
                Some(true) => ("✓", cx.theme().foreground),
                Some(false) => ("✗", cx.theme().danger),
                None => ("?", cx.theme().muted_foreground),
            };
            let (left, right) =
                (report::check_value(check, check.left), report::check_value(check, check.right));
            div()
                .text_xs()
                .text_color(color)
                .child(format!("{mark} {}: {left} / {right}", check.kind.label()))
        });
        Some(
            v_flex()
                .gap_1()
                .p_2()
                .rounded(cx.theme().radius)
                .bg(cx.theme().muted)
                .child(section_title("Provera prekidača (levo / desno)", cx))
                .children(lines.collect::<Vec<_>>()),
        )
    }

    fn start_switch(
        &self,
        element: &openetap_core::Element,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let Kind::Motor { star_delta, .. } = element.kind else { return None };
        Some(
            Switch::new("star-delta")
                .small()
                .checked(star_delta)
                .label("Pokretanje zvezda-trougao")
                .on_change(cx.listener(|this, on: &bool, window, cx| {
                    let on = *on;
                    this.edit_selected(window, cx, |e| {
                        if let Kind::Motor { star_delta, .. } = &mut e.kind {
                            *star_delta = on;
                        }
                    })
                })),
        )
    }

    /// Dugme sa spiskom; izbor stavke menja izabrani element.
    fn picker(
        &self,
        id: &'static str,
        label: String,
        options: Vec<(SharedString, std::rc::Rc<Apply>)>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let options = options.into_iter().map(|(name, apply)| (name, Some(apply))).collect();
        self.grouped_picker(id, label, options, cx)
    }

    /// Isto, a stavka bez radnje je naslov grupe.
    fn grouped_picker(
        &self,
        id: &'static str,
        label: String,
        options: Options,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if options.is_empty() {
            return None;
        }
        let weak = cx.weak_entity();
        Some(
            Button::new(id)
                .outline()
                .small()
                .label(label)
                .dropdown_caret(true)
                .dropdown_menu(move |menu, _, _| {
                    let mut menu = menu.scrollable(true).max_h(px(420.0));
                    for (name, apply) in &options {
                        let Some(apply) = apply.clone() else {
                            menu = menu.label(name.clone());
                            continue;
                        };
                        let weak = weak.clone();
                        menu = menu.item(PopupMenuItem::new(name.clone()).on_click(
                            move |_, window, cx| {
                                weak.update(cx, |this, cx| {
                                    this.edit_selected(window, cx, |e| apply(&mut e.kind))
                                })
                                .ok();
                            },
                        ));
                    }
                    menu
                })
                .into_any_element(),
        )
    }

    fn results(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs: &[&str] = match self.study {
            Some(Study::ShortCircuit(_)) => {
                &["Struje kratkog spoja", "Metoda impedansi", "Postupak"]
            }
            Some(Study::Cables) => {
                &["Kablovi i prekidači", "Krive zaštite", "Selektivnost", "Postupak"]
            }
            Some(Study::Starting) => &["Motori", "Postupak"],
            _ => &["Sabirnice", "Grane", "Izvori", "Postupak"],
        };
        let tab = self.tab.min(tabs.len() - 1);
        let summary = match &self.outcome {
            Some(Ok(Outcome::LoadFlow(lf))) => format!(
                "Iteracija: {}, gubici: {}",
                lf.trace.iterations.len() - 1,
                power(lf.losses_mw(), "W")
            ),
            _ => String::new(),
        };
        let cases = match self.study {
            Some(Study::ShortCircuit(current)) => Some(h_flex().gap_1().children(
                [(Case::Max, "Maksimalna"), (Case::Min, "Minimalna")].map(|(case, label)| {
                    Button::new(label)
                        .xsmall()
                        .label(label)
                        .map(|b| if case == current { b.primary() } else { b.outline() })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.run(Study::ShortCircuit(case), cx)
                        }))
                }),
            )),
            _ => None,
        };
        let body = match &self.outcome {
            Some(Err(error)) => {
                div().p_3().text_color(cx.theme().danger).child(error.clone()).into_any_element()
            }
            Some(Ok(_)) if tab == tabs.len() - 1 => div()
                .p_3()
                .size_full()
                .child(
                    TextView::markdown("steps", self.steps.clone())
                        .selectable(true)
                        .scrollable(true),
                )
                .into_any_element(),
            Some(Ok(Outcome::ShortCircuit(_))) if tab == 1 => {
                self.impedance_tab(cx).into_any_element()
            }
            Some(Ok(Outcome::Cables(_))) if tab == 1 => self.curves_tab(cx).into_any_element(),
            Some(Ok(outcome)) => {
                let (header, rows) = self.result_rows(outcome, tab);
                self.table(header, rows, cx).into_any_element()
            }
            None => div().into_any_element(),
        };
        v_flex()
            .size_full()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .flex_none()
                    .justify_between()
                    .px_3()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        TabBar::new("result-tabs")
                            .underline()
                            .small()
                            .selected_index(tab)
                            .children(tabs.iter().copied())
                            .on_click(cx.listener(|this, index: &usize, _, cx| {
                                this.tab = *index;
                                cx.notify();
                            })),
                    )
                    .child(div().text_color(cx.theme().muted_foreground).child(summary))
                    .children(cases),
            )
            .children(self.problem_list(cx))
            .child(
                div().id(("result-body", tab)).flex_1().min_h_0().overflow_y_scroll().child(body),
            )
    }

    /// Uz izabrani element: zašto je obojen.
    fn problem_box(&self, id: Id, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let problems: Vec<_> = self.problems().into_iter().filter(|p| p.id == id).collect();
        let color = severity_color(problems.first()?.severity, cx);
        Some(
            v_flex()
                .gap_1()
                .p_2()
                .rounded(cx.theme().radius)
                .border_1()
                .border_color(color)
                .bg(color.opacity(0.1))
                .children(problems.into_iter().map(|p| div().text_sm().child(p.long))),
        )
    }

    /// Spisak svih upozorenja iznad rezultata; klik bira element na šemi.
    fn problem_list(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let problems = self.problems();
        if problems.is_empty() {
            return None;
        }
        let rows = problems.into_iter().enumerate().map(|(n, p)| {
            let color = severity_color(p.severity, cx);
            h_flex()
                .id(("problem", n))
                .gap_2()
                .px_3()
                .py_1()
                .cursor_pointer()
                .hover(|s| s.bg(cx.theme().muted))
                .child(div().flex_none().size(px(8.0)).rounded_full().bg(color))
                .child(
                    div()
                        .flex_none()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(self.net.name_of(p.id).to_string()),
                )
                .child(div().flex_1().min_w_0().child(p.long))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.select(Some(p.id), window, cx);
                }))
                .into_any_element()
        });
        let rows: Vec<_> = rows.collect();
        Some(
            v_flex()
                .id("problems")
                .flex_none()
                .max_h(px(92.0))
                .overflow_y_scroll()
                .text_sm()
                .border_b_1()
                .border_color(cx.theme().border)
                .children(rows),
        )
    }

    fn curves_tab(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(chart) = self.chart() else {
            return div().p_3().child("Nema zaštite sa poznatom krivom. Izaberi kabl, motor ili niskonaponsku sabirnicu, pa prekidač desno.");
        };
        let colors = curves::colors(cx);
        let legend: Vec<_> = chart
            .curves
            .iter()
            .enumerate()
            .map(|(n, c)| {
                h_flex()
                    .gap_2()
                    .child(div().size(px(10.0)).rounded_full().bg(colors[n % colors.len()]))
                    .child(c.name.clone())
            })
            .collect();
        v_flex()
            .size_full()
            .min_h(px(300.0))
            .p_2()
            .child(
                h_flex().flex_none().flex_wrap().gap_4().px_2().text_xs().children(legend).child(
                    div()
                        .text_color(cx.theme().muted_foreground)
                        .child("Isprekidano: izdržljivost kabla i zalet motora"),
                ),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| curves::paint(&chart, bounds, window, cx),
                )
                .flex_1()
                .w_full(),
            )
    }

    fn impedance_tab(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let Some((fault, steps)) = self.impedance_method() else { return div() };
        let buses: Vec<(Id, SharedString)> =
            self.net.active_buses().iter().map(|b| (b.id, b.name.clone().into())).collect();
        let weak = cx.weak_entity();
        v_flex()
            .size_full()
            .p_3()
            .gap_2()
            .child(
                h_flex().gap_2().flex_none().child("Mesto kvara").child(
                    Button::new("fault-bus")
                        .outline()
                        .small()
                        .label(self.net.name_of(fault).to_string())
                        .dropdown_caret(true)
                        .dropdown_menu(move |mut menu, _, _| {
                            for (id, name) in &buses {
                                let (weak, id) = (weak.clone(), *id);
                                menu = menu.item(
                                    PopupMenuItem::new(name.clone()).checked(id == fault).on_click(
                                        move |_, window, cx| {
                                            weak.update(cx, |this, cx| {
                                                this.select(Some(id), window, cx)
                                            })
                                            .ok();
                                        },
                                    ),
                                );
                            }
                            menu
                        }),
                ),
            )
            .child(
                div().flex_1().min_h_0().child(
                    TextView::markdown("impedance", steps).selectable(true).scrollable(true),
                ),
            )
    }

    fn result_rows(&self, outcome: &Outcome, tab: usize) -> (&'static [&'static str], Vec<Row>) {
        let name = |id: Id| self.net.name_of(id).to_string();
        match (outcome, tab) {
            (Outcome::LoadFlow(lf), 0) => (
                &["Sabirnica", "U [V]", "ΔU [%]", "θ [°]"],
                lf.buses
                    .iter()
                    .map(|(&id, b)| {
                        let cells = vec![
                            name(id),
                            volts(b.vm_pu * b.vn_kv),
                            num((b.vm_pu - 1.0) * 100.0, 2),
                            num(b.va_deg, 3),
                        ];
                        (id, cells, voltage_severity(&self.net.standard, b.vm_pu))
                    })
                    .chain(lf.unsupplied.iter().map(|&id| {
                        let mut cells = vec![name(id), "bez napajanja".into()];
                        cells.resize(4, "–".into());
                        (id, cells, Severity::Warning)
                    }))
                    .collect(),
            ),
            (Outcome::LoadFlow(lf), 1) => (
                &[
                    "Grana",
                    "Od",
                    "Do",
                    "P [MW]",
                    "Q [Mvar]",
                    "I [A]",
                    "Gubici [kW]",
                    "Opterećenje [%]",
                ],
                lf.branches
                    .iter()
                    .map(|(&id, b)| {
                        let cells = vec![
                            name(id),
                            name(b.from),
                            name(b.to),
                            num(b.p_from_mw, 3),
                            num(b.q_from_mvar, 3),
                            num(b.i_from_ka.max(b.i_to_ka) * 1000.0, 1),
                            num(b.loss_mw() * 1000.0, 2),
                            num(b.loading_percent, 1),
                        ];
                        (id, cells, loading_severity(&self.net.standard, b.loading_percent))
                    })
                    .collect(),
            ),
            (Outcome::LoadFlow(lf), _) => (
                &["Izvor", "P [MW]", "Q [Mvar]", "S [MVA]", "cos φ"],
                lf.sources
                    .iter()
                    .map(|(&id, s)| {
                        let cells = vec![
                            name(id),
                            num(s.re, 3),
                            num(s.im, 3),
                            num(s.norm(), 3),
                            num(s.re.abs() / s.norm(), 3),
                        ];
                        (id, cells, Severity::Normal)
                    })
                    .collect(),
            ),
            (Outcome::Starting(starts), _) => (
                &["Motor", "In [A]", "Ip [A]", "U motora [%]", "Pad [%]", "Moment [%]", "Zaštita"],
                starts
                    .iter()
                    .map(|s| {
                        let cells = vec![
                            name(s.motor),
                            num(s.in_a, 1),
                            num(s.start_a, 1),
                            num(s.during_pu * 100.0, 2),
                            num(s.drop_percent(), 2),
                            num(s.torque_ratio * 100.0, 1),
                            match s.trips_after_s {
                                None => "–",
                                Some(_) if s.trips() => "isključuje",
                                Some(_) => "izdrži zalet",
                            }
                            .into(),
                        ];
                        let severity = if s.failed() { Severity::Danger } else { Severity::Normal };
                        (s.motor, cells, severity)
                    })
                    .collect(),
            ),
            (Outcome::Cables(checks), 2) => (
                &["Nizvodno", "Uzvodno", "Selektivno do [kA]", "Najveća Ik [kA]", "Ocena"],
                checks
                    .selectivity
                    .iter()
                    .map(|s| {
                        let cells = vec![
                            name(s.downstream),
                            name(s.upstream),
                            num(s.limit_a / 1000.0, 2),
                            num(s.ik_max_a / 1000.0, 2),
                            if s.full() { "potpuna" } else { "delimična" }.into(),
                        ];
                        let severity = if s.full() { Severity::Normal } else { Severity::Warning };
                        (s.downstream, cells, severity)
                    })
                    .collect(),
            ),
            (Outcome::Cables(checks), _) => (
                &["Element", "Ib [A]", "Iz [A]", "Σu [%]", "Zagrevanje", "Prekidač", "Isključenje"],
                checks
                    .lines
                    .iter()
                    .map(|(id, c)| {
                        // Više uslova u jednoj koloni: dovoljno je da jedan padne.
                        let verdict = |kinds: &[CheckKind]| {
                            let found = kinds.iter().filter_map(|&k| c.get(k)).map(|c| c.ok);
                            let all: Vec<Option<bool>> = found.collect();
                            match () {
                                _ if all.contains(&Some(false)) => "ne",
                                _ if all.is_empty() || all.contains(&None) => "–",
                                _ => "da",
                            }
                            .to_string()
                        };
                        let cells = vec![
                            name(*id),
                            num(c.load_a, 1),
                            num(c.capacity_a, 1),
                            num(c.total_drop_percent, 2),
                            verdict(&[CheckKind::Thermal]),
                            verdict(&[
                                CheckKind::ProtectionAboveLoad,
                                CheckKind::ProtectionBelowCable,
                                CheckKind::Breaking,
                                CheckKind::Making,
                            ]),
                            verdict(&[CheckKind::Disconnection, CheckKind::DisconnectionTime]),
                        ];
                        let severity = if c.failed() { Severity::Danger } else { Severity::Normal };
                        (*id, cells, severity)
                    })
                    .chain(checks.breakers.iter().map(|(id, c)| {
                        let dash = || "–".to_string();
                        let known = c.checks.iter().all(|c| c.ok.is_some());
                        let verdict = match c.failed() {
                            true => "ne",
                            false if known => "da",
                            false => "–",
                        };
                        let load = num(c.load_a, if c.load_a < 10.0 { 2 } else { 1 });
                        let cells =
                            vec![name(*id), load, dash(), dash(), dash(), verdict.into(), dash()];
                        let severity = if c.failed() { Severity::Danger } else { Severity::Normal };
                        (*id, cells, severity)
                    }))
                    .collect(),
            ),
            (Outcome::ShortCircuit(sc), _) => (
                &[
                    "Sabirnica",
                    "Ik3″ [kA]",
                    "Ik2″ [kA]",
                    "Ik1″ [kA]",
                    "ip [kA]",
                    "Sk″ [MVA]",
                    "Rk [Ω]",
                    "Xk [Ω]",
                ],
                sc.buses
                    .iter()
                    .map(|(&id, f)| {
                        let cells = vec![
                            name(id),
                            num(f.ikss_ka, 3),
                            num(f.ikss2_ka, 3),
                            num(f.ikss1_ka, 3),
                            num(f.ip_ka, 3),
                            num(f.skss_mva, 1),
                            num(f.zk_ohm.re, 5),
                            num(f.zk_ohm.im, 5),
                        ];
                        (id, cells, Severity::Normal)
                    })
                    .collect(),
            ),
        }
    }

    /// Tabela čiji red bira element na šemi. Prva kolona je levo, brojevi desno.
    fn table(
        &self,
        header: &[&'static str],
        rows: Vec<Row>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let cell = |i: usize, text: SharedString| {
            div()
                .flex_1()
                .min_w_0()
                .px_3()
                .py_1()
                .truncate()
                .when(i > 0, |c| c.text_right())
                .child(text)
        };
        let theme = cx.theme();
        let (border, hover, active) =
            (theme.table_row_border, theme.table_hover, theme.table_active);
        let (warning, danger) = (theme.warning, theme.danger);
        v_flex()
            .w_full()
            .child(
                h_flex()
                    .bg(theme.table_head)
                    .text_color(theme.table_head_foreground)
                    .children(header.iter().enumerate().map(|(i, h)| cell(i, (*h).into()))),
            )
            .children(rows.into_iter().map(|(id, cells, severity)| {
                h_flex()
                    .id(("row", id))
                    .border_t_1()
                    .border_color(border)
                    .cursor_pointer()
                    .hover(|s| s.bg(hover))
                    .when(self.selection == Some(id), |r| r.bg(active))
                    .map(|r| match severity {
                        Severity::Normal => r,
                        Severity::Warning => r.text_color(warning),
                        Severity::Danger => r.text_color(danger),
                    })
                    .children(cells.into_iter().enumerate().map(|(i, c)| cell(i, c.into())))
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.select(Some(id), window, cx)),
                    )
            }))
    }
}
