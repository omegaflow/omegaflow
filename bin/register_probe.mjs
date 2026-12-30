#!/usr/bin/env node
// Probe the five open register sources without fetching or storing data.
// Writes a short status table to stdout and $GITHUB_STEP_SUMMARY.
import fs from 'node:fs';

const probes = [
  ['ucsdHfrW1', 'https://coastwatch.pfeg.noaa.gov/erddap/griddap/ucsdHfrW1_Lon0360.csv?water_u%5B(last)%5D%5B(30.25):32:(49.99204)%5D%5B(229.64):32:(244.19443)%5D'],
  ['pmelTaoDyW', 'https://coastwatch.pfeg.noaa.gov/erddap/tabledap/pmelTaoDyW.csv'],
  ['UHSLC', 'https://uhslc.soest.hawaii.edu/erddap/info/global_hourly_fast/index.html'],
  ['BiSON', 'https://bison.ph.bham.ac.uk/downloads/data/allsites-waverage-quality.fits.gz'],
  ['DLR-IMPC', 'https://data.impc.dlr.de/roti/DLR_GNSS_GCG_L3_ROTI-MAX_NC_GLOBAL/latest/DLR_GNSS_GCG_L3_ROTI-MAX_NC_GLOBAL_latest_D.json'],
];
const rows = [];
for (const [id, url] of probes) {
  const started = Date.now();
  const ctrl = new AbortController();
  const timer = setTimeout(() => ctrl.abort(), 20000);
  try {
    const r = await fetch(url, { redirect: 'follow', signal: ctrl.signal, headers: { 'user-agent': 'omegaflow-register-probe/1' } });
    let n = 0;
    if (r.body) {
      const reader = r.body.getReader();
      while (n < 4096) {
        const { done, value } = await reader.read();
        if (done) break;
        n += value.length;
      }
      try { await reader.cancel(); } catch {}
    }
    clearTimeout(timer);
    rows.push({ id, status: `${r.status}`, ok: r.status >= 200 && r.status < 400, ms: Date.now() - started, note: r.headers.get('content-type') || '' });
  } catch (e) {
    clearTimeout(timer);
    rows.push({ id, status: 'ERR', ok: false, ms: Date.now() - started, note: String(e.cause?.code || e.name || e).slice(0, 80) });
  }
}
const out = ['| source | status | time | note |', '|---|---:|---:|---|',
  ...rows.map((r) => `| ${r.id} | ${r.status}${r.ok ? ' OK' : ''} | ${(r.ms / 1000).toFixed(1)} s | ${String(r.note).replace(/\|/g, ' ')} |`)].join('\n') + '\n';
process.stdout.write(out);
if (process.env.GITHUB_STEP_SUMMARY) fs.appendFileSync(process.env.GITHUB_STEP_SUMMARY, out);
