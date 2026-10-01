// prints toPlainText of every html in /tmp/h2t-cases.json, the exact function gallery's render calls.
const fs = require("node:fs");
const { createRequire } = require("node:module");
const r = createRequire("/usr/src/app/server/package.json");
const { toPlainText } = r("@react-email/render");
const cases = JSON.parse(fs.readFileSync("/tmp/h2t-cases.json", "utf8"));
const out = [];
for (const html of cases) {
  try {
    const text = toPlainText(html);
    if (!text.isWellFormed()) continue;
    out.push({ html, text });
  } catch (e) {
    out.push({ html, error: e.constructor.name });
  }
}
fs.writeFileSync("/tmp/h2t-out.json", JSON.stringify(out));
console.log(out.length, out.filter((c) => c.error).length);
