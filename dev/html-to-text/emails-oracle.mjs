// renders gallery's emails with custom templates, checks the text is toPlainText of the html.
import { createHash } from "node:crypto";
import { createRequire } from "node:module";
import { readFileSync, writeFileSync } from "node:fs";
const require = createRequire("/usr/src/app/server/package.json");
const { toPlainText } = require("@react-email/render");
const { EmailRepository } = await import("/usr/src/app/server/dist/repositories/email.repository.js");
const stub = new Proxy(function () {}, { get: () => stub, apply: () => stub });
const repository = new EmailRepository(stub);
const { customs, datas } = JSON.parse(readFileSync("/tmp/h2t-email-cases.json", "utf8"));
const out = [];
let mismatches = 0;
for (const template of ["test", "welcome", "album-invite", "album-update"]) {
  for (const [i, data] of datas[template].entries()) {
    for (const [j, custom] of customs.entries()) {
      // every custom template once, the data sets rotate over them.
      if ((i + j) % datas[template].length !== 0 && custom !== "") continue;
      let rendered;
      try {
        rendered = await repository.renderEmail({ template, data, customTemplate: custom });
      } catch (e) {
        out.push({ template, data, custom, error: e.constructor.name });
        continue;
      }
      const { html, text } = rendered;
      if (toPlainText(html) !== text) mismatches++;
      out.push({ template, data, custom, html_sha256: createHash("sha256").update(html).digest("hex"), text });
    }
  }
}
writeFileSync("/tmp/h2t-email-out.json", JSON.stringify(out));
console.log(out.length, "mismatches", mismatches);
