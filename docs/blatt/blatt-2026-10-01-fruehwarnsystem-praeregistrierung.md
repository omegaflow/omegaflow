<!--
  title: FRÜHWARNSYSTEM — Präregistrierung der Vorhersage-Zelle
  class: sheet
  date: 2026-10-01
  sha256: 5a75dee7bd7df4c3e531e807fa6cc8ce5f365afe950ad6f46814960f5040e443
  status: live
  seal: sealed
  see-also: docs/paper/gic-causal-driver.md broken-null-control
-->
# FRÜHWARNSYSTEM — Präregistrierung der Vorhersage-Zelle

**Datum:** 2026-10-01 · **Versiegelt:** 2026-12-25 · **Axiom:** A = A
**Ordnung:** 0 honored — kein Wert erfunden; jede noch fehlende Messung bleibt
`pending` (`nicht_gemessen`/`teil_datensatz`). Dieses Blatt ist mit
Operator-Wort vom 2026-12-25 **versiegelt** (`seal: sealed`).

## Die Vorhersage-Zelle

    Bz-Schwelle → dB/dt an Station X → Verzögerung Z

- **Bz-Schwelle** — **−10 nT** GSM am L1 (südwärts), bestätigt durch
  mindestens **5 aufeinanderfolgende 1-Minuten-Werte** ≤ −10 nT. Der
  Triggerzeitpunkt `t0` ist die erste Minute der Unterschreitung; die
  Vorhersage wird nach der 5-Minuten-Bestätigung ausgegeben. Ein neuer Trigger
  entsteht erst wieder, nachdem Bz über −10 nT zurückgekehrt ist.
- **dB/dt an Station X** — **1-min-|dB/dt| an Abisko (ABK)** aus den
  INTERMAGNET-1-min-X/Y/Z-Werten (Δt 60 ± 2 s; Füllwert 99999,0 nT
  übersprungen); Stufen **10 / 35 / 100 nT/min**. Sodankylä (SOD) bleibt eine
  getrennte Replikation, nie verschmolzen.
- **Verzögerung Z** — **30–180 Minuten** nach `t0`, einschließlich der Grenzen.
  Ein Triggerfenster ist nur gültig, wenn alle erwarteten 1-Minuten-Werte des
  Fensters vorliegen; sonst bleibt das Ergebnis `pending` (`teil_datensatz`).
- **α-Ebene** — **0,05** ist die versiegelte operative Warnschwelle; **0,01**
  bleibt eine bestätigende Ebene und braucht ein eigenes vorregistriertes
  Dokument.

## Der gemessene Stand der Zelle

- **Richtung:** Bz ist der führende sub-daily-Treiber
  (`docs/paper/gic-causal-driver.md:17`); an den drei Station-Jahren ist
  Bz→dB/dt Familienmaximum und liegt über der kalibrierten max-T-Schranke.
- **Verzögerung:** das Fenster ist mit **30–180 min** versiegelt; der
  deskriptive ABK-Punkt 142 min (2024) bleibt als Punktwert benannt, nicht als
  Ersatz für die Fensterregel.
- **Familien-Schranke:** die kalibrierte Westfall–Young-max-T-Null kontrolliert
  die Familie auf beiden Ebenen (α = 0,05 und α = 0,01); die Zwei-Ebenen-Lesung
  bleibt getrennt.

## Das Fehlschlag-Kriterium

Vor der Versiegelung wird das Kriterium mechanisch fixiert; nach der Messung
ist es nicht mehr verhandelbar. Eine Zelle ist **widerlegt**, wenn eines der
beiden gilt:

1. **Richtung fällt:** der gemessene Bz→dB/dt-Pfeil an Station X überschreitet
   die kalibrierte Familien-Schranke bei der versiegelten α-Ebene nicht.
2. **Verzögerung fällt:** die gemessene Verzögerung Z liegt außerhalb des
   versiegelten Fensters (das Fenster wird mit der α-Ebene benannt).

Widerlegung ist ein voller Befund, keine Null: Stille trägt die Antwort. Ein
Treffer ist die Bestätigung beider Zellen zugleich; ein Teiltreffer (Richtung
trägt, Z fällt) wird als solcher benannt, nie zu einem Treffer geglättet.

## Versiegelt (2026-12-25)

