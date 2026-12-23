"""Pravi referentne rezultate za testove jezgra pomoću pandapowera.

    cargo run -p openetap-core --example export_examples -- crates/core/tests/data
    python tools/validation/generate.py crates/core/tests/data

Čita sve `<ime>.json` mreže, dodaje IEEE test mreže (case9, case14) prevedene u
naš format, i za svaku piše `<ime>.expected.json`.
"""

import json
import math
import sys
from pathlib import Path

import pandapower as pp
import pandapower.networks as nw
import pandapower.pd2ppc_zero as pd2ppc_zero
import pandapower.shortcircuit as sc


def to_pandapower(data):
    net = pp.create_empty_network(f_hz=data["f_hz"])
    index = {}
    elements = data["elements"]
    for e in elements:
        if e["type"] == "bus":
            index[e["id"]] = pp.create_bus(net, e["vn_kv"], in_service=e["in_service"])
    for e in elements:
        t, on = e["type"], e["in_service"]
        if t == "grid":
            i = pp.create_ext_grid(net, index[e["bus"]], e["vm_pu"], s_sc_max_mva=e["sk_max_mva"],
                                   s_sc_min_mva=e["sk_min_mva"], rx_max=e["rx"], rx_min=e["rx"], in_service=on,
                                   **{f"x0x_{c}": e["x0x1"] if e["earthed"] else 1e12 for c in ("max", "min")},
                                   **{f"r0x0_{c}": e["r0x0"] for c in ("max", "min")})
        elif t == "generator":
            i = pp.create_gen(net, index[e["bus"]], e["p_mw"], e["vm_pu"], sn_mva=e["sn_mva"], vn_kv=e["vn_kv"],
                              xdss_pu=e["xdss_pu"], rdss_ohm=e["rdss_ohm"], cos_phi=e["cos_phi"], in_service=on)
        elif t == "load":
            i = pp.create_load(net, index[e["bus"]], e["p_mw"], e["q_mvar"], in_service=on)
        elif t == "motor":
            p = e["pn_mw"] / (e["eta_percent"] / 100)
            i = pp.create_load(net, index[e["bus"]], p, p * math.tan(math.acos(e["cos_phi"])), in_service=on)
        elif t == "capacitor":
            i = pp.create_shunt(net, index[e["bus"]], q_mvar=-e["q_mvar"], in_service=on)
        elif t == "line":
            i = pp.create_line_from_parameters(
                net, index[e["from"]], index[e["to"]], e["length_km"], e["r_ohm_km"], e["x_ohm_km"], e["c_nf_km"],
                e["max_i_ka"], r0_ohm_per_km=e["r0_ohm_km"], x0_ohm_per_km=e["x0_ohm_km"], c0_nf_per_km=0.0, df=e.get("k_load", 1.0),
                endtemp_degree=e["end_temp_c"], in_service=on)
        elif t == "transformer":
            i = pp.create_transformer_from_parameters(
                net, index[e["hv"]], index[e["lv"]], e["sn_mva"], e["vn_hv_kv"], e["vn_lv_kv"], e["vkr_percent"],
                e["vk_percent"], e["pfe_kw"], e["i0_percent"], tap_side="hv", tap_neutral=0, tap_pos=e["tap_pos"],
                tap_step_percent=e["tap_step_percent"], tap_changer_type="Ratio", in_service=on,
                vector_group=e["group"], vk0_percent=e["vk_percent"] * e["z0z1"],
                vkr0_percent=e["vkr_percent"] * e["z0z1"], xn_ohm=0.0,
                # Za YNyn pandapower otpor vezuje za zvezdište primara, a kod nas je na sekundaru.
                rn_ohm=e["rn_ohm"] * ((e["vn_hv_kv"] / e["vn_lv_kv"]) ** 2 if e["group"] == "YNyn" else 1),
                # Naš Z0 već obuhvata magnećenje: kod Yyn je redno (≈ 0), kod YNyn otočno (≈ ∞).
                mag0_percent=1e-9 if e["group"] == "Yyn" else 1e12, mag0_rx=0.0, si0_hv_partial=0.5)
        else:
            continue
        index[e["id"]] = i
    return net, index


