<!--
  title: Ref — Ephemeriden-Quellen-Index (8 Ziele, gemessen 2026-10-12)
  class: ref
  date: 2026-10-12
  sha256: 4cd7617be4ff50f8476ad240ad4c234bcc850c625a59a87b98bbe7efba6fbd87
  status: live
  see-also: docs/reference/ref-mariner-faden-index.md survey-ephemeriden
-->
# Ref — Ephemeriden-Quellen-Index (8 Ziele, gemessen 2026-10-12)

Eine gemeldete Quellenliste wurde **gemessen**, nicht übernommen: jeder Eintrag trägt seine
Messung (HTTP-Status, Lizenz-String, Datei/Größe, ID-Auflösung). Zur lokalen Bestandsaufnahme
(wo dieselbe Recherche schon im Baum liegt) siehe den Mariner-Faden-Index.

## LLR / APOLLO — direkt downloadbar
- **Zenodo `7818557`** „APOLLO normal point data: 2006 through 2020" — **cc-by-4.0** (Zenodo `license.id`; DataCite „Creative Commons Attribution 4.0 International"). Dateien: `APOLLO_2006_2020.crd` 7 445 279 B · `APOLLO_2006_2020.np` 343 680 B (**4296 Zeilen**). Direkte URLs `https://zenodo.org/api/records/7818557/files/<name>/content`.

## Asteroiden-Massen / BC430 — direkt downloadbar
- **Zenodo `3558850`** „BC430 Asteroid Ephemerides" — **cc-by-4.0**; `BC430.tar.gz` 59 541 013 B; 300 Asteroiden, 1800–2200, mit Massen (Baer & Chesley).

## Pioneer 10 / 11 Doppler — direkt downloadbar
- **Zenodo `13309156`** (Pioneer **10**, `SC_23.asc` 678 784 528 B) und **`13309040`** (Pioneer **11**, `SC_24.asc` 721 591 221 B) — **cc-by-4.0**; aus dem NAVIO-Format, ASCII.

## Venus-Radar — Zenodo + PDS
- **Zenodo `18176179`** „Venus Geospatial Raster Datasets" — **cc-by-4.0**; u. a. `Venus_RadarBasemap_2025_Global_75m_v1.tif` 80 909 342 816 B · `Processed.zip` 409 371 501 B.
- **PDS Geosciences „Venus Radar Data"** (Arecibo 12,6 cm, 1988–2020) — `https://pds-geosciences.wustl.edu/missions/venus_radar/index.htm`.
  **Nutzung:** PDS verlangt **Zitation** — „Please cite: Bruce A. Campbell and Donald B. Campbell 2022 Planet. Sci. J. 3 55, doi:10.3847/PSJ/ac4f43."; PDS-weit „no cost … All PDS archived data may be exported … under … TSPA". **Keine** explizite Lizenz-/Redistributionsklausel.

## Pioneer Venus Orbiter — PDS-PPI
- PDS3-Volume **`PVO-V-ORSE-1-ODR-OPENLOOP--V1.0`** (Open-Loop-Okkultation, Seasons 1–15) — `https://pds-ppi.igpp.ucla.edu/data/PVO-V-ORSE-1-ODR-OPENLOOP--V1.0/`; NSSDCA `PSPA-00410`.
  **Nutzung:** AAREADME = nur Haftungsausschluss + Errata; keine Lizenz-/PD-Aussage.

## VLBI — JPL erreichbar / CDDIS account-gated
- **JPL** `https://ssd.jpl.nasa.gov/planets/obs_data.html` — erreichbar; „Spacecraft VLBI"-Sektion (Magellan, Venus Express, Phobos, MGS, Odyssey, MRO, Galileo). **Keine** Nutzungs-/Lizenz-/PD-Aussage auf der Seite; die verlinkte JPL-„Image Policy" betrifft nur Bilder/Video. Datenlizenz: **unbestimmt**.
- **CDDIS** `https://cddis.nasa.gov/archive/vlbi` — 302 auf **Earthdata-Login**; Inhalt nicht anonym lesbar.

