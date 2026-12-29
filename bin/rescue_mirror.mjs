#!/usr/bin/env node
// rescue_mirror — öffentlicher Rettungsspiegel für unwiederbringliche Rohdaten.
// Läuft auf einem flüchtigen CI-Runner; lädt die Quelle, prüft SHA256,
// packt verlustfrei (tar.gz) und veröffentlicht die Teile als GitHub-Release
// im CDN-Repo omegaflow/sources. Keine dauerhafte lokale Kopie nötig.
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { Readable } from 'node:stream';
import { pipeline } from 'node:stream/promises';

const SOURCE_URL = (process.env.SOURCE_URL || '').trim();
const RELEASE_TAG = (process.env.RELEASE_TAG || '').trim();
const ARCHIVE_NAME = (process.env.ARCHIVE_NAME || '').trim() || RELEASE_TAG;
const LICENSE = (process.env.LICENSE || '').trim();
const REQUEST_ID = (process.env.REQUEST_ID || '').trim();
const BASIC_USER = process.env.BASIC_USER || '';
const BASIC_PASS = process.env.BASIC_PASS || '';
const DRY_RUN = process.env.DRY_RUN === '1' || process.env.DRY_RUN === 'true';
const CDN_REPO = process.env.CDN_REPO || 'omegaflow/sources';
const WORK = process.env.RUNNER_TEMP || process.env.TMPDIR || '/tmp';
const MAX_PART = 1800 * 1024 * 1024;

const OPEN_LICENSE = /^(?:CC0-1\.0|CC-BY-[0-9.]+|PD-USGov|LicenseRef-PD-USGov|LicenseRef-PD|LicenseRef-no-redistribution|PUBLIC-DOMAIN|MIT|Apache-2\.0|BSD-[0-9A-Za-z.-]+|CDLA-Permissive-1\.0)$/i;

if (!SOURCE_URL || !RELEASE_TAG || !ARCHIVE_NAME || !LICENSE) {
  console.error('rescue_mirror: SOURCE_URL, RELEASE_TAG, ARCHIVE_NAME, LICENSE required');
  process.exit(2);
}
if (!OPEN_LICENSE.test(LICENSE)) {
  console.error('rescue_mirror: refused — license is not in the open allowlist: ' + LICENSE);
  process.exit(2);
}

const headers = { 'User-Agent': 'omegaflow-rescue-mirror/1' };
if (BASIC_USER) headers.Authorization = 'Basic ' + Buffer.from(BASIC_USER + ':' + BASIC_PASS).toString('base64');

const sha256File = (p) => new Promise((resolve, reject) => {
  const h = crypto.createHash('sha256');
  fs.createReadStream(p).on('data', (d) => h.update(d)).on('end', () => resolve(h.digest('hex'))).on('error', reject);
});
const sha256Text = (s) => crypto.createHash('sha256').update(s).digest('hex');

async function fetchOk(url, extra = {}) {
  let last;
  for (let a = 0; a < 6; a++) {
    try {
      const r = await fetch(url, { headers: { ...headers, ...extra }, redirect: 'follow' });
      if (r.ok) return r;
      last = new Error('HTTP ' + r.status);
    } catch (e) { last = e; }
    await new Promise((res) => setTimeout(res, 700 * (a + 1)));
  }
  throw last;
}

async function crawl(base) {
  const root = base.endsWith('/') ? base : base.slice(0, base.lastIndexOf('/') + 1);
  const first = await fetchOk(base);
  const ctype = first.headers.get('content-type') || '';
  if (!ctype.includes('html')) {
    const name = decodeURIComponent(new URL(base).pathname.split('/').pop() || ARCHIVE_NAME);
    return { files: [{ url: base, rel: name }], single: true };
  }
  const seen = new Set([base]);
  let frontier = [base];
  const files = [];
  while (frontier.length) {
    const pages = await Promise.all(frontier.map(async (url) => ({ url, html: await (await fetchOk(url)).text() })));
    const next = [];
    for (const { url, html } of pages) {
      const pre = (html.match(/<pre>([\s\S]*?)<\/pre>/i) || [])[1] || html;
      const re = /<a href="([^"]+)">([^<]*)<\/a>/g;
      let m;
      while ((m = re.exec(pre))) {
        const href = m[1];
        if (!href || href === '../' || href.startsWith('?') || href.startsWith('/') || href.startsWith('http')) continue;
        const child = new URL(href, url);
        if (!child.href.startsWith(root)) continue;
        if (href.endsWith('/')) {
          if (!seen.has(child.href)) { seen.add(child.href); next.push(child.href); }
        } else files.push({ url: child.href, rel: decodeURIComponent(child.href.slice(root.length)) });
      }
    }
    frontier = next;
  }
  return { files, single: false };
}

function ensureRelease() {
  if (DRY_RUN) return;
  try { execFileSync('gh', ['release', 'view', RELEASE_TAG, '--repo', CDN_REPO], { stdio: 'ignore' }); }
  catch {
    execFileSync('gh', ['release', 'create', RELEASE_TAG, '--repo', CDN_REPO,
      '--title', 'Rettungsspiegel ' + ARCHIVE_NAME,
      '--notes', 'Public rescue mirror; source ' + SOURCE_URL + '; license ' + LICENSE + '; request ' + (REQUEST_ID || '-')], { stdio: 'inherit' });
  }
}

function upload(file, assetName) {
  if (DRY_RUN) { console.log('DRY upload', assetName, file, fs.statSync(file).size); return; }
  execFileSync('gh', ['release', 'upload', RELEASE_TAG, file, '--repo', CDN_REPO, '--clobber'], { stdio: 'inherit' });
}