def expected(data, short_circuit):
    net, index = to_pandapower(data)
    pp.runpp(net, algorithm="nr", tolerance_mva=1e-9, init="flat", numba=False)
    ids = {t: [e["id"] for e in data["elements"] if e["type"] == t] for t in
           ("bus", "line", "transformer", "grid", "generator")}
    out = {"load_flow": {"bus": {}, "branch": {}, "source": {}}}
    for i in ids["bus"]:
        r = net.res_bus.loc[index[i]]
        if not math.isnan(r.vm_pu):
            out["load_flow"]["bus"][i] = [r.vm_pu, r.va_degree]
    for i in ids["line"]:
        r = net.res_line.loc[index[i]]
        out["load_flow"]["branch"][i] = [r.p_from_mw, r.q_from_mvar, r.p_to_mw, r.q_to_mvar, r.loading_percent]
    for i in ids["transformer"]:
        r = net.res_trafo.loc[index[i]]
        out["load_flow"]["branch"][i] = [r.p_hv_mw, r.q_hv_mvar, r.p_lv_mw, r.q_lv_mvar, r.loading_percent]
    for t, table in (("grid", net.res_ext_grid), ("generator", net.res_gen)):
        for i in ids[t]:
            out["load_flow"]["source"][i] = [table.p_mw[index[i]], table.q_mvar[index[i]]]
    # Motor pri polasku je konstantna impedansa; ostali rade.
    out["starting"] = {}
    for e in data["elements"]:
        if e["type"] != "motor" or not e["in_service"]:
            continue
        net.load.loc[index[e["id"]], "in_service"] = False
        s = e["pn_mw"] / (e["eta_percent"] / 100) / e["cos_phi"] * e["ik_in"] / (3 if e["star_delta"] else 1)
        shunt = pp.create_shunt(net, index[e["bus"]], p_mw=s * e["cos_start"],
                                q_mvar=s * math.sin(math.acos(e["cos_start"])))
        pp.runpp(net, algorithm="nr", tolerance_mva=1e-9, init="flat", numba=False)
        out["starting"][e["id"]] = [net.res_bus.vm_pu[index[e["bus"]]], net.res_shunt.p_mw[shunt]]
        net.shunt.drop(shunt, inplace=True)
        net.load.loc[index[e["id"]], "in_service"] = True
    if short_circuit:
        for case in ("max", "min"):
            sc.calc_sc(net, fault="3ph", case=case, ip=True, topology="meshed", kappa_method="C", lv_tol_percent=10)
            out[f"short_circuit_{case}"] = {
                i: [r.ikss_ka, r.skss_mw, r.ip_ka, r.rk_ohm, r.xk_ohm]
                for i in ids["bus"] for r in [net.res_bus_sc.loc[index[i]]] if not math.isnan(r.ikss_ka)}
            sc.calc_sc(net, fault="2ph", case=case, lv_tol_percent=10)
            for i, row in out[f"short_circuit_{case}"].items():
                row.append(net.res_bus_sc.ikss_ka[index[i]])
            sc.calc_sc(net, fault="1ph", case=case, lv_tol_percent=10)
            for i, row in out[f"short_circuit_{case}"].items():
                row.append(net.res_bus_sc.ikss_ka[index[i]])
    return out


def from_pandapower(net, name):
    """IEEE mreža u našem formatu. Podaci za KS u njoj ne postoje, pa su proizvoljni."""
    elements, ids = [], {}

    def add(kind, **fields):
        elements.append({"id": len(elements) + 1, "name": f"{kind}{len(elements) + 1}", "x": 0.0, "y": 0.0,
                         "in_service": True, "type": kind, **fields})
        return len(elements)

    for i, r in net.bus.iterrows():
        ids[i] = add("bus", vn_kv=float(r.vn_kv), width=160.0)
    for _, r in net.ext_grid.iterrows():
        add("grid", bus=ids[r.bus], vm_pu=float(r.vm_pu), sk_max_mva=1000.0, sk_min_mva=800.0, rx=0.1, earthed=True, x0x1=1.0,
            r0x0=0.1)
    for _, r in net.gen.iterrows():
        add("generator", bus=ids[r.bus], p_mw=float(r.p_mw), vm_pu=float(r.vm_pu), sn_mva=100.0,
            vn_kv=float(net.bus.vn_kv[r.bus]), xdss_pu=0.2, rdss_ohm=0.0, cos_phi=0.85)
    for _, r in net.load.iterrows():
        add("load", bus=ids[r.bus], p_mw=float(r.p_mw), q_mvar=float(r.q_mvar))
    for _, r in net.shunt.iterrows():
        assert r.p_mw == 0 and r.q_mvar <= 0
        add("capacitor", bus=ids[r.bus], q_mvar=float(-r.q_mvar))
    for _, r in net.line.iterrows():
        add("line", **{"from": ids[r.from_bus], "to": ids[r.to_bus]}, length_km=float(r.length_km),
            r_ohm_km=float(r.r_ohm_per_km), x_ohm_km=float(r.x_ohm_per_km), c_nf_km=float(r.c_nf_per_km),
            max_i_ka=float(r.max_i_ka), r0_ohm_km=0.0, x0_ohm_km=1.0, end_temp_c=80.0)
    for _, r in net.trafo.iterrows():
        # Regulator uračunat u nazivni napon VN strane, jer IEEE koraci nisu celi brojevi.
        assert math.isnan(r.tap_pos) or r.tap_side == "hv"
        tap = 1.0 if math.isnan(r.tap_pos) else 1 + (r.tap_pos - r.tap_neutral) * r.tap_step_percent / 100
        add("transformer", hv=ids[r.hv_bus], lv=ids[r.lv_bus], sn_mva=float(r.sn_mva), vn_hv_kv=float(r.vn_hv_kv * tap),
            vn_lv_kv=float(r.vn_lv_kv), vk_percent=float(r.vk_percent), vkr_percent=float(r.vkr_percent),
            pfe_kw=float(r.pfe_kw), i0_percent=float(abs(r.i0_percent)), tap_pos=0.0, tap_step_percent=0.0, group="Dyn",
            z0z1=1.0, rn_ohm=0.0)
    return {"version": 2, "name": name, "f_hz": float(net.f_hz), "elements": elements}


