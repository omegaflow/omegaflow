<!--
  title: archive_search — Provenienz, Pin und Ausnahme
  class: decision
  date: 2026-12-31
  status: live
  see-also: .github/workflows/tools-build.yml bin/.tools_ensure bin/archive_search
-->
# archive_search — Provenienz, Pin und Ausnahme

**Entscheidung (2026-12-31).** `archive_search` wird nicht in diesem
öffentlichen Baum gebaut. Die gepinnte Binary stammt aus dem privaten
Quell-Repo `omegaflow/archive-search` und wird über `tools-build` in das
öffentliche Release `tools-latest` gespiegelt. Diese Ausnahme ist hier mit
Pin, Prüfsumme, Risiko und Reproduktionsweg festgehalten.

## Pin

| Feld | Wert |
|---|---|
| Werkzeug | `archive_search` |
| Version / Tag | `v0.10.12` |
| Quell-Repo | `https://github.com/omegaflow/archive-search` (privat) |
| Quell-Commit | `b262c73e12d3d597cffe40f50406a998d950a74c` (Tag `v0.10.12`, 2026-12-28T05:39:17Z) |
| Quell-Workflow | `.github/workflows/release.yml` im privaten Repo: Tag-Push `v*`, `cargo build --release --locked --target <target>` |
| Asset | `archive_search-x86_64-unknown-linux-musl`, 4,134,760 Bytes |
| SHA-256 Binary | `7a813a5e4cab13980cdf053e34887ee1c3603a6b714cd29464e6cdef4826d56f` |
| Asset-Prüfdatei | `archive_search-x86_64-unknown-linux-musl.sha256`, SHA-256 `e8345bd392b68f2aee318a78b5d7123979a19938a3fbc03cba73646762f982e0` |
| Öffentliches Release | `tools-latest` in `omegaflow/omegaflow`, Asset `archive_search`, 4,134,760 Bytes, Digest `sha256:7a813a5e4cab13980cdf053e34887ee1c3603a6b714cd29464e6cdef4826d56f` |
| `tools.manifest` (öffentlich) | Zeile `archive_search 7a813a5e4cab13980cdf053e34887ee1c3603a6b714cd29464e6cdef4826d56f`, `git_sha=515831680140da192809fc95cc567e250b386018`, `signing=none`; Manifest-SHA-256 `ac366b73ad6cc7013dde3d57387fa5def91a1d0b4169bb019c2ce736a01b2f31` |

Die Werte der Zeilen „Öffentliches Release“ und „`tools.manifest`“ sind am
2026-12-31 über die GitHub-Release-API und mit `gh release download tools-latest`
gemessen.

## Kette

1. Das private Repo `omegaflow/archive-search` baut `archive_search` im
   Release-Workflow aus dem Tag `v0.10.12` für `x86_64-unknown-linux-musl`,
   `aarch64-unknown-linux-musl` und `x86_64-pc-windows-msvc`. Es lädt Binary
   und `.sha256` hoch und veröffentlicht `SHA256SUMS`.
2. `.github/workflows/tools-build.yml`, Schritt „Install standalone
   archive_search release“, lädt `v0.10.12` aus dem privaten Repo mit
   `GH_TOKEN: ${{ secrets.OMEGAFLOW_TOKEN }}`. Der Schritt prüft die
   mitgelieferte `.sha256`-Datei und zusätzlich den fest im Workflow
   stehenden SHA-256 `7a813a5e…`. Danach installiert er die Binary als
   `target/release/archive_search`.
3. `tools-build` schreibt `tools.manifest` mit der SHA-256 der installierten
   Binary und lädt Binary und Manifest in das öffentliche Release
   `tools-latest` von `omegaflow/omegaflow`.
4. `bin/archive_search` ruft `bin/.tools_ensure archive_search` auf.
   `.tools_ensure` lädt das öffentliche Manifest und die Binary über HTTPS,
   prüft die SHA-256 gegen das Manifest und setzt `archive_search` nur mit
   `bin/.tools_ensure --update archive_search` oder
   `OMEGAFLOW_TOOLS_UPDATE=archive_search` (bzw. `=1`) auf einen neuen Hash.
   Vor jedem Austausch sichert es die alte Binary als
   `target/release/archive_search.bak-<oldsha256>`.
5. `bin/archive_search_public` ist ein lokaler Wrapper um dieselbe Binary und
   lässt nur öffentliche Netzmodi durch.

## Warum keine öffentliche Build-Kette

Der frühere Quellbaum lag in `tools/utils/src/bin/archive_search.rs` und
`tools/utils/src/bin/archive_search/` (zusammen 128 Dateien, 41.508 Zeilen)
und wurde in Commit `5c090b6c4` (2026-12-27) entfernt. Der Commit nennt als
Grund: „The standalone archive_search is now published from its own release,
so the old tools/utils bin and its 126 module files must not be compiled into
omegaflow-utils or its SBOM.“

Die öffentliche Git-Historie enthält nur diesen älteren Stand. Die
Änderungen von `v0.6.3` (u. a. DR4-fähiger `--gaia`-Arm) und `v0.10.12`
(u. a. persistente, gehashte Login-Sessions) liegen ausschließlich im privaten
Repo. Ein Wiederaufbau aus dem öffentlichen Altstand würde ein anderes,
älteres Werkzeug bauen als den Pin und wurde deshalb verworfen. Eine
öffentliche Reproduktion von `v0.10.12` bräuchte die Freigabe des privaten
Quellbaums; bis dahin gilt die dokumentierte Ausnahme mit Hash-Pin.

