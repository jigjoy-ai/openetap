//! Testovi celog prozora: pravi miš i tastatura nad pravim prikazom.

use crate::geometry;
use crate::workspace::*;
use gpui_kit::{
    AppContext as _, Entity, Modifiers, MouseButton, Pixels, Point, TestAppContext,
    VisualTestContext, WindowBounds, WindowOptions, point, px, size,
};
use openetap_core::model::VectorGroup;
use openetap_core::shortcircuit::Case;
use openetap_core::{Id, Kind, Network};

fn open(cx: &mut TestAppContext) -> (Entity<Workspace>, &'static mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::bind_keys(cx);
    });
    let opened = cx.update(|cx| {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(1360.0), px(860.0)), cx)),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Workspace::new(window, cx)))
    });
    cx.run_until_parked();
    let (window, view) = cx.foreground_executor.block_test(opened).unwrap();
    let cx = VisualTestContext::from_window(window, cx).into_mut();
    cx.run_until_parked();
    (view, cx)
}

/// Položaj svetske tačke u prozoru.
fn screen(view: &Entity<Workspace>, cx: &mut VisualTestContext, p: (f32, f32)) -> Point<Pixels> {
    view.read_with(cx, |this, _| {
        let (x, y) = this.view.to_screen(p);
        let origin = this.canvas_bounds.get().origin;
        point(origin.x + px(x), origin.y + px(y))
    })
}

fn center(view: &Entity<Workspace>, cx: &mut VisualTestContext, id: Id) -> Point<Pixels> {
    let p = net(view, cx).get(id).map(|e| (e.x, e.y)).unwrap();
    screen(view, cx, p)
}

fn net(view: &Entity<Workspace>, cx: &mut VisualTestContext) -> Network {
    view.read_with(cx, |this, _| this.net.clone())
}

fn click(view: &Entity<Workspace>, cx: &mut VisualTestContext, id: Id) {
    let p = center(view, cx, id);
    cx.simulate_click(p, Modifiers::default());
    cx.run_until_parked();
}

