// stress inputs: token soup for the tokenizer and small random documents for the converter.
import { writeFileSync } from "node:fs";
let seed = Number(process.argv[2] || 7);
const rnd = () => { seed ^= seed << 13; seed >>>= 0; seed ^= seed >>> 17; seed ^= seed << 5; seed >>>= 0; return seed / 0x100000000; };
const pick = (xs) => xs[Math.floor(rnd() * xs.length)];
const soup = ["<", ">", "/", "=", "\"", "'", "&", "#", "x", "X", ";", "!", "-", "--", "?", "[", "CDATA[", "]]", "]", "a", "p", "li", "ul", "ol",
  "br", "script", "SCRIPT", "style", "title", "svg", "math", "td", "tr", "th", "table", "amp", "lt", "not", "notin", "in", "copy", "nbsp", "AElig",
  "acE", "fjlig", "Afr", "0", "9", "65", "x41", "12345678", " ", "\n", "\t", "é", "😀", "​", " ", "b", "div", "h1", "pre", "href", "a href",
  "data-skip-in-text=true", "data-text-format=dataTable", "start", "type", "i", "I", "1", "</", "<!", "<?", "<!--", "-->", "/>", "body", "html",
  "textarea", "option", "select", "blockquote", "hr", "wbr", "img", "sCrIpT", "tItLe", "stYle", "\f", "\r", "\u001c", "\u000f", "mailto:"];
const cases = [];
for (let i = 0; i < 3000; i++) {
  let s = "";
  const n = 3 + Math.floor(rnd() * 40);
  for (let j = 0; j < n; j++) s += pick(soup);
  cases.push(s);
}
const tags = ["p", "div", "span", "b", "a", "ul", "ol", "li", "table", "tr", "td", "th", "tbody", "h1", "h5", "pre", "blockquote", "br", "hr",
  "img", "section", "script", "title", "svg", "dd", "dt", "select", "option", "body", "center", "wbr", "i", "font", "button", "caption"];
const words = ["hi", "a", "B", "é", "😀", "https://e.x", "x.y", "straße", "&amp;", "&copy", "&#65;", "&bogus;", "&", "<3"];
const sp = [" ", "", "", "\n", "  ", "\t", "​", " ", "&nbsp;", "\n\n"];
const attr = () => {
  const r = rnd();
  if (r < 0.5) return "";
  if (r < 0.6) return ` href="${pick(["x", "https://e.x", "mailto:m@x", "#a", "", "hi", "a b"])}"`;
  if (r < 0.65) return ` data-skip-in-text="true"`;
  if (r < 0.72) return ` data-text-format="dataTable"`;
  if (r < 0.8) return ` start="${pick(["0", "2", "-1", "x", "1.5", "1e3", " 4"])}"`;
  if (r < 0.87) return ` type="${pick(["a", "A", "i", "I", "1", ""])}"`;
  if (r < 0.95) return ` ${pick(["colspan", "rowspan"])}="${pick(["1", "2", "3", "0", "x", "-1", "2.0"])}"`;
  return ` class="c"`;
};
const frag = (d) => {
  let s = "";
  const n = 1 + Math.floor(rnd() * 3);
  for (let i = 0; i < n; i++) {
    const r = rnd();
    if (r < 0.35 || d > 3) s += pick(sp) + pick(words) + pick(sp);
    else if (r < 0.38) s += `</${pick(tags)}>`;
    else { const t = pick(tags); s += `<${t}${attr()}>${frag(d + 1)}${rnd() < 0.8 ? `</${t}>` : ""}`; }
  }
  return s;
};
for (let i = 0; i < 4000; i++) cases.push(frag(0));
writeFileSync(new URL("./stress.json", import.meta.url), JSON.stringify(cases));
console.log(cases.length);