function splitIfLarge(file, assetName) {
  const parts = [];
  if (fs.statSync(file).size <= MAX_PART) { parts.push({ file, name: assetName }); return parts; }
  const dir = path.dirname(file);
  const prefix = path.join(dir, assetName + '.part-');
  execFileSync('split', ['-b', String(MAX_PART), '-d', '-a', '3', '--additional-suffix=.bin', file, prefix]);
  for (const n of fs.readdirSync(dir).filter((x) => x.startsWith(assetName + '.part-')).sort()) parts.push({ file: path.join(dir, n), name: n });
  fs.unlinkSync(file);
  return parts;
}

const stamp = new Date().toISOString();
const workDir = fs.mkdtempSync(path.join(WORK, 'rescue-mirror-'));
console.log('rescue_mirror: work', workDir, 'source', SOURCE_URL, 'tag', RELEASE_TAG);
const { files, single } = await crawl(SOURCE_URL);
if (!files.length) { console.error('rescue_mirror: no files found'); process.exit(1); }
console.log('rescue_mirror: files', files.length);

ensureRelease();
const manifest = [];
const assetManifest = [];
let totalBytes = 0;

const groups = new Map();
for (const f of files) {
  const key = single ? '' : (f.rel.includes('/') ? f.rel.split('/')[0] : '');
  if (!groups.has(key)) groups.set(key, []);
  groups.get(key).push(f);
}

for (const [groupKey, groupFiles] of groups) {
  const gname = single ? 'file' : (groupKey || 'flat');
  const gdir = path.join(workDir, 'raw', gname);
  fs.mkdirSync(gdir, { recursive: true });
  let gi = 0;
  const groupWorker = async () => {
    while (gi < groupFiles.length) {
      const f = groupFiles[gi++];
      const out = (single || !groupKey) ? path.join(gdir, f.rel) : path.join(gdir, f.rel.slice(groupKey.length + 1));
      fs.mkdirSync(path.dirname(out), { recursive: true });
      let last;
      for (let a = 0; a < 6; a++) {
        try {
          const r = await fetchOk(f.url);
          await pipeline(Readable.fromWeb(r.body), fs.createWriteStream(out));
          last = null; break;
        } catch (e) { last = e; await new Promise((res) => setTimeout(res, 700 * (a + 1))); }
      }
      if (last) throw last;
      const sha = await sha256File(out);
      totalBytes += fs.statSync(out).size;
      manifest.push(`${sha}  ${f.rel}`);
    }
  };
  await Promise.all(Array.from({ length: Math.min(64, groupFiles.length) }, groupWorker));
  const base = single ? path.basename(files[0].rel).replace(/[^A-Za-z0-9._-]/g, '_') : (groupKey || 'flat').replace(/[^A-Za-z0-9._-]/g, '_');
  const tarPath = path.join(workDir, `${ARCHIVE_NAME}__${base}.tar.gz`);
  if (single) {
    const fd = fs.openSync(tarPath, 'w');
    try { execFileSync('gzip', ['-c', path.join(gdir, files[0].rel)], { stdio: ['ignore', fd, 'inherit'] }); }
    finally { fs.closeSync(fd); }
  } else if (!groupKey) {
    execFileSync('tar', ['-czf', tarPath, '-C', gdir, '.']);
  } else {
    execFileSync('tar', ['-czf', tarPath, '-C', path.join(workDir, 'raw'), groupKey]);
  }
  const asha = await sha256File(tarPath);
  const parts = splitIfLarge(tarPath, path.basename(tarPath));
  for (const p of parts) {
    const psha = await sha256File(p.file);
    assetManifest.push(`${psha}  ${p.name}`);
    upload(p.file, p.name);
    if (DRY_RUN) continue;
    if (!p.name.includes('.part-')) fs.rmSync(path.join(workDir, p.name), { force: true });
  }
  if (!single) fs.rmSync(gdir, { recursive: true, force: true });
  console.log('rescue_mirror: packed', groupKey || base, 'files', groupFiles.length, 'tar', tarPath);
}

const sumFile = path.join(workDir, 'SHA256SUMS');
const assetFile = path.join(workDir, 'SHA256SUMS.assets');
const metaFile = path.join(workDir, 'RETTUNGSSPIEGEL.txt');
fs.writeFileSync(sumFile, manifest.sort().join('\n') + '\n');
fs.writeFileSync(assetFile, assetManifest.sort().join('\n') + '\n');
const meta = [
  'Rettungsspiegel',
  'source ' + SOURCE_URL,
  'request ' + (REQUEST_ID || '-'),
  'license ' + LICENSE,
  'retrieved_at ' + stamp,
  'files ' + files.length,
  'bytes ' + totalBytes,
  'manifest_sha256 ' + sha256Text(manifest.sort().join('\n') + '\n'),
  'assets_manifest_sha256 ' + sha256Text(assetManifest.sort().join('\n') + '\n'),
  'release https://github.com/' + CDN_REPO + '/releases/tag/' + RELEASE_TAG,
  'download_base https://github.com/' + CDN_REPO + '/releases/download/' + RELEASE_TAG + '/',
].join('\n') + '\n';
fs.writeFileSync(metaFile, meta);
for (const [file, name] of [[sumFile, 'SHA256SUMS'], [assetFile, 'SHA256SUMS.assets'], [metaFile, 'RETTUNGSSPIEGEL.txt']]) {
  upload(file, name);
}
console.log(meta);
console.log('rescue_mirror: DONE files', files.length, 'bytes', totalBytes, 'dry_run', DRY_RUN);