fn pick(view: &Entity<Workspace>, cx: &mut VisualTestContext, tool: Tool) {
    view.update_in(cx, |this, window, cx| this.pick_tool(tool, window, cx));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn starts_with_solved_example(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    view.read_with(cx, |this, _| {
        assert!(matches!(this.outcome, Some(Ok(Outcome::LoadFlow(_)))));
        assert!(!this.is_dirty());
    });
}

#[gpui_kit::test]
fn drag_is_one_undo_step(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    let before = net(&view, cx);
    let bus = before.elements[1].id;
    let from = center(&view, cx, bus);
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    for step in 1..=5 {
        let to = point(from.x + px(20.0 * step as f32), from.y);
        cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    }
    cx.simulate_mouse_up(from, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    let moved = net(&view, cx);
    assert!(moved.get(bus).unwrap().x > before.get(bus).unwrap().x);

    cx.simulate_keystrokes("cmd-z");
    assert_eq!(net(&view, cx), before);
    cx.simulate_keystrokes("cmd-shift-z");
    assert_eq!(net(&view, cx), moved);
}

#[gpui_kit::test]
fn delete_and_undo(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    let before = net(&view, cx);
    click(&view, cx, before.elements[1].id);
    cx.simulate_keystrokes("backspace");
    // Sa NN sabirnicom odlaze trafo i potrošač.
    assert_eq!(net(&view, cx).elements.len(), 2);
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(net(&view, cx), before);
}

#[gpui_kit::test]
fn typing_edits_field_not_diagram(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    let before = net(&view, cx);
    let load = before.elements[4].id;
    click(&view, cx, load);
    view.update_in(cx, |this, window, cx| {
        this.fields[2].input.update(cx, |input, cx| input.focus(window, cx));
    });
    cx.run_until_parked();
    let power = |view: &Entity<Workspace>, cx: &mut VisualTestContext| match net(view, cx)
        .get(load)
        .unwrap()
        .kind
    {
        Kind::Load { p_mw, .. } => p_mw,
        _ => unreachable!(),
    };
    cx.simulate_keystrokes("cmd-a");
    cx.simulate_input("310");
    cx.run_until_parked();
    assert_eq!(power(&view, cx), 0.31);
    // Brisanje u polju ne sme da obriše element.
    cx.simulate_keystrokes("backspace");
    assert_eq!(power(&view, cx), 0.031);

    cx.simulate_keystrokes("cmd-a");
    cx.simulate_input("x");
    cx.run_until_parked();
    assert_eq!(power(&view, cx), 0.031);
    view.read_with(cx, |this, _| assert!(this.fields[2].error.is_some()));

    // Sve kucanje u jednom polju je jedan korak.
    view.update_in(cx, |this, window, cx| this.undo(&Undo, window, cx));
    assert_eq!(net(&view, cx), before);
}

#[gpui_kit::test]
fn draw_network_with_mouse(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    view.update_in(cx, |this, window, cx| this.new_document(&New, window, cx));
    cx.run_until_parked();

    let mut buses = vec![];
    for y in [-100.0, 100.0] {
        pick(&view, cx, Tool::Bus);
        let at = screen(&view, cx, (0.0, y));
        cx.simulate_click(at, Modifiers::default());
        cx.run_until_parked();
        buses.push(net(&view, cx).elements.last().unwrap().id);
    }
    // Iste sabirnice od 20 kV: trafo se odbija, vod prolazi.
    pick(&view, cx, Tool::Transformer);
    click(&view, cx, buses[0]);
    click(&view, cx, buses[1]);
    assert_eq!(net(&view, cx).elements.len(), 2);
    pick(&view, cx, Tool::Line);
    click(&view, cx, buses[0]);
    click(&view, cx, buses[1]);
    for (tool, bus) in [(Tool::Grid, buses[0]), (Tool::Load, buses[1])] {
        pick(&view, cx, tool);
        click(&view, cx, bus);
    }
    let drawn = net(&view, cx);
    assert_eq!(drawn.elements.len(), 5);
    assert_eq!(drawn.validate(), vec![]);
    view.read_with(cx, |this, _| {
        assert!(matches!(&this.outcome, Some(Ok(Outcome::LoadFlow(lf))) if lf.buses.len() == 2));
    });
}

#[gpui_kit::test]
fn save_and_open_roundtrip(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    let folder = std::env::temp_dir().join(format!("openetap-test-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("mreža.json");

    view.update(cx, |this, cx| this.edit(cx, |net| net.name = "Čuvena".into()));
    let expected = net(&view, cx);
    view.update_in(cx, |this, window, cx| this.save(&Save, window, cx));
    cx.simulate_new_path_selection(|_| Some(path.clone()));
    cx.run_until_parked();
    view.read_with(cx, |this, _| assert!(!this.is_dirty() && this.path.as_ref() == Some(&path)));

    // Otvaranje preko nesačuvane izmene prvo pita.
    view.update(cx, |this, cx| this.edit(cx, |net| net.elements.clear()));
    view.update_in(cx, |this, window, cx| super::Workspace::open(this, &Open, window, cx));
    cx.run_until_parked();
    assert!(cx.has_pending_prompt() && !cx.did_prompt_for_paths());
    cx.simulate_prompt_answer("Odbaci izmene");
    cx.run_until_parked();
    cx.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
    cx.run_until_parked();
    assert_eq!(net(&view, cx), expected);

    // Pokvaren fajl ne dira otvorenu mrežu.
    let broken = folder.join("los.json");
    std::fs::write(&broken, "{").unwrap();
    view.update_in(cx, |this, window, cx| super::Workspace::open(this, &Open, window, cx));
    cx.run_until_parked();
    cx.simulate_path_prompt_response(|_| Some(vec![broken.clone()]));
    cx.run_until_parked();
    assert_eq!(net(&view, cx), expected);
    std::fs::remove_dir_all(&folder).unwrap();
}

#[gpui_kit::test]
fn every_example_renders_every_study(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    for i in 0..openetap_core::catalog::catalog().examples.len() {
        view.update_in(cx, |this, window, cx| this.open_example(i, window, cx));
        for study in [
            Study::LoadFlow,
            Study::ShortCircuit(Case::Max),
            Study::ShortCircuit(Case::Min),
            Study::Cables,
            Study::Starting,
        ] {
            for tab in 0..4 {
                view.update(cx, |this, cx| {
                    this.run(study, cx);
                    this.tab = tab;
                    cx.notify();
                });
                cx.run_until_parked();
            }
            view.read_with(cx, |this, _| {
                // Bez vodova nema šta da se proverava, pa se ispisuje objašnjenje.
                let lines = this.net.elements.iter().any(|e| matches!(e.kind, Kind::Line { .. }));
                let motors = this.net.elements.iter().any(|e| matches!(e.kind, Kind::Motor { .. }));
                let solvable = match study {
                    Study::Cables => lines,
                    Study::Starting => motors,
                    _ => true,
                };
                assert_eq!(matches!(this.outcome, Some(Ok(_))), solvable);
            });
        }
        for e in net(&view, cx).elements {
            view.update_in(cx, |this, window, cx| this.select(Some(e.id), window, cx));
            cx.run_until_parked();
        }
    }
    // Sve je stalo na platno.
    view.read_with(cx, |this, _| {
        let size = this.canvas_bounds.get().size;
        for e in &this.net.elements {
            let (x, y) = this.view.to_screen((e.x, e.y));
            assert!(x > 0.0 && y > 0.0 && px(x) < size.width && px(y) < size.height, "{}", e.name);
        }
        assert_eq!(geometry::hit(&this.net, (1e5, 1e5), 5.0), None);
    });
}

#[gpui_kit::test]
fn linked_fields_follow_each_other(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    let start = net(&view, cx);
    let text = |view: &Entity<Workspace>, cx: &mut VisualTestContext, label: &str| {
        view.read_with(cx, |this, cx| {
            let field = this.fields.iter().find(|f| f.label.as_ref() == label).unwrap();
            field.input.read(cx).value().to_string()
        })
    };
    let enter = |view: &Entity<Workspace>, cx: &mut VisualTestContext, label: &str, value: &str| {
        view.update_in(cx, |this, window, cx| {
            let field = this.fields.iter().find(|f| f.label.as_ref() == label).unwrap();
            field.input.update(cx, |input, cx| input.focus(window, cx));
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("cmd-a");
        cx.simulate_input(value);
        cx.run_until_parked();
    };
    click(&view, cx, start.elements[2].id);
    enter(&view, cx, "Napon mreže", "21 kV");
    assert_eq!(text(&view, cx, "Napon mreže"), "21 kV");

    click(&view, cx, start.elements[3].id);
    enter(&view, cx, "Prenosni odnos U1/U2", "40");
    assert_eq!(text(&view, cx, "Napon sekundara U2"), "500");
    view.update_in(cx, |this, window, cx| this.match_transformer(window, cx));
    assert_eq!(text(&view, cx, "Prenosni odnos U1/U2"), "50");
}

#[gpui_kit::test]
fn clicked_bus_is_fault_location(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    view.update(cx, |this, cx| this.run(Study::ShortCircuit(Case::Max), cx));
    let bus = net(&view, cx).elements[0].id;
    view.read_with(cx, |this, _| assert_ne!(this.impedance_method().unwrap().0, bus));
    click(&view, cx, bus);
    view.read_with(cx, |this, _| assert_eq!(this.impedance_method().unwrap().0, bus));
}

#[gpui_kit::test]
fn vector_group_controls_single_phase_fault(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    view.update(cx, |this, cx| this.run(Study::ShortCircuit(Case::Max), cx));
    let start = net(&view, cx);
    let (lv, trafo) = (start.elements[1].id, start.elements[3].id);
    let single = |view: &Entity<Workspace>, cx: &mut VisualTestContext| {
        view.read_with(cx, |this, _| match &this.outcome {
            Some(Ok(Outcome::ShortCircuit(sc))) => sc.buses[&lv].ikss1_ka,
            _ => panic!("nema kratkog spoja"),
        })
    };
    click(&view, cx, trafo);
    assert!(single(&view, cx) > 10.0);
    let fields = view.read_with(cx, |this, _| this.fields.len());
    view.update_in(cx, |this, window, cx| this.set_vector_group(VectorGroup::Dd, window, cx));
    cx.run_until_parked();
    assert_eq!(single(&view, cx), 0.0);
    // Nulta polja nemaju smisla kad sprega ne propušta nultu struju.
    assert_eq!(view.read_with(cx, |this, _| this.fields.len()), fields - 2);
}

#[gpui_kit::test]
fn compensation_adds_capacitor(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    let start = net(&view, cx);
    let load = start.elements.iter().find(|e| matches!(e.kind, Kind::Load { .. })).unwrap().id;
    // cos φ potrošača je već 0,952, pa prvo traži viši cilj.
    view.update_in(cx, |this, window, cx| {
        this.select(Some(load), window, cx);
        this.edit_selected(window, cx, |e| {
            if let Kind::Load { target_cos_phi, .. } = &mut e.kind {
                *target_cos_phi = 1.0;
            }
        });
        this.add_compensation(window, cx);
    });
    cx.run_until_parked();
    let added = net(&view, cx).elements.last().unwrap().kind.clone();
    assert!(matches!(added, Kind::Capacitor { q_mvar, .. } if q_mvar == 0.08), "{added:?}");
}

#[gpui_kit::test]
fn choosing_a_standard_changes_the_network(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    let before = net(&view, cx);
    assert_eq!(before.standard.id, "srps");
    view.update_in(cx, |this, window, cx| this.use_standard("nec", window, cx));
    cx.run_until_parked();
    let after = net(&view, cx);
    assert_eq!((after.standard.id.as_str(), after.f_hz), ("nec", 60.0));
    pick(&view, cx, Tool::Bus);
    let p = screen(&view, cx, (0.0, 80.0));
    cx.simulate_click(p, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(net(&view, cx).elements.last().unwrap().bus_vn(), Some(13.8));
    view.update_in(cx, |this, window, cx| {
        this.undo(&Undo, window, cx);
        this.undo(&Undo, window, cx);
    });
    assert_eq!(net(&view, cx), before);
}

#[gpui_kit::test]
fn standard_values_can_be_typed(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    view.update_in(cx, |this, window, cx| this.toggle_standard(window, cx));
    cx.run_until_parked();
    let (index, input) = view.read_with(cx, |this, _| {
        let at = this.fields.iter().position(|f| f.label.contains("sopstvenog trafoa")).unwrap();
        (at, this.fields[at].input.clone())
    });
    let mut type_in = |text: &str| {
        input.update_in(cx, |input, window, cx| {
            input.focus(window, cx);
            input.set_value("", window, cx);
        });
        cx.simulate_input(text);
        cx.run_until_parked();
        view.read_with(cx, |this, _| {
            (this.net.standard.clone(), this.fields[index].error.is_some(), this.can_undo())
        })
    };
    let (standard, wrong, _) = type_in("6,5");
    assert_eq!(standard.value("drop_own"), 6.5);
    assert!(!wrong && standard.id.is_empty() && standard.name.ends_with("(izmenjen)"));
    let (standard, wrong, changed) = type_in("abc");
    assert!(wrong && changed);
    assert_eq!(standard.value("drop_own"), 6.5, "neispravan unos ne menja vrednost");
}

/// Sve što je obojeno na šemi mora da ima i napisan razlog.
#[gpui_kit::test]
fn every_colored_element_says_why(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    for i in 0..openetap_core::catalog::catalog().examples.len() {
        view.update_in(cx, |this, window, cx| {
            this.open_example(i, window, cx);
            // Uvećano opterećenje i spor zalet, da upozorenja sigurno bude.
            this.edit(cx, |net| {
                for e in &mut net.elements {
                    match &mut e.kind {
                        Kind::Load { p_mw, .. } => *p_mw *= 1.6,
                        Kind::Motor { t_start_s, .. } => *t_start_s = 60.0,
                        _ => {}
                    }
                }
            });
        });
        for study in [Study::LoadFlow, Study::Cables, Study::Starting] {
            view.update(cx, |this, cx| this.run(study, cx));
            cx.run_until_parked();
            view.read_with(cx, |this, _| {
                let problems = this.problems();
                for (id, o) in this.overlays() {
                    let colored = o.severity != crate::paint::Severity::Normal;
                    let name = this.net.name_of(id);
                    assert_eq!(colored, problems.iter().any(|p| p.id == id), "{name}");
                }
            });
        }
    }
}
