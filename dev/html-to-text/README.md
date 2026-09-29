The html-to-text 9.0.5 port in `crates/imora-html-to-text/src/` is checked against Gallery's own install with these:

1. `node gen.mjs` writes `cases.json`: hand written and generated html covering every formatter, entities,
   malformed markup and the email documents. `node gen2.mjs [seed]` writes `stress.json`, random documents and
   token soup. `node gen3.cjs <entities>/lib/decode.js` writes `entities.json`, every entity name four ways.
2. Copy a case file to `/tmp/h2t-cases.json` on the Gallery container and run `node oracle.cjs`: it writes
   `/tmp/h2t-out.json` with `toPlainText` of every input, the function Gallery's `render` calls. The kept
   cases are `crates/imora-html-to-text/tests/html_to_text.json`.
3. `node gen-emails.mjs` writes `email-cases.json`, custom templates and data values. As
   `/tmp/h2t-email-cases.json` on the container, `node emails-oracle.mjs` renders Gallery's real emails into
   `/tmp/h2t-email-out.json`, kept as `crates/imora-emails/tests/emails_text.json`.
