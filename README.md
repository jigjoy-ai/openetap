# OpenETAP

Desktop aplikacija otvorenog koda za studente energetike: nacrtaš jednopolnu
šemu, a tokovi snaga i kratak spoj se računaju dok crtaš. Uz svaki rezultat
stoji i postupak: bazne veličine, parametri grana, matrica admitansi, jakobijan
i iteracije.

Sve je u Rustu. Interfejs je [GPUI](https://github.com/zed-industries/gpui)
(okvir na kom radi editor Zed) sa komponentama iz
[GPUI Kit-a](https://github.com/longbridge/gpui-kit).

> Alat je za učenje. Nije proveren za izradu projektne dokumentacije.

## Preuzimanje

| Sistem | Fajl |
| --- | --- |
| Windows 10/11 (x64) | [OpenETAP-windows-x86_64.zip](https://github.com/jigjoy-ai/openetap/releases/latest/download/OpenETAP-windows-x86_64.zip) |
| macOS 11+ (Apple Silicon i Intel) | [OpenETAP-macos.zip](https://github.com/jigjoy-ai/openetap/releases/latest/download/OpenETAP-macos.zip) |
| Linux (x86_64, glibc 2.35+, Vulkan) | [OpenETAP-linux-x86_64.tar.gz](https://github.com/jigjoy-ai/openetap/releases/latest/download/OpenETAP-linux-x86_64.tar.gz) |

Paketi nisu potpisani sertifikatom proizvođača, pa se sistem buni pri prvom pokretanju:

- **Windows:** „More info“, pa „Run anyway“.
- **macOS:** pokušaj da otvoriš program, pa System Settings → Privacy &
  Security → „Open Anyway“.
- **Linux:** raspakuj, pa `./OpenETAP/openetap`.

## Pokretanje iz koda

Potreban je [rustup](https://rustup.rs); pravu verziju Rusta sam preuzima iz
`rust-toolchain.toml`. Na macOS-u trebaju i Xcode alati.

```sh
cargo run --release -p openetap
```

Razvija se na macOS-u. Paketi za sva tri sistema se prave na GitHub-u, gde se
svaki i probno pokrene.

## Šta ume

- **Elementi:** sabirnica, kruta mreža, sinhroni generator, potrošač,
  asinhroni motor,
  kondenzator, vod, dvonamotajni transformator sa regulatorom
- **Tokovi snaga:** Njutn-Rafson u polarnim koordinatama
- **Kratak spoj:** tropolni, dvopolni i jednopolni, IEC 60909-0, maksimalna i
  minimalna struja (Ik3″, Ik2″, Ik1″, ip, Sk″), sa spregom trafoa i uzemljenjem
- **Metoda impedansi:** R i X svake komponente od izvora do mesta kvara, svedeni
  na napon kvara i sabrani
- **Kablovi:** izbor tipa ili materijala i preseka; podužni otpor je iz tabele
  izabranog standarda (IEC 60228), sveden na radnu temperaturu
- **Potrošač** se zadaje strujom i cos φ ili snagama P i Q
- **Unos sa jedinicama:** naponi su u voltima, a polje prima i „10 kV“
- **Provera kablova:** trajna struja, pad napona, zagrevanje pri kratkom spoju,
  prekidna moć i automatsko isključenje
- **Prekidači (Eaton):** motorne zaštitne sklopke PKZM0 (0,1–32 A), PKZM4
  (10–65 A) i NZM-M (32–200 A) biraju se na motoru, a prekidači NZM-A
  (15–500 A) kao glavni prekidač ormara na niskonaponskoj sabirnici ili na
  početku kabla. Na motoru i sabirnici se nude samo oni koji odgovaraju struji
  i kratkom spoju, a na kablu oni koji odgovaraju njegovoj struji. Proveravaju
  se podešenje, prekidna i uklopna moć, zalet i selektivnost
- **Zaštita:** krive vreme-struja NH osigurača gG, Eaton NZM i PKZM i
  automatskih osigurača B, C i D, sa proverom selektivnosti
- **Pokretanje motora:** direktno i zvezda-trougao, pad napona, polazni moment
  i da li zaštita izdrži zalet
- **Kompenzacija:** potrebna snaga kondenzatora, struja i gubici posle nje,
  harmonici, prigušnica i rezonansa
- **Izbor standarda:** SRPS (podrazumevan), IEC, DIN VDE, NF, CEI, REBT, BS,
  AS/NZS, IS, GB, NBR, NEC i CSA; vrednosti mogu da se menjaju i čuvaju kao svoj
  standard
- **Baza** sa tipskim vodovima, transformatorima, uređajima i primerima, koju
  možeš da dopunjavaš
- **Izveštaj** u HTML-u, spreman za štampu ili PDF iz pregledača

| Radnja | Prečica (na macOS-u ⌘ umesto Ctrl) |
| --- | --- |
| Tokovi snaga / kratak spoj / provera kablova / pokretanje motora | F5 / F6 / F7 / F8 |
| Poništi / ponovi | Ctrl+Z / Ctrl+Shift+Z |
| Sačuvaj / otvori / izveštaj | Ctrl+S / Ctrl+O / Ctrl+E |
| Cela mreža na ekranu | Ctrl+0 |
| Zadrži alatku posle postavljanja | Shift+klik |
| Obriši / odustani | Backspace / Esc |

## Standardi i baza

Standard se bira u panelu desno kad nije izabran nijedan element. Od njega
zavise nazivni naponi, učestanost, faktori c i K_T, dozvoljeni pad napona, vreme
isključenja, odnos Icm/Icu, granice za polazak motora i pragovi upozorenja.
Uz svaki standard pišu izvori i šta od vrednosti **nije provereno** u samom
tekstu standarda; standardi se uglavnom plaćaju, pa ih za stvaran projekat
uporedi sa svojim primerkom.

Izabrani standard se čuva u fajlu mreže zajedno sa vrednostima, pa ista mreža
svuda daje isti rezultat.

Svi podaci su u SQLite bazi, koja se pravi pri prvom pokretanju:

| Sistem | Fajl |
| --- | --- |
| macOS | `~/Library/Application Support/OpenETAP/openetap.db` |
| Linux | `~/.local/share/openetap/openetap.db` |
| Windows | `%APPDATA%\OpenETAP\openetap.db` |

Drugi fajl se zadaje promenljivom `OPENETAP_DB`. Tabele su opisane u
`crates/core/data/schema.sql`. Novi red se vidi posle „Učitaj bazu ponovo“, npr.:

```sql
INSERT INTO standard (id, name, region, base, sources, note, ord)
    VALUES ('firma', 'Interni standard', 'Srbija', 'srps', '', '', 50);
INSERT INTO standard_value VALUES ('firma', 'drop_own', 4);  -- ostalo važi iz SRPS-a
```

Nova verzija programa zamenjuje ugrađene redove (`builtin = 1`), a tvoje ne
dira. Zato ugrađeni red nemoj da menjaš, nego dodaj svoj.

U kodu su ostale samo formule i njihovi koeficijenti, npr. κ = 1,02 + 0,98·e^(−3R/X).

## Šta još ne ume

- Standard menja vrednosti, a ne postupak. Kratak spoj je uvek po IEC 60909, pa
  NEC / ANSI nije proračun po ANSI/IEEE C37.
- Otpori žila su za preseke u mm²; američki AWG preseci nisu u bazi. Otpor je
  za jednosmernu struju, bez skin-efekta, koji je bitan tek kod velikih preseka.
- Tokovi snaga računaju sa otporom na 20 °C, a provera kablova sa radnom temperaturom.
- Reaktanse vodova u katalogu važe za 50 Hz i ne preračunavaju se na 60 Hz.
- Vreme isključenja se za svaki NN vod poredi sa granicom za krajnja strujna
  kola; duže vreme za razvodna kola (5 s) se ne primenjuje.
- Pad napona se poredi sa granicom za ostale potrošače, a ne za osvetljenje.

- Generatorima se ne ograničava reaktivna snaga.
- Nema dvopolnog kvara sa zemljospojem.
- U izolovanoj mreži se ne računa kapacitivna struja zemljospoja (piše 0).
- Nulte impedanse vodova iz kataloga su orijentacione; upiši podatke proizvođača.
- Fazni pomeraj sprege transformatora se ne prikazuje u uglovima.
- Doprinos motora struji kratkog spoja se ne računa.
- Krive uređaja su očitane iz kataloga proizvođača (izvori su u
  tabeli `device`). Selektivnost se izvodi iz krivih, a ne iz
  proizvođačkih tabela, pa za dva prekidača ume da bude stroža od njih.
- Eaton podaci su očitani iz javnih kataloga i uputstava (izvor je uz svaki
  uređaj u bazi). PKZM krive su usklađene sa štampanim vremenima na 3·Ir i
  7,2·Ir i važe za opterećene sve tri faze. NZM sa elektronskim okidačem i
  prekidači preko 500 A nisu uneti.
- Harmonici se zadaju na sabirnici; prostiranje kroz mrežu se ne računa.
- Nema tronamotajnih transformatora.

## Tačnost

Rezultati se u testovima porede sa [pandapowerom](https://www.pandapower.org)
na ugrađenim primerima, a tokovi snaga i na mrežama IEEE 9 i IEEE 14. Mreža `uzemljenje`
proverava jednopolni kvar za sprege Dyn, Yyn, YNyn i YNd; Yzn nema nezavisnu
proveru. Dozvoljeno odstupanje je 10⁻⁶. Primeri sa motorima i kompenzacijom se porede i sa ručnim
računom iz predavanja (`tests/predavanja.rs`). Python treba samo za pravljenje novih referenci:

```sh
python3 -m venv .venv && .venv/bin/pip install -r tools/validation/requirements.txt
cargo run -p openetap-core --example export_examples -- crates/core/tests/data
.venv/bin/python tools/validation/generate.py crates/core/tests/data
```

## Kod

```
crates/core   model, proračuni, katalog, postupak; bez UI-ja
  data/         šema i početni sadržaj baze
crates/app    GPUI aplikacija
  geometry.rs   trase i pogađanje mišem, bez GPUI tipova
  paint.rs      crtanje šeme
  workspace.rs  stanje i sve izmene
  view.rs       izgled prozora
```

```sh
cargo test            # sve
cargo test -p openetap-core   # samo proračuni, bez GPUI-ja
```

Aplikacija može da se vozi iz skripte, sa slikama ekrana
([komande](https://gpui-kit.com/docs/driver.md)):

```sh
printf 'click label:"Kratak spoj"\nscreenshot /tmp/ks.png\n' |
  GPUI_KIT_DRIVER=stdin cargo run -p openetap --features driver
```

## Licenca

Apache 2.0. Podaci u katalogu potiču iz standardnih tipova pandapowera
(BSD-3-Clause, © University of Kassel i Fraunhofer IEE).

Projekat nije povezan sa kompanijom ETAP / Operation Technology, Inc.