def earthing_network():
    """Sve sprege koje pandapower ume, otpor zvezdišta i paralelni vodovi."""
    elements = []

    def add(kind, **fields):
        elements.append({"id": len(elements) + 1, "name": f"{kind}{len(elements) + 1}", "x": 0.0, "y": 0.0,
                         "in_service": True, "type": kind, **fields})
        return len(elements)

    def trafo(hv, lv, sn, uhv, ulv, uk, ukr, group, z0z1, rn=0.0):
        add("transformer", hv=hv, lv=lv, sn_mva=sn, vn_hv_kv=uhv, vn_lv_kv=ulv, vk_percent=uk, vkr_percent=ukr,
            pfe_kw=0.0, i0_percent=0.0, tap_pos=0.0, tap_step_percent=0.0, group=group, z0z1=z0z1, rn_ohm=rn)

    def line(a, b, km, r, x, r0, x0):
        add("line", **{"from": a, "to": b}, length_km=km, r_ohm_km=r, x_ohm_km=x, c_nf_km=0.0, max_i_ka=0.5,
            r0_ohm_km=r0, x0_ohm_km=x0, end_temp_c=80.0)

    a, b, c, d, e, f, g, h, i = (add("bus", vn_kv=v, width=160.0)
                                 for v in (220.0, 110.0, 110.0, 20.0, 20.0, 0.4, 0.4, 0.4, 20.0))
    add("grid", bus=a, vm_pu=1.0, sk_max_mva=5000.0, sk_min_mva=4000.0, rx=0.1, earthed=True, x0x1=1.3, r0x0=0.2)
    trafo(a, b, 100.0, 220.0, 110.0, 12.0, 0.26, "YNyn", 0.9)
    line(b, c, 20.0, 0.12, 0.39, 0.27, 1.17)
    line(b, c, 25.0, 0.19, 0.41, 0.34, 1.23)
    trafo(c, d, 40.0, 110.0, 20.0, 16.2, 0.34, "YNyn", 0.85, 40.0)
    line(d, e, 6.0, 0.2, 0.116, 2.4, 0.12)
    trafo(e, f, 0.4, 20.0, 0.4, 6.0, 1.425, "Dyn", 1.0)
    trafo(e, g, 0.25, 20.0, 0.4, 6.0, 1.44, "Yyn", 7.0, 0.01)
    line(f, h, 0.3, 0.208, 0.08, 0.832, 0.32)
    trafo(c, i, 25.0, 110.0, 20.0, 12.0, 0.41, "YNd", 0.85, 5.0)
    return {"version": 2, "name": "uzemljenje", "f_hz": 50.0, "elements": elements}


def main():
    folder = Path(sys.argv[1])
    # pandapower dodaje mali izmišljeni nulti odvod na generator, a kod nas mu je zvezdište izolovano.
    pd2ppc_zero._add_gen_sc_impedance_zero = lambda net, ppc: None
    data = earthing_network()
    (folder / "uzemljenje.json").write_text(json.dumps(data, indent=1, ensure_ascii=False))
    for name, make in (("ieee9", nw.case9), ("ieee14", nw.case14)):
        reference = make()
        pp.runpp(reference, tolerance_mva=1e-9, numba=False)
        data = from_pandapower(reference, name)
        ours, index = to_pandapower(data)
        pp.runpp(ours, tolerance_mva=1e-9, init="flat", numba=False)
        # Prevod u naš format ne sme da promeni mrežu.
        assert (ours.res_bus.vm_pu.values - reference.res_bus.vm_pu.values).__abs__().max() < 1e-6, name
        (folder / f"{name}.json").write_text(json.dumps(data, indent=1, ensure_ascii=False))
    for path in sorted(folder.glob("*.json")):
        if path.name.endswith(".expected.json"):
            continue
        data = json.loads(path.read_text())
        result = expected(data, short_circuit=not path.name.startswith("ieee")
                          # pandapower ne ume bez K_T; taj primer se poredi sa predavanjem.
                          and data.get("standard", {}).get("values", {}).get("use_kt", 1))
        path.with_suffix(".expected.json").write_text(json.dumps(result, indent=1))
        print("ok", path.name)


if __name__ == "__main__":
    main()
