// writes rules.rs from regexes.json, keeping only browser.name, os.name and device.type.
const fs = require('fs');
const d = require('./regexes.json');
const want = { browser: 'name', os: 'name', device: 'type' };
const raw = s => { let h = ''; while (s.includes('"' + h)) h += '#'; return `r${h}"${s}"${h}`; };
const str = s => JSON.stringify(s);
const icase = flags => { if (!/^i?$/.test(flags)) throw new Error("flags " + flags); return str(flags); };
const ascii = s => { if (/[^\x20-\x7e]/.test(s)) throw new Error('non ascii ' + s); return s; };

function prop(p) {
  if (typeof p === 'string') return 'Prop::Capture';
  if (p.length === 2 && typeof p[1] === 'string') return `Prop::Fixed(${str(p[1])})`;
  if (p.length === 3 && p[1].re !== undefined && typeof p[2] === 'string')
    return `Prop::Replace(${raw(ascii(p[1].re))}, ${str(p[1].flags)}, ${str(p[2])})`;
  if (p.length === 3 && p[1].fn === 'strMapper') {
    const entries = p[2].keys.map(k => {
      const v = p[2].map[k];
      const vals = Array.isArray(v) ? v : [v];
      vals.forEach(x => { if (typeof x !== 'string') throw new Error('map value'); });
      return `(${str(k)}, &[${vals.map(str).join(', ')}])`;
    });
    const star = p[2].keys.includes('*') ? `Some(${str(p[2].map['*'])})` : 'None';
    if (star !== 'None' && typeof p[2].map['*'] !== 'string') throw new Error('star');
    return `Prop::Map(&[${entries.join(', ')}], ${star})`;
  }
  if (p.length === 3 && p[1].fn === 'strTest') {
    const m = p[2].map;
    if (m.test.flags.includes('g')) throw new Error('stateful test');
    return `Prop::Test(${raw(ascii(m.test.re))}, ${str(m.test.flags)}, ${str(m.ifTrue)}, ${str(m.ifFalse)})`;
  }
  throw new Error('unsupported prop ' + JSON.stringify(p));
}

let out = `//! generated from ua-parser-js 2.0.10 \`defaultRegexes\`, keeping only browser.name, os.name and device.type.
//! each prop carries the capture index rgxMapper hands it.

use super::{Group, Prop};
`;
for (const item of ['browser', 'os', 'device']) {
  out += `\npub(super) const ${item.toUpperCase()}: &[Group] = &[\n`;
  for (const g of d[item]) {
    const regexes = g.regexes.map(r => `(${raw(ascii(r.re))}, ${icase(r.flags)})`);
    const props = [];
    g.props.forEach((p, i) => { if ((Array.isArray(p) ? p[0] : p) === want[item]) props.push(`(${i + 1}, ${prop(p)})`); });
    out += `    Group {\n        regexes: &[\n${regexes.map(r => `            ${r},\n`).join('')}        ],\n        props: &[${props.join(', ')}],\n    },\n`;
  }
  out += '];\n';
}
fs.writeFileSync(process.argv[2], out);