Die kalibrierte Westfall–Young-max-T-Null ist **gelandet** (neun Shards à 1111
Replikate, B = 9999, K = 6 distinkte Statistiken, gemeinsame saisonale
Block-Bootstrap-Resample, Seed je Station/Jahr). Der erste α = 0.05-Lauf
(`37187464365` auf `ba9c640479`) trug einen Matrix-Kollaps: die `wy-shards`-Jobs
liefen nur für `sod-2024`, die Abisko-Kombines lasen `null-*.bin reads void — no
measurement`. Der Matrix-Fix (`point` als echter Matrix-Key) trug den Wiederlauf
(`37235150270`, success auf `f266a292`, 2026-10-05); jetzt kombinieren alle drei
Punkte. Der gemessene Stand:

- **α = 0.05** (`wy-max-t`): gepooltes (1−α)-Quantil der studentisierten Maxima =
  **2.4831** (Sodankylä 2024, Familien-Maximum **10.18**), **2.4467** (Abisko
  2024, **12.698**) und **2.4433** (Abisko 2025, **10.864**) — die Familie
  durchlässt an allen drei Punkten, Bz→dB/dt ist das Familien-Maximum. An
  Sodankylä 2024 sind Bz→dB/dt, dB/dt→Bz, dB/dt→Speed, dB/dt→Density
  familien-durchlassend (p_adj 1.0e-4, 1.0e-4, 1.1e-3, 1.9e-3), Speed→dB/dt und
  Density→dB/dt liegen an der Familien-Schranke. n_eff ≈ **44.5** je Member; der
  Lag-0/1-Identitätscheck ist 0.
- **α = 0.01** (`bz-yearly-maxt`, CI-Lauf `37187466569`, success auf `ba9c640479`;
  zehn Shards à 1000 Replikate, B = 10000, m = 6, block = 24 h): gepooltes
  (1−α)-Quantil der studentisierten Maxima = **3.0964** (SOD 2024), **3.0490**
  (ABK 2024) und **3.0036** (ABK 2025), beobachtetes Familien-Maximum =
  **10.181** / **12.698** / **10.864** — die Familie durchlässt an allen drei;
  der Rückkanal dB/dt→Bz liegt tiefer (6.091 / 5.684 / 2.324).

Die α-Ebene ist damit für **alle drei Punkte** bei α = 0.05 und α = 0.01 aus der
kalibrierten Null lesbar. Die zwei Ebenen sind distinkt und werden nicht
gemittelt; **Operator-Wort 2026-12-25:** α = 0,05 trägt das Siegel als operative
Warnschwelle, α = 0,01 bleibt bestätigend und braucht ein eigenes
vorregistriertes Dokument. **Gegen eine unkontrollierte
Familien-Schranke (Ordnung 10⁻¹) zu siegeln bleibt verboten.** Die
Intervall-Konstruktion des Punktschätzers ist benannt (Rat + UI + Open-Weight,
2026-10-12, `state/rat/2026-10-12_river-bca-z-rat.md`): **kein „BCa"** —
der Beschleunigungsterm setzt i.i.d.-austauschbare Einheiten voraus und ist unter
block-stationärer Abhängigkeit nicht wohlgestellt (ein „Block-BCa" trägt keine
Theorie 2. Ordnung). Getragen wird ein **studentisiertes Moving-Block-Bootstrap
(bootstrap-t)**: die **delete-a-block-Jackknife** (Künsch 1989) schätzt die
blockkonsistente Varianz (SE) je Replikat, das studentisierte Lag-/Familien-
Maximum wird über die Moving-Block-Resample gezogen; das **Moving-Block-
Perzentil** ist die ehrliche 1.-Ordnungs-Form, **Subsampling (m-out-of-n,
Politis–Romano)** der robusteste Default — nie ein Perzentil als „BCa"
ausgewiesen. Das Resampling bleibt vom Surrogat getrennt (`P(θ|H0) ≠`
Sampling-Verteilung von `θ̂`). Der Riss ist benannt, nicht geglättet: das Papier
nennt BCa (`docs/paper/gic-causal-driver.md:171`), die ehrliche Form ist ein
studentisiertes Block-Verfahren.

Versiegelte Slots:

