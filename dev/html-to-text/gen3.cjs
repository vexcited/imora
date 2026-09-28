// every name the entity trie knows, used in text and attributes with several endings.
const { htmlDecodeTree, determineBranch, BinTrieFlags } = require(process.argv[2] ?? "entities/lib/decode.js");
const names = [];
const walk = (index, prefix) => {
  const current = htmlDecodeTree[index];
  const valueLength = (current & BinTrieFlags.VALUE_LENGTH) >> 14;
  if (valueLength && prefix) names.push(prefix);
  if (valueLength === 1) return;
  for (let c = 0x20; c < 0x7f; c++) {
    const next = determineBranch(htmlDecodeTree, current, index + Math.max(1, valueLength), c);
    if (next >= 0) walk(next, prefix + String.fromCharCode(c));
  }
};
walk(0, "");
const cases = [];
for (let i = 0; i < names.length; i += 25) {
  const chunk = names.slice(i, i + 25);
  cases.push(chunk.map((n) => `x&${n}y`).join(" "));
  cases.push(chunk.map((n) => `&${n.replace(/;$/, "")}z`).join(" "));
  cases.push(chunk.map((n) => `<a href="h&${n}">t</a><a href="&${n.replace(/;$/, "")}=">u</a><a href='&${n.replace(/;$/, "")}q'>v</a>`).join(""));
  cases.push(`<title>${chunk.map((n) => `&${n}`).join(" ")}</title>`);
}
require("fs").writeFileSync("entities.json", JSON.stringify(cases));
console.log(names.length, cases.length);