## Mariner 5 / 9 — nur auf Anfrage (IDs korrigiert)
- **Mariner 5:** NSSDCA **`PSCM-00001`** „Doppler Radio Tracking Data" — nur auf Anfrage. Analyse-Paper: NTRS `19760022055` (NASA-CR-148482).
- **Mariner 9:** `71-051A-00E` ist **kein** gültiger NSSDCA-Dataset (NSSDCA absent); gültig: **`PSPG-00238`** (Primary Mission Doppler) und **`PSPG-00313`** (Complete Mission Doppler+Range), beide nur auf Anfrage.

## NTRS `19900020832` — ein Findmittel, kein Dataset
- „Data catalog series … Volume 1B: Descriptions of data sets from planetary and heliocentric spacecraft and investigations" (1987) — NTRS-**Citation**; NSSDCA trägt keine Collection `19900020832`.

## Nutzungsbedingungen — Fazit (gemessen 2026-10-12)
- **NASA-Policy allgemein** (`https://www.nasa.gov/nasa-brand-center/images-and-media/`): NASA-Inhalte sind „generally not subject to copyright in the United States"; faktengebrauch ohne Erlaubnis, **Quelle nennen**; Insignia/Logotyp **nicht** PD.
- **PDS** (Venus-Radar + PVO-ORO): keine explizite Datenlizenz; PDS-weit kostenlos + **TSPA**; **Zitation erbeten**, keine Haftung.
- **JPL SSD**: keine Aussage auf der Seite → Lizenz unbestimmt, **nicht** als „public domain" ausgeben.
- **Zenodo-Häuser:** `cc-by-4.0`, Attribution.
- Die Datensätze selbst bleiben beim Anbieter (nur verlinken).

## Registerstand `phi/ephemerides.φ` nach dem Rückzug der gefitteten Blöcke (2026-12-25)

Am 2026-12-25 (Commit `f4c560a16`) wurden **122 gefittete Blöcke** aus dem
Register zurückgezogen: `ephemeris_binary` 78, `ephemeris_inpop` 11,
`ephemeris` 11, `ephemeris_epm` 10, `ephemeris_de440` 4,
`ephemeris_de442` 3, `ephemeris_petrel19` 3, `ephemeris_noe4` 2. Darunter
waren die elf `de441-light`-Blöcke mit `coverage -3100015.5..8000016.5`
(ca. 13.200 v. Chr.–17.191 n. Chr.), die beiden NOE4-Blöcke und die
eigenständigen DE440-/DE442-Blöcke.

Im Register verbleiben **50 `ephemeris_slice`-Blöcke** aus den fünf
Single-Kernel-Familien (DE440s, DE442s, INPOP19a, EPM2021, Petrel19), ergänzt
um **zehn `de441`-Blöcke**, die aus den beiden NAIF-Rohkerneln
`de441_part-1.bsp` und `de441_part-2.bsp` (SHA-256 `13757827…` / `3abb17da…`)
mit `de441-raw-slice.yml` geschnitten wurden (Lauf `51765048157`, 2026-12-25).
Die registrierte Gesamtdeckung ist damit:

| Generation | Coverage (JD) | ca. Kalender |
|---|---|---|
| DE441 | `-3100015.5..8000016.5` | 13200 v. Chr..17191 n. Chr. |
| DE440s / DE442s | `2396752.5..2506352.5` | 1849-12-26..2150-01-22 |
| INPOP19a | `2414105.0..2488985.0` | 1897-06-29..2102-07-05 |
| EPM2021 | `2374000.5..2530000.5` | 1787-09-10..2214-10-22 |
| Petrel19 | `2378416.5..2490384.5` | 1799-10-13..2106-05-05 |

**Folge.** Die langfristige Deckung vor 1787 und nach 2214 ist über die zehn
exakten DE441-Roh-Slices wieder registriert; der gemeinsame Ephemeriden-Adapter
rechnet aus den exakten Roh-SPK-/EPHS-Kopien der genannten Generationen. Eine
Anfrage außerhalb dieser Coverage bleibt `pending`/`no_coverage` und wird nicht
durch einen Fit ersetzt. Die DE441-Slices sind groß (Erde/Mond je ~1,14 GB,
zusammen ~3,3 GB); sie liegen als Release-Assets im Tag `ssd.jpl.nasa.gov-de`.
