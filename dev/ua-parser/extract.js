// dumps ua-parser-js's regex tables as json: node extract.js <ua-parser.js path> regexes.json.
const fs = require('fs');
let src = fs.readFileSync(process.argv[2], 'utf8');
src = src.replace('    var createIData = function', '    globalThis.__regexes = defaultRegexes; globalThis.__fns = {strMapper, strTest, lowerize, trim};\n    var createIData = function');
const m = { exports: {} };
new Function('module', 'exports', 'window', src)(m, m.exports, undefined);
const R = globalThis.__regexes, F = globalThis.__fns;
const fnName = f => { for (const k in F) if (F[k] === f) return k; throw new Error('unknown fn ' + f); };
const enc = v => {
  if (v instanceof RegExp) return { re: v.source, flags: v.flags };
  if (typeof v === 'function') return { fn: fnName(v) };
  if (Array.isArray(v)) return v.map(enc);
  if (v && typeof v === 'object') { const o = {}; for (const k in v) o[k] = enc(v[k]); return { map: o, keys: Object.keys(v) }; }
  return v;
};
const out = {};
for (const item of ['browser', 'os', 'device']) {
  const arr = R[item]; const groups = [];
  for (let i = 0; i < arr.length; i += 2) groups.push({ regexes: arr[i].map(enc), props: arr[i + 1].map(enc) });
  out[item] = groups;
}
fs.writeFileSync(process.argv[3], JSON.stringify(out, null, 1));
