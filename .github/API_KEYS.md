# API keys

Keys live as GitHub secrets and never in the repository, an image, a log or
the Rust server environment.

Workflows read secrets as environment variables through `${{ secrets.NAME }}`
and use them to fetch or check protected sources at run time. They do not
upload data into a CDN or into release assets. The register in `phi/sources.*`
points to the source URLs; the server reads the source bytes directly. A
missing secret leaves the protected source skipped or pending, never filled.

## Where a secret goes

GitHub → Settings → Secrets and variables → Actions → New repository secret.

| Secret | Used for | Registration |
|---|---|---|
| `EARTHDATA_EDL_TOKEN` | Earthdata protected granules (GHRC, PO.DAAC, LAADS, CMR, ICESat-2) | https://urs.earthdata.nasa.gov |
| `CDS_API_KEY` | Copernicus CDS retrieve API (CUON, CAMS, IGRA and other CDS datasets) | https://cds.climate.copernicus.eu/how-to-api |
| `EUMETSAT_KEY`, `EUMETSAT_SECRET` | EUMETSAT OAuth client-credentials token for MTG LI products | https://user.eumetsat.int |
| `FIRMS_MAP_KEY` | NASA FIRMS API | https://firms.modaps.eosdis.nasa.gov/api/area/ |
| `OPENAQ_API_KEY` | OpenAQ API | https://explore.openaq.org/register |
| `EBIRD_API_KEY` | eBird API | https://ebird.org/api/keygen |
| `OCEANNETWORKS_TOKEN` | ONC Oceans 3.0 API | https://data.oceannetworks.ca |
| `OMEGAFLOW_SECRETS_FILE` | base64 mirror of the local secrets file for `bin/secrets-sync.sh` | local file |
| `OMEGAFLOW_TOKEN` | classic PAT with `repo` scope for `bin/secrets-sync.sh --set` and the `tools-build` download of the private `omegaflow/archive-search` release (see `docs/archive-search-provenance.md`) | GitHub → Settings → Developer settings |

## The flow

1. Put the value into the local `.secrets.local` (never committed).
2. Run `bin/secrets-sync.sh --set`; it uses `OMEGAFLOW_TOKEN` from
   `.secrets.local` when `GH_TOKEN` is not already set, writes
   `OMEGAFLOW_SECRETS_FILE` and the individual secrets referenced by workflows.
3. A workflow that needs a secret maps it explicitly as
   `NAME: ${{ secrets.NAME }}` under `env:`.
4. The workflow fetches or checks the source; it never publishes a CDN copy.

## Local work

The binaries check the environment variable first and fall back to
`.secrets.local` in the working directory. A protected source without a secret
stays pending; it is not filled with an invented value.
