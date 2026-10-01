The ua-parser-js 2.0.10 port in `crates/imora-user-agent/src/` is generated and checked from these:

1. `node extract.js <ua-parser-js>/src/main/ua-parser.js regexes.json` dumps the library's regex tables.
2. `node rules.js ../../crates/imora-user-agent/src/rules.rs` keeps the rules behind `browser.name`, `os.name`
   and `device.type`.
3. With the library's 2.0.10 repository cloned as `uap-repo`, `node corpus.js corpus.json` builds the user agent corpus
   (its test data, common agents, edge cases and seeded mutations).
4. On the Gallery container, `node oracle.mjs <ua-parser.mjs> /usr/src/app/server/dist/utils/request.js < corpus.json`
   prints what Gallery's own install answers. Gzipped, that is `crates/imora-user-agent/src/cases.json.gz`.
