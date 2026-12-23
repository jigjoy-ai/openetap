-- Šema baze OpenETAP-a. Program sadrži samo formule; svi podaci su ovde.
-- builtin = 1 imaju redovi iz seed.sql. Nova verzija programa menja samo njih,
-- a redove koje je dodao korisnik (builtin = 0) ne dira.

CREATE TABLE setting (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

-- Opis parametara standarda: iz ovoga nastaju polja u programu.
-- Parametar r20_<materijal> je otpor žile za svaki presek; naziv materijala je
-- deo oznake pre dvotačke, pa se nov materijal dodaje samo ovde.
-- Parametar bez step_unit je jedan broj. Ostali su tabele „do vrednosti X važi Y“.
CREATE TABLE parameter (
    key       TEXT PRIMARY KEY,
    grp       TEXT NOT NULL,
    label     TEXT NOT NULL,
    unit      TEXT NOT NULL,
    step_unit TEXT,
    min       REAL NOT NULL,
    max       REAL NOT NULL,
    ord       INTEGER NOT NULL
);

CREATE TABLE standard (
    id      TEXT PRIMARY KEY,
    name    TEXT NOT NULL,
    region  TEXT NOT NULL,
    base    TEXT REFERENCES standard(id),  -- odavde važi sve što ovde nije navedeno
    sources TEXT NOT NULL,
    note    TEXT NOT NULL,                 -- ograničenja i neprovereni podaci
    ord     INTEGER NOT NULL,
    builtin INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE standard_value (
    standard TEXT NOT NULL REFERENCES standard(id) ON DELETE CASCADE,
    key      TEXT NOT NULL REFERENCES parameter(key),
    value    REAL NOT NULL,
    PRIMARY KEY (standard, key)
);
-- upto NULL: bez gornje granice. value NULL: standard to ne propisuje.
CREATE TABLE standard_step (
    standard TEXT NOT NULL REFERENCES standard(id) ON DELETE CASCADE,
    key      TEXT NOT NULL REFERENCES parameter(key),
    upto     REAL,
    value    REAL
);

CREATE TABLE line_type (
    name        TEXT PRIMARY KEY,
    over_kv     REAL NOT NULL,  -- nudi se za Un > over_kv i Un <= upto_kv
    upto_kv     REAL NOT NULL,
    r_ohm_km    REAL NOT NULL,
    x_ohm_km    REAL NOT NULL,
    c_nf_km     REAL NOT NULL,
    max_i_ka    REAL NOT NULL,
    r0_ohm_km   REAL NOT NULL,
    x0_ohm_km   REAL NOT NULL,
    section_mm2 REAL NOT NULL,
    k_sc        REAL NOT NULL,
    material    TEXT NOT NULL DEFAULT '',  -- cu, al: otpor se uzima iz parametra r20_<material>
    ord         INTEGER NOT NULL DEFAULT 1000,
    builtin     INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE transformer_type (
    name             TEXT PRIMARY KEY,
    sn_mva           REAL NOT NULL,
    vn_hv_kv         REAL NOT NULL,
    vn_lv_kv         REAL NOT NULL,
    vk_percent       REAL NOT NULL,
    vkr_percent      REAL NOT NULL,
    pfe_kw           REAL NOT NULL,
    i0_percent       REAL NOT NULL,
    tap_step_percent REAL NOT NULL,
    vector_group     TEXT NOT NULL REFERENCES vector_group(name),
    ord              INTEGER NOT NULL DEFAULT 1000,
    builtin          INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE vector_group (
    name TEXT PRIMARY KEY,
    z0z1 REAL NOT NULL          -- uobičajeno, kad nema podatka proizvođača
);

CREATE TABLE device (
    id                 TEXT PRIMARY KEY,
    name               TEXT NOT NULL,
    label              TEXT NOT NULL,  -- {in} se menja nazivnom strujom
    class              TEXT NOT NULL CHECK (class IN ('breaker', 'fuse')),
    purpose            TEXT NOT NULL DEFAULT 'general'
        CHECK (purpose IN ('motor', 'distribution', 'general')),
    current_tolerance  REAL NOT NULL,  -- osigurač: odstupanje krive po struji
    magnetic_tolerance REAL NOT NULL,  -- prekidač: odstupanje praga Ii
    conventional_ratio REAL NOT NULL,  -- I2/In
    source             TEXT NOT NULL,
    ord                INTEGER NOT NULL DEFAULT 1000,
    builtin            INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE device_rating (
    device      TEXT NOT NULL REFERENCES device(id) ON DELETE CASCADE,
    in_a        REAL NOT NULL,          -- zamenjuje {in}
    ir_min_a    REAL NOT NULL,
    ir_max_a    REAL NOT NULL,
    ii_a        REAL NOT NULL,
    icu_ka      REAL NOT NULL,
    melting_i2t REAL NOT NULL DEFAULT 0,  -- samo osigurači, A²s
    total_i2t   REAL NOT NULL DEFAULT 0,
    PRIMARY KEY (device, in_a)
);
-- Tačke krivih, interpolacija je log-log. Važe za in_min <= Ir <= in_max.
--   thermal_min, thermal_max: x = I/Ir, y = t [s]
--   fast_min, fast_max:       x = I/Ii, y = t [s]
--   melting:                  x = I [A], y = t [s]
--   energy:                   x = Ik [kA], y = I²t [A²s]
CREATE TABLE device_curve (
    device TEXT NOT NULL REFERENCES device(id) ON DELETE CASCADE,
    curve  TEXT NOT NULL CHECK (curve IN
        ('thermal_min', 'thermal_max', 'fast_min', 'fast_max', 'melting', 'energy')),
    in_min REAL NOT NULL,
    in_max REAL NOT NULL,
    ord    INTEGER NOT NULL,
    x      REAL NOT NULL,
    y      REAL NOT NULL,
    PRIMARY KEY (device, curve, in_min, ord)
);

-- Početne vrednosti novog elementa. Važi poslednji red čije granice napon
-- dostiže; hv_from_kv se odnosi na primar transformatora.
CREATE TABLE template (
    kind       TEXT NOT NULL,
    from_kv    REAL NOT NULL,
    hv_from_kv REAL NOT NULL,
    data       TEXT NOT NULL,
    PRIMARY KEY (kind, from_kv, hv_from_kv)
);

CREATE TABLE example (
    title    TEXT PRIMARY KEY,
    standard TEXT NOT NULL REFERENCES standard(id),
    data     TEXT NOT NULL,
    ord      INTEGER NOT NULL,
    builtin  INTEGER NOT NULL DEFAULT 0
);