## Risiko

- **Verfügbarkeit von `tools-build`:** Der Schritt braucht
  `secrets.OMEGAFLOW_TOKEN`, einen classic PAT mit `repo`-Scope, mit Zugriff
  auf das private Repo `omegaflow/archive-search`. Ablauf, Widerruf oder
  entzogener Repo-Zugriff lassen den Download-Schritt scheitern und blockieren
  neue `tools-latest`-Releases. Lokale Aufrufe von `bin/.tools_ensure` und
  `bin/archive_search` brauchen den PAT nicht, weil `tools-latest` öffentlich
  ist.
- **Provenienz:** Der Quelltext von `v0.10.12` ist im öffentlichen Baum nicht
  lesbar. Das Vertrauen ruht auf dem privaten Maintainer-Release und der
  Sicherheit des GitHub-Kontos. Die Vertrauenswurzel für das Asset ist der
  fest im Workflow stehende SHA-256; die mitgelieferte `.sha256`-Datei allein
  ist kein Anker, weil sie aus demselben Release stammt.
- **Integrität des Manifests:** Das öffentliche `tools.manifest` trägt
  `signing=none` (gemessen 2026-12-31). `.tools_ensure` vertraut damit dem
  HTTPS-Abruf des Manifests bei Erstinstallation oder explizitem `--update`.
  Eine bereits installierte `archive_search`-Binary bleibt durch den
  Hash-Pin gegen stille Manifest-Änderungen geschützt.
- **Token-Breite:** `OMEGAFLOW_TOKEN` ist ein classic PAT mit `repo`-Scope und
  wird auch von anderen Workflows und `bin/secrets-sync.sh` verwendet. Ein
  Fine-grained Token mit `contents:read` nur für `omegaflow/archive-search`
  und `contents:write` für `omegaflow/omegaflow` wäre die engere Bindung;
  die Trennung in eigene Secrets ist pending.

## Reproduktion und Prüfung

1. Öffentliches Manifest prüfen:

   ```sh
   tmp="$(mktemp -d)"
   gh release download tools-latest --repo omegaflow/omegaflow \
     --pattern tools.manifest --dir "$tmp" --clobber
   grep '^archive_search ' "$tmp/tools.manifest"
   ```

   Erwartete Zeile: `archive_search 7a813a5e4cab13980cdf053e34887ee1c3603a6b714cd29464e6cdef4826d56f`.

2. Privates Release-Asset prüfen (braucht Zugriff auf das private Repo):

   ```sh
   tmp="$(mktemp -d)"
   gh release download v0.10.12 --repo omegaflow/archive-search \
     --pattern 'archive_search-x86_64-unknown-linux-musl*' \
     --dir "$tmp" --clobber
   (cd "$tmp" && sha256sum -c archive_search-x86_64-unknown-linux-musl.sha256)
   printf '%s  %s\n' \
     7a813a5e4cab13980cdf053e34887ee1c3603a6b714cd29464e6cdef4826d56f \
     "$tmp/archive_search-x86_64-unknown-linux-musl" | sha256sum -c -
   ```

3. Aus dem privaten Quellstand neu bauen (braucht Zugriff auf das private
   Repo):

   ```sh
   gh repo clone omegaflow/archive-search
   cd archive-search
   git checkout v0.10.12
   rustup target add x86_64-unknown-linux-musl
   sudo apt-get install -y musl-tools
   cargo build --release --locked --target x86_64-unknown-linux-musl
   sha256sum target/x86_64-unknown-linux-musl/release/archive_search
   ```

   Der Release-Workflow baut mit `dtolnay/rust-toolchain@stable` und
   `--locked`. Ein abweichender lokaler Hash ist zu benennen, nicht zu
   überschreiben.

4. Lokal installieren, aktualisieren, zurückrollen:

   ```sh
   bin/.tools_ensure archive_search            # installiert nur, wenn absent
   bin/.tools_ensure --update archive_search   # übernimmt den Manifest-Pin
   ```

   Für einen Rollback die Datei
   `target/release/archive_search.bak-<oldsha256>` nach
   `target/release/archive_search` kopieren.

## Neuen Stand ausrollen

1. Im privaten Repo einen Tag `vX.Y.Z` veröffentlichen und die SHA-256 des
   Assets `archive_search-x86_64-unknown-linux-musl` messen.
2. Im öffentlichen Repo in einem Commit in `.github/workflows/tools-build.yml`
   den Tag und den festen SHA-256 im Schritt „Install standalone archive_search
   release“ zusammen ändern und diese Tabelle nachziehen.
3. `tools-build` ausführen (`workflow_dispatch` oder Push auf den Workflow),
   die Zeile `archive_search` im öffentlichen `tools.manifest` gegen den Pin
   prüfen.
4. Den neuen Hash auf den Arbeitsplätzen ausdrücklich mit
   `bin/.tools_ensure --update archive_search` übernehmen. Bis dahin bleiben
   installierte Binaries auf ihrem alten Hash.
