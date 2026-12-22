# Changelog

Format follows Keep a Changelog 1.1, versions follow SemVer 2.0.0.

## [Unreleased]

### Added

- `archive_search --fetch <url>`: generischer URL-Reader mit Kette
  Jina -> Firecrawl -> Exa Contents -> Tavily Extract -> Linkup Fetch ->
  Cloudflare Browser Rendering -> direkter/proton-Proxy-Raw-Fallback; gibt
  einheitlich Text/Markdown aus, binäre Antworten lassen sich mit
  `--out <datei>` speichern, und alle Aufrufe nutzen die direkte ->
  Proton-SOCKS-Leiter (bzw. `--proxy`).
- `omegaflow-membrane` — the field as its own package: the omega loop, the two
  GPU workers, the radiators and their two probes. The core depends on no tool;
  `wgpu` lives there and nowhere else.
- `ci_matrix_scan` — every workspace member needs a `nextest` step, no `--bin`
  filter.
- `test_shape_scan` — no `allow`s, no tests that only check existence.

### Removed

- `archive_search`-Arme ohne funktionierende Quelle oder gültigen Zugang:
  `--awmf`, `--gosat`, `--nssdc-auth`, `--ngmdb`, `--perplexity`,
  `--googlecse`. Stattdessen stehen `--gemini`, `--youmcp`, `--examcp`,
  `--firecrawl` und die übrigen funktionierenden Fallbacks bereit.

### Changed

- `archive_search` Optimierungen: `--vizier` nutzt zuerst den schnellen
  CfA-ASU-Spiegel (TAP nur noch Fallback), `--examcp` fällt bei Exa-MCP-Fehler
  auf You.com MCP zurück, `--zenodo` lädt nur die für `--max` nötigen Seiten
  statt zehn, und `--nssdc` fällt bei keinen Treffern auf das öffentliche
  NASA-NSSDCA-Katalog zurück.
- `archive_search --gemini` nutzt `GEMINI_API_KEY` (Modell
  `gemini-flash-lite-latest`): zuerst natives Google-Search-Grounding, bei
  nicht verfügbarer Grounding-Quote Synthese über You.com-MCP/4get-Webresultate
  mit Quellenangaben. `--gemini` ist außerdem dritter Fallback für
  `--perplexity`/`--googlecse` nach Exa-/You.com-MCP.
- `archive_search` fällt bei `--perplexity` und `--googlecse` nach
  400/401/402/403/429/432 automatisch auf Exa-MCP (`mcp.exa.ai`) bzw.
  You.com-MCP (`api.you.com/mcp/free`) zurück, erst danach auf 4get.
  `--ngmdb` prüft ngmdb- und energy.usgs.gov-Endpunkte mit klarer
  Token-/Service-Meldung; `--vizier` fällt bei TAP-Ausfall auf den
  CfA-ASU-Spiegel zurück; `--ned` nutzt die neue NED-API
  (`ConeSearchByTarget`/VOTable) mit TAP-Fallback; `--wayback-timemap`
  nutzt zuerst begrenztes CDX-JSON; `--cod` nutzt den Spiegel
  `qiserver.ugr.es` vor crystallography.net.
- `archive_search` search arms wurden gegen ihre aktuellen 2026er Endpunkte und
  Alternativen live geprüft und repariert: `--marginalia` nutzt die API2
  (`api2.marginalia-search.com`, Key `public`/`MARGINALIA_API_KEY`) mit
  old-search-Fallback; `--firecrawl` läuft auf `/v2/search` auch keyless (Key
  optional, Fallback bei abgelehntem Key); `--searxng` entdeckt gesunde
  Instanzen aus `searx.space`; `--overpass` sendet den seit April 2026
  geforderten eigenen User-Agent und fällt auf gesunde Instanzen zurück;
  `--fink` routet Objekt/Klasse/Cone auf `objects`/`latests`/`conesearch`;
  `--awmf` nutzt die neue Register-API mit Anubis-Challenge; `--simbad` fällt
  bei degradiertem TAP auf CDS Sesame zurück; `--mendeley` fällt bei 5xx auf
  DataCite-Prefix `10.17632` zurück; `--materialsproject` nutzt ohne/refused
  Key OPTIMADE; `--sourcegraph` liest auch Repo-Treffer; `--nssdc` meldet
  leere Treffer als absent statt Parserfehler; `--fdsn` versteht
  `NETWORK STATION`; `--ngmdb` benennt den eingestellten ArcGIS-Dienst klar.
- `archive_search` lädt Schlüssel jetzt auch ohne `phi/sources.φ` aus
  `OMEGAFLOW_SECRETS_FILE`/`OMEGAFLOW_REPO`; `--perplexity`, `--lasair`,
  `--gosat` und `--googlecse` meldeten vorhandene Keys sonst fälschlich als
  absent. `--gosat` benennt eine Wartungsseite des Portals klar.
- `archive_search --openfda` liest jetzt Drug-Labels, FAERS-Adverse-Events und
  Drugs@FDA (`field=generic|brand`, `endpoint=label|event|drug|all`);
  `--openalex` wiederholt 401/5xx-Seiten, statt die Ergebnisliste abzuschneiden,
  und 401 gilt im Exit-Ladder als blockiert. Die Biomedizin-Arme
  (`--pubmed`, `--europepmc`, `--openalex`, `--cochrane`, `--clinicaltrials`,
  `--openfda`) stehen wieder in `--help-all`.

- The CI matrix tests `measure`, `science`, `service`, `app` and `harvest`
  completely; before, 320 probes and most harvest binaries never ran.
- The clippy job lints with `cache-targets: false`; a cache hit used to report
  green without compiling.
- `eeglab::eeg_from_bin` refuses f64 samples instead of narrowing them to f32
  without a word, as `brainvision` does.

### Fixed

- `decode_etopo1` no longer reads the body radius from the CDN; it is a
  parameter. The decoder depended on a private credential.