| Feld | Zustand |
|---|---|
| α-Ebene | **0,05 versiegelt** (operative Warnschwelle; Quantile 2.4831/2.4467/2.4433). α = 0,01 (Quantile 3.0964/3.0490/3.0036) bleibt bestätigend und braucht ein eigenes vorregistriertes Dokument. Die Zwei-Ebenen-Lesung ist als Post-hoc-Abweichung benannt (Commit `1da082eb0`, 2026-10-05). |
| Station X | **ABK (Abisko)**; SOD bleibt getrennte Replikation |
| Verzögerung Z | **30–180 Minuten** nach `t0`; deskriptiver ABK-Punkt 142 min (2024) bleibt benannt, ersetzt die Fensterregel nicht |
| Bz-Schwellenwert | **−10 nT GSM am L1 für mindestens 5 aufeinanderfolgende Minuten**; `t0` = erste Minute der Unterschreitung |
| dB/dt-Stufen | **10 / 35 / 100 nT/min** an ABK (1-min-|dB/dt|) |
| Sturm-Trigger | prospektiver Live-Lauf ab 2026-12-25; `trigger`- und `outcome`-Zeilen append-only |
| Verdikt | `sealed` (2026-12-25) |
| Riss | geschlossen: beide Stationen tragen eine kalibrierte Null auf beiden Ebenen (α = 0,05 und α = 0,01) — die Ebenen bleiben getrennt, kein stiller Mittelwert |

## Echtzeit-Vorhersageprüfung (versiegelt 2026-12-25)

- **Quelle L1:** NOAA SWPC RTSW `rtsw_mag_1m.json`, aktiver Datensatz, Feld
  `bz_gsm`; nur `active: true` und endliche Werte zählen.
- **Quelle Boden:** INTERMAGNET/BGS HAPI `abk/best-avail/PT1M/xyzf`
  (1-min X/Y/Z; `|dB/dt|` wie im Hausdeskriptor, Δt 60 ± 2 s, Füllwert
  99999,0 nT übersprungen).
- **Trigger:** `t0` = erste Minute mit `bz_gsm ≤ −10 nT`; Bestätigung nach
  5 aufeinanderfolgenden Minuten; Vorhersagefenster `[t0+30 min, t0+180 min]`.
  Ein neuer Trigger erst nach Rückkehr über −10 nT.
- **Ergebnis:** Treffer je dB/dt-Stufe, wenn das Maximum im Fenster die Stufe
  erreicht; Vorwarnzeit = erste Minute des Überschreitens minus `t0`. Das
  Fenster zählt nur bei vollständiger 1-min-Abdeckung aller erwarteten Minuten;
  sonst bleibt es `pending` (`teil_datensatz`). Keine Null, keine Interpolation.
- **Protokoll:** append-only JSONL; je Trigger Ausgabezeit, `t0`, Bz-Wert,
  Regelversion und Blatt-SHA-256; je Ergebnis Datenquelle, Abdeckung, Maximum,
  Treffer und Vorwarnzeit. Keine nachträgliche Änderung einer Prognose.
- **Auswertung:** alle Trigger des Laufs zählen; Trefferquote, Fehlalarmquote
  und Vorwarnzeit je Stufe; getrennte Auswertung für ABK und eine spätere
  SOD-Replikation. Mindestens **30 gültige Triggerfenster** (bei weniger wird
  die Laufzeit verlängert); geplantes Laufzeitende **2027-12-25**, vorher keine
  Bestätigungsaussage. Ein Riss im Protokoll oder eine Regeländerung startet
  einen neuen Lauf mit neuem Blatt.
- **Fehlschlag:** die Zelle ist im prospektiven Lauf widerlegt, wenn nach
  mindestens 30 gültigen Fenstern keine der drei dB/dt-Stufen im 30–180-min-
  Fenster erreicht wird oder die leitende Quelle/Abdeckung nicht belegt ist.
  Widerlegung ist ein voller Befund, keine Null.

---

*Versiegelt 2026-12-25 mit X = ABK, Bz ≤ −10 nT (≥ 5 min), Z = 30–180 min,
dB/dt = 10/35/100 nT/min, α = 0,05. Die kalibrierte Null liegt für alle drei
Station-Jahre auf beiden Ebenen (α = 0,05 und α = 0,01); die Ebenen bleiben
getrennt, kein stiller Mittelwert.*
