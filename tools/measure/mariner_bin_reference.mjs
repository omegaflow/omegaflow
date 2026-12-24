// Independent reference reader for the three mariner binary containers.
//
// This is deliberately not the Rust reader: it decodes the bytes straight
// from the container layout recorded in src/archivar/mariner_*.rs and prints
// the rows as TSV. The frozen output under src/archivar/mariner_fixtures/ is
// what the Rust tests compare against (the leser class of asset_classes.tsv).
//
//   node tools/measure/mariner_bin_reference.mjs <file.bin>

import fs from 'node:fs';

const path = process.argv[2];
if (!path) {
  console.error('usage: node tools/measure/mariner_bin_reference.mjs <file.bin>');
  process.exit(2);
}

const bytes = fs.readFileSync(path);
const magic = bytes.subarray(0, 4).toString('latin1');
const number = (value) => {
  if (!Number.isFinite(value)) throw new Error(`non-finite value in ${path}`);
  return JSON.stringify(value);
};

if (magic === 'MOCC') {
  if (bytes.length < 8) throw new Error(`${path}: short MOCC header`);
  const count = bytes.readUInt32LE(4);
  const stride = 13;
  if (bytes.length !== 8 + count * stride * 8) {
    throw new Error(`${path}: MOCC length ${bytes.length} does not fit ${count} rows`);
  }
  console.log('# format mariner_occlt');
  for (let i = 0; i < count; i += 1) {
    const row = [];
    for (let k = 0; k < stride; k += 1) {
      row.push(number(bytes.readDoubleLE(8 + (i * stride + k) * 8)));
    }
    console.log(row.join('\t'));
  }
} else if (magic === 'M4OD' || magic === 'MRST') {
  if (bytes.length < 13) throw new Error(`${path}: short ${magic} header`);
  if (bytes[4] !== 1) throw new Error(`${path}: version ${bytes[4]}, not 1`);
  const count = Number(bytes.readBigUInt64LE(5));
  if (!Number.isSafeInteger(count)) throw new Error(`${path}: row count out of range`);
  const recordBytes = 18;
  if (bytes.length !== 13 + count * recordBytes) {
    throw new Error(`${path}: ${magic} length ${bytes.length} does not fit ${count} rows`);
  }
  console.log(`# format ${magic === 'M4OD' ? 'mariner4_odg' : 'mariner_rst'}`);
  for (let i = 0; i < count; i += 1) {
    const at = 13 + i * recordBytes;
    const t = number(bytes.readDoubleLE(at));
    const v = number(bytes.readDoubleLE(at + 8));
    const comp = bytes.readUInt16LE(at + 16);
    console.log(`${t}\t${v}\t${comp}`);
  }
} else {
  throw new Error(`${path}: signature ${JSON.stringify(magic)} is not one of MOCC, M4OD, MRST`);
}
