# OpenETAP

An open-source desktop app for power engineering students, made by the
[JigJoy](https://github.com/jigjoy-ai) team. Draw a single-line diagram, and load
flow and short-circuit results are calculated as you draw. Every result comes
with its full working: base values, branch parameters, admittance matrix,
Jacobian and iterations.

Everything is written in Rust. The interface uses
[GPUI](https://github.com/zed-industries/gpui) (the framework behind the Zed
editor) with components from [GPUI Kit](https://github.com/longbridge/gpui-kit).
The app's interface and reports are currently in Serbian.

> This is a learning tool. It has not been validated for producing design
> documentation.

## Download

| System | File |
| --- | --- |
| Windows 10/11 (x64) | [OpenETAP-windows-x86_64.zip](https://github.com/jigjoy-ai/openetap/releases/latest/download/OpenETAP-windows-x86_64.zip) |
| macOS 11+ (Apple Silicon and Intel) | [OpenETAP-macos.zip](https://github.com/jigjoy-ai/openetap/releases/latest/download/OpenETAP-macos.zip) |
| Linux (x86_64, glibc 2.35+, Vulkan) | [OpenETAP-linux-x86_64.tar.gz](https://github.com/jigjoy-ai/openetap/releases/latest/download/OpenETAP-linux-x86_64.tar.gz) |

The packages are not signed with a developer certificate, so the system will
warn you the first time you open the app:

- **Windows:** click "More info", then "Run anyway".
- **macOS:** try to open the app, then go to System Settings → Privacy &
  Security → "Open Anyway".
- **Linux:** extract the archive, then run `./OpenETAP/openetap`. It is tested on
  Ubuntu 24.04. On Ubuntu 22.04 without a graphics card (software Vulkan, e.g. in
  a virtual machine) the window stays blank.

## Running from source

You need [rustup](https://rustup.rs); it picks up the right Rust version from
`rust-toolchain.toml`. On macOS you also need the Xcode tools. The packages
Linux needs are listed in `.github/workflows/build.yml`.

```sh
cargo run --release -p openetap
```

Development happens on macOS. Packages for all three systems are built on
GitHub, where each one is also test-launched.

## Features

- **Elements:** bus, external grid, synchronous generator, load, induction
  motor, capacitor, line, two-winding transformer with tap changer
- **Load flow:** Newton-Raphson in polar coordinates
- **Short circuit:** three-phase, line-to-line and single-phase-to-earth, IEC
  60909-0, maximum and minimum currents (Ik3″, Ik2″, Ik1″, ip, Sk″), including
  transformer vector group and earthing
- **Impedance method:** R and X of every component from the source to the fault,
  referred to the fault voltage and summed
- **Cables:** choose a type, or a material and cross-section; resistance per
  kilometre comes from the selected standard's table (IEC 60228), corrected to
  operating temperature
- **Loads** are entered as current and cos φ, or as P and Q
- **Input with units:** voltages are in volts, but a field also accepts "10 kV"
- **Cable checks:** ampacity, voltage drop, short-circuit heating, breaking
  capacity and automatic disconnection
- **Breakers (Eaton):** motor-protective circuit-breakers PKZM0 (0.1–32 A),
  PKZM4 (10–65 A) and NZM-M (32–200 A) are selected on the motor. NZM-A breakers
  (15–500 A) serve as the main breaker of a distribution board on a low-voltage
  bus, or at the start of a cable. Motors and buses only offer breakers that suit
  the current and the fault level; cables offer those that suit the cable's
  current. Settings, breaking and making capacity, motor starting and selectivity
  are checked
- **Protection:** time-current curves for NH gG fuses, Eaton NZM and PKZM, and
  B, C and D miniature circuit-breakers, with a selectivity check
- **Motor starting:** direct-on-line and star-delta, voltage drop, starting
  torque, and whether the protection rides through the start
- **Compensation:** required capacitor power, resulting current and losses,
  harmonics, detuning reactor and resonance
- **Warnings** state which limit was exceeded and by how much
- **Choice of standard:** SRPS (default), IEC, DIN VDE, NF, CEI, REBT, BS,
  AS/NZS, IS, GB, NBR, NEC and CSA; values can be edited and saved as your own
  standard
- **Database** of typical lines, transformers, devices and examples that you can
  extend
- **HTML report**, ready to print or save as PDF from the browser

| Action | Shortcut (⌘ instead of Ctrl on macOS) |
| --- | --- |
| Load flow / short circuit / cable checks / motor starting | F5 / F6 / F7 / F8 |
| Undo / redo | Ctrl+Z / Ctrl+Shift+Z |
| Save / open / report | Ctrl+S / Ctrl+O / Ctrl+E |
| Fit network to screen | Ctrl+0 |
| Keep the tool active after placing | Shift+click |
| Delete / cancel | Backspace / Esc |

## Standards and database

The standard is selected in the right-hand panel when no element is selected. It
determines nominal voltages, frequency, the c and K_T factors, permitted voltage
drop, disconnection time, the Icm/Icu ratio, motor starting limits and warning
thresholds. Each standard lists its sources and which values **have not been
verified** against the text of the standard itself. Most standards are paid
documents, so compare the values with your own copy for a real project.

The selected standard is stored in the network file together with its values, so
the same network gives the same result everywhere.

All data lives in an SQLite database created on first launch:

| System | File |
| --- | --- |
| macOS | `~/Library/Application Support/OpenETAP/openetap.db` |
| Linux | `~/.local/share/openetap/openetap.db` |
| Windows | `%APPDATA%\OpenETAP\openetap.db` |

Set the `OPENETAP_DB` variable to use a different file. The tables are described
in `crates/core/data/schema.sql`. A new row appears after you click "Učitaj bazu
ponovo" (reload database), for example:

```sql
INSERT INTO standard (id, name, region, base, sources, note, ord)
    VALUES ('company', 'Internal standard', 'Serbia', 'srps', '', '', 50);
INSERT INTO standard_value VALUES ('company', 'drop_own', 4);  -- the rest comes from SRPS
```

A new version of the app replaces the built-in rows (`builtin = 1`) and leaves
yours alone. So don't edit a built-in row; add your own instead.

Only formulas and their coefficients remain in the code, e.g.
κ = 1.02 + 0.98·e^(−3R/X).

## Limitations

- A standard changes values, not the method. Short circuit always follows IEC
  60909, so NEC / ANSI is not a calculation to ANSI/IEEE C37.
- Conductor resistances are for mm² cross-sections; American AWG sizes are not in
  the database. Resistance is for direct current, without skin effect, which only
  matters for large cross-sections.
- Load flow uses resistance at 20 °C, while cable checks use operating
  temperature.
- Line reactances in the catalogue apply at 50 Hz and are not converted to 60 Hz.
- Disconnection time of every low-voltage line is compared with the limit for
  final circuits; the longer time for distribution circuits (5 s) is not applied.
- Voltage drop is compared with the limit for other loads, not for lighting.
- Generator reactive power is not limited.
- There is no double line-to-earth fault.
- In an isolated network, capacitive earth-fault current is not calculated (it
  shows 0).
- Zero-sequence impedances of catalogue lines are approximate; enter the
  manufacturer's data.
- The transformer vector group phase shift is not shown in the angles.
- Motor contribution to short-circuit current is not calculated.
- Device curves were read from manufacturers' catalogues (sources are in the
  `device` table). Selectivity is derived from the curves rather than from
  manufacturers' tables, so for two breakers it can be stricter than the tables.
- Eaton data was read from public catalogues and manuals (the source is listed
  with each device in the database). PKZM curves are matched to the printed times
  at 3·Ir and 7.2·Ir and apply with all three phases loaded. NZM breakers with
  electronic trip units and breakers above 500 A are not included.
- Harmonics are entered at the bus; their propagation through the network is not
  calculated.
- There are no three-winding transformers.

## Accuracy

Tests compare the results with [pandapower](https://www.pandapower.org) on the
built-in examples, and load flow also on the IEEE 9 and IEEE 14 networks. The
`uzemljenje` (earthing) network checks the single-phase fault for vector groups
Dyn, Yyn, YNyn and YNd; Yzn has no independent check. The permitted deviation is
10⁻⁶. The motor and compensation examples are also compared with hand
calculations from lectures (`tests/predavanja.rs`). Python is only needed to
generate new reference results:

```sh
python3 -m venv .venv && .venv/bin/pip install -r tools/validation/requirements.txt
cargo run -p openetap-core --example export_examples -- crates/core/tests/data
.venv/bin/python tools/validation/generate.py crates/core/tests/data
```

## Code

```
crates/core   model, calculations, catalogue, working steps; no UI
  data/         database schema and initial content
crates/app    GPUI application
  geometry.rs   routing and hit testing, no GPUI types
  paint.rs      diagram drawing
  workspace.rs  state and all edits
  view.rs       window layout
packaging     macOS bundle data and the package launch test
```

```sh
cargo test                    # everything
cargo test -p openetap-core   # calculations only, without GPUI
```

The app can be driven from a script, with screenshots
([commands](https://gpui-kit.com/docs/driver.md)):

```sh
printf 'click label:"Kratak spoj"\nscreenshot /tmp/ks.png\n' |
  GPUI_KIT_DRIVER=stdin cargo run -p openetap --features driver
```

## Team and license

OpenETAP is developed by the [JigJoy](https://github.com/jigjoy-ai) team and
released under the Apache 2.0 license. Catalogue data is based on pandapower's
standard types (BSD-3-Clause, © University of Kassel and Fraunhofer IEE).

This project is not affiliated with ETAP / Operation Technology, Inc. or Eaton.
