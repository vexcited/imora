// generates html inputs for the html-to-text oracle.
import { writeFileSync } from "node:fs";

const cases = [];
const add = (...hs) => cases.push(...hs);

// hand written.
add(
  "", "hello", "  hello   world  ", "\n\nhello\n\n", "a\tb\rc\fd​e", "a  b", "a&nbsp;b", "a &nbsp; b",
  "<p>one</p><p>two</p>", "<p>one<p>two<p>three", "<p>a<div>b</div>c</p>", "<div>a<p>b</p>c</div>", "a<div></div>b",
  "<div><div><div>deep</div></div></div>", "<div>a</div><div>b</div>", "<div>a</div>\n\n<div>b</div>", "<span>a</span><span>b</span>",
  "<span>a </span><span> b</span>", "<b>bold</b> <i>it</i><u>u</u>", "x<br>y", "x<br/>y", "x<br />y", "x</br>y", "x<br><br><br>y",
  "<p>x<br></p>", "<p><br>x</p>", "<br>", "a<hr>b", "<hr/>", "<p>a</p><hr><p>b</p>", "long<wbr>word", "<wbr>",
  "<h1>Title</h1><p>text</p>", "<h2>sub title</h2>", "<h3>h3</h3>", "<h4>h4</h4>", "<h5>h5</h5>", "<h6>h6</h6>", "<h1>a <b>b</b> c</h1>",
  "<h1>straße ǆ ﬁ</h1>", "<h2>émile zola</h2>", "<h1>Σίσυφος</h1>", "<h1><a href=\"https://x.y\">link</a></h1>",
  "<a href=\"https://x.y\"><h1>link</h1></a>", "<a href=\"https://x.y\">https://x.y</a>", "<a href=\"https://x.y\">other</a>",
  "<a href=\"https://x.y\"></a>", "<a href=\"\">empty</a>", "<a>no href</a>", "<a href=\"#top\">anchor</a>", "<a href=\"#\">hash</a>",
  "<a href=\"mailto:a@b.c\">a@b.c</a>", "<a href=\"mailto:a@b.c\">mail me</a>", "<a href=\"MAILTO:a@b.c\">a@b.c</a>",
  "<a href=\"mailto:\">x</a>", "<a href=\"/relative/path\">rel</a>", "<a href=\"relative\">relative</a>", "<a href=\"tel:123\">call</a>",
  "<a href=\"https://x.y\"><img src=\"a.png\" alt=\"alt\"></a>", "<a href=\"https://x.y\"><img src=\"a.png\"> text</a>",
  "<a href=\"https://x.y\">two words</a>", "<a href=\"a b\">a b</a>", "<a href=\"ab\">a b</a>", "<a href=\"https://x.y\">x <b>y</b></a>",
  "see <a href=\"https://x.y\">here</a>.", "see<a href=\"https://x.y\">here</a>.", "<a href=\"https://x.y\"> spaced </a>",
  "<a href=\"https://x.y\"><p>block</p></a>", "<a href=\"https://x.y\"><pre>pre</pre></a>", "<a href=\"https://x.y\">A&amp;B</a>",
  "<a href=\"https://x.y/?a=1&amp;b=2\">q</a>", "<a href=\"https://x.y/?a=1&b=2\">q</a>", "<a href=\"https://x.y/?a=1&copy=2\">q</a>",
  "<a href=\"https://x.y/?a=1&copy;=2\">q</a>", "<a href='single'>s</a>", "<a href=unquoted>u</a>", "<a href=unq&amp;x>u</a>",
  "<a HREF=\"UPPER\">up</a>", "<A href=\"x\">X</A>", "<a href=\"x\" href=\"y\">dup</a>", "<a href=\"https://x.y\" data-skip-in-text=\"true\">skip</a>",
  "<div data-skip-in-text=\"true\">hidden</div>visible", "<div data-skip-in-text=true>hidden</div>", "<div data-skip-in-text=\"false\">shown</div>",
  "<div data-skip-in-text=\"TRUE\">shown</div>", "<div data-skip-in-text>shown</div>", "<span data-skip-in-text=\"true\">a</span>b",
  "<img src=\"x.png\" alt=\"alt text\">", "a<img src=x>b", "a <img src=x> b", "<img>",
  "<ul><li>one</li><li>two</li></ul>", "<ul><li>one<li>two</ul>", "<ul>\n  <li>one</li>\n  <li>two</li>\n</ul>", "<ul></ul>", "<ul> </ul>",
  "<ul><li></li></ul>", "<ul><li>a</li><li></li><li>c</li></ul>", "<ul><li>a<ul><li>b</li><li>c</li></ul></li><li>d</li></ul>",
  "<ul><li><ul><li>x</li></ul></li></ul>", "<ul><li>a<ol><li>b</li></ol></li></ul>", "<ul><li>line1<br>line2</li></ul>",
  "<ul><li><p>para</p></li><li>x</li></ul>", "<ul><!-- c --><li>a</li></ul>", "<ul>text<li>a</li></ul>", "<ul><p>p</p><li>a</li></ul>",
  "<ul> <li>a</li></ul>", "<ul>​<li>a</li></ul>", "<ul>﻿<li>a</li></ul>", "<ul><li>a</li>tail</ul>",
  "<ol><li>one</li><li>two</li></ol>", "<ol start=\"5\"><li>a</li><li>b</li></ol>", "<ol start=\"0\"><li>a</li></ol>",
  "<ol start=\"-2\"><li>a</li><li>b</li><li>c</li></ol>", "<ol start=\"2.5\"><li>a</li><li>b</li></ol>", "<ol start=\"abc\"><li>a</li><li>b</li></ol>",
  "<ol start=\" 7 \"><li>a</li></ol>", "<ol start=\"0x10\"><li>a</li></ol>", "<ol start=\"1e2\"><li>a</li></ol>", "<ol start=\"\"><li>a</li></ol>",
  "<ol start=\"9\"><li>a</li><li>b</li><li>c</li></ol>", "<ol start=\"1e21\"><li>a</li></ol>", "<ol start=\"Infinity\"><li>a</li></ol>",
  "<ol type=\"a\"><li>a</li><li>b</li></ol>", "<ol type=\"A\" start=\"26\"><li>z</li><li>aa</li></ol>", "<ol type=\"a\" start=\"702\"><li>a</li><li>b</li></ol>",
  "<ol type=\"i\"><li>a</li><li>b</li><li>c</li><li>d</li></ol>", "<ol type=\"I\" start=\"1994\"><li>a</li></ol>", "<ol type=\"I\" start=\"3999\"><li>a</li><li>b</li></ol>",
  "<ol type=\"i\" start=\"4\"><li>a</li><li>b</li><li>c</li><li>d</li><li>e</li><li>f</li></ol>", "<ol type=\"I\" start=\"-5\"><li>a</li></ol>",
  "<ol type=\"i\" start=\"5000\"><li>a</li></ol>", "<ol type=\"i\" start=\"10000\"><li>a</li></ol>", "<ol type=\"I\" start=\"abc\"><li>a</li></ol>",
  "<ol type=\"I\" start=\"1.5\"><li>a</li></ol>", "<ol type=\"x\"><li>a</li></ol>", "<ol type=\"a\" start=\"0\"><li>a</li><li>b</li></ol>",
  "<ol type=\"a\" start=\"-3\"><li>a</li></ol>", "<ol type=\"a\" start=\"abc\"><li>a</li></ol>", "<ol type=\"a\" start=\"2.5\"><li>a</li></ol>",
  "<ol><li>a</li><li>b</li><li>c</li><li>d</li><li>e</li><li>f</li><li>g</li><li>h</li><li>i</li><li>j</li></ol>",
  "<ul><li>x<ol><li>a</li><li>b</li></ol></li></ul>", "<ol><li>x<ol start=\"10\"><li>a</li></ol></li></ol>", "<li>orphan</li>", "<li>a<li>b",
  "<dl><dt>term</dt><dd>def</dd></dl>", "<dl><dt>a<dt>b<dd>c</dl>",
  "<table><tr><td>a</td><td>b</td></tr></table>", "<table><tr><td>a</td></tr><tr><td>b</td></tr></table>", "<table><tr><th>h</th></tr></table>",
  "x<table><tr><td>a</td></tr></table>y", "<table data-text-format=\"dataTable\"><tr><td>a</td><td>b</td></tr><tr><td>cc</td><td>d</td></tr></table>",
  "<table data-text-format=\"dataTable\"><thead><tr><th>name</th><th>value</th></tr></thead><tbody><tr><td>a</td><td>1</td></tr></tbody></table>",
  "<table data-text-format=\"dataTable\"><tr><td colspan=\"2\">wide</td></tr><tr><td>a</td><td>b</td></tr></table>",
  "<table data-text-format=\"dataTable\"><tr><td rowspan=\"2\">tall</td><td>a</td></tr><tr><td>b</td></tr></table>",
  "<table data-text-format=\"dataTable\"><tr><td>multi<br>line</td><td>x</td></tr><tr><td>y</td><td>z</td></tr></table>",
  "<table data-text-format=\"dataTable\"><tr><td rowspan=\"1.5\">a</td></tr></table>", "<table data-text-format=\"dataTable\"><tr><td colspan=\"-1\">a</td><td>b</td></tr></table>",
  "<table data-text-format=\"dataTable\"><tr><td colspan=\"1.5\">a</td></tr></table>", "<table data-text-format=\"dataTable\"><tr><td>a</td></tr><tr><td rowspan=\"-1\">b</td></tr></table>",
  "<table data-text-format=\"dataTable\"><tr><td colspan=\"0\">a</td><td colspan=\"abc\">b</td></tr></table>",
  "<table data-text-format=\"dataTable\"><tr><td colspan=\"3\">a</td></tr><tr><td>b</td></tr><tr></tr><tr><td>c</td><td>d</td><td>e</td><td>f</td></tr></table>",
  "<table data-text-format=\"dataTable\"><tr><td rowspan=\"3\">a</td><td colspan=\"2\">b</td></tr><tr><td colspan=\"2\" rowspan=\"2\">c</td></tr><tr></tr><tr><td>d</td></tr></table>",
  "<table data-text-format=\"dataTable\"><tr><td>é中文</td><td>😀x</td></tr><tr><td>1</td><td>2</td></tr></table>",
  "<table data-text-format=\"dataTable\"><tr><td></td><td>b</td></tr></table>", "<table data-text-format=\"dataTable\"></table>",
  "<table data-text-format=\"dataTable\"><tr><td>a<table data-text-format=\"dataTable\"><tr><td>in</td><td>ner</td></tr></table></td><td>b</td></tr></table>",
  "<table data-text-format=\"dataTable\"><center><tr><td>c</td></tr></center><tfoot><tr><td>f</td></tr></tfoot></table>",
  "<table data-text-format=\"dataTable\"><tr><td><p>para</p><p>two</p></td><td><ul><li>x</li></ul></td></tr></table>",
  "<div data-text-format=\"dataTable\"><tr><td>a</td></tr></div>", "<div data-text-format=\"dataTable\" data-skip-in-text=\"true\">both</div>",
  "<table data-text-format=\"datatable\"><tr><td>a</td></tr></table>", "<table data-text-format=\"dataTable\"><tr><th>h <b>b</b></th><td>d</td></tr></table>",
  "<table data-text-format=\"dataTable\"><tr><td>\n\na\n\n</td></tr></table>", "<table data-text-format=\"dataTable\"><tr><td><pre>\n x \n</pre></td></tr></table>",
  "<blockquote>quote</blockquote>", "<blockquote><p>a</p><p>b</p></blockquote>", "<blockquote>a<blockquote>b</blockquote>c</blockquote>",
  "x<blockquote></blockquote>y", "<blockquote><br><br>a<br><br></blockquote>",
  "<pre>  a\n  b  </pre>", "<pre>\nline</pre>", "<pre><b>bold</b>  x</pre>", "<pre>a<br>b</pre>", "<pre>a<p>b</p>c</pre>", "<pre>&lt;tag&gt;</pre>",
  "<h1><pre>up</pre></h1>", "<pre></pre>", "x<pre></pre>y", "<pre>a\r\nb</pre>",
  "&amp; &lt; &gt; &quot; &apos; &#39; &#x27; &copy; &euro; &hellip;", "&amp &lt &gt &copy &nbspx", "&notit; &notin; &noti;", "&ampx &amp;x",
  "&#65;&#x42;&#X43;&#0;&#128;&#150;&#xD800;&#x110000;&#99999999999;", "&#65 &#x42 &#;&#x;&#xg;", "&unknown; &; & &&amp;", "&", "&#", "&#x", "a&amp",
  "&acE; &NotEqualTilde; &fjlig;", "&Aacute &aacute; &AElig", "&#8203;a&#8203;", "&#x200b;&#x200B;", "a&#10;b", "a&#9;&#9;b",
  "<a href=\"&amp;&lt;&#65;&#x42;\">e</a>", "<a href=\"&amp\">e</a>", "<a href=\"&ampx\">e</a>", "<a href=\"&amp=\">e</a>", "<a href=\"&#65\">e</a>",
  "<a href=\"&copy=1\">e</a>", "<a href=\"x&notit;y\">e</a>", "<a href=&amp;>e</a>", "<a href='&lt;'>e</a>",
  "<p>unclosed", "<div>unclosed<span>more", "</p>stray", "</div>stray", "text</span>more", "<b><i>x</b></i>", "<p>a</b>b</p>",
  "<p><div>x</div></p>", "<p><ul><li>x</li></ul></p>", "<p>a<table><tr><td>b</td></tr></table>", "<p>a<h1>b</h1>", "<h1>a<h2>b</h2></h1>",
  "<select><option>a<option>b</select>", "<input value=\"x\">after", "<textarea>a <b>b</b> &amp;</textarea>", "<button>a<button>b</button>",
  "<table><tr><td>a<td>b<tr><td>c</table>", "<table><thead><tr><th>a<tbody><tr><td>b</table>",
  "<!-- comment -->visible", "a<!-- x -->b", "a <!-- x --> b", "<!---->x", "<!-->x", "<!--->x", "<!-- unterminated", "<![CDATA[data]]>after",
  "<![CDATA[unterminated", "<!DOCTYPE html><p>x</p>", "<!doctype html>x", "<?xml version=\"1.0\"?>x", "<!x>y", "<! >y", "</3>x", "</ x>y",
  "<script>var a = '<p>x</p>';</script>after", "<script>unterminated", "<style>p { color: red }</style>after", "<SCRIPT>x</SCRIPT>y",
  "<script>a</scriptx>b</script>c", "<script>a<</script>b", "<scripty>shown</scripty>", "<styles>shown</styles>", "<script/>shown",
  "<title>a &amp; b</title>", "<title>a<b>b</b></title>c", "<titlex>t</titlex>", "<body><title>t &amp;</title>x</body>",
  "<html><head><title>head title</title></head><body>body text</body></html>", "<html><body><p>x</p></body></html><p>after</p>",
  "<head>h</head>x", "<body>a</body><body>b</body>", "<div><body>inner</body></div>", "<html><body>a<body>b</body></body></html>",
  "<svg><text>svg text</text><path/>after</svg>", "<svg><title>t</title>x</svg>", "<math><mi>x</mi></math>", "<svg><foreignObject><p>p</p></foreignObject></svg>",
  "<svg><circle/><circle/>t</svg>", "<div/>after", "<span/>after", "<p/>after",
  "<", "<<", "a < b", "a <b c", "a<3", "<a /", "</a ", "</>x", "</", "<a", "<a href=\"x", "<a href=", "<!", "<!-", "<?", "<!--",
  "<a b c=d e='f' g=\"h\">x</a>", "<p id=a class=b>x</p>", "<p\nclass=\"x\"\n>x</p>", "<P>upper</P>", "<DIV>Upper</DIV>", "<Br>x", "<IMG SRC=x>y",
  "<constructor>x</constructor>", "<toString>x</toString>", "<__proto__>x", "<p __proto__=\"x\">y</p>", "<valueof>v</valueof>",
  "unicode: é à ü ñ 中文 日本語 😀 👩‍👩‍👧", "<p>😀</p><h1>ǅungla ﬀ</h1>", " line sep", "a　b", "a­b",
  "<div>  lots   of   spaces  </div>", "<div>\n\n\nnewlines\n\n\n</div>", "<span> </span>", "<div> </div>", "<p> </p>x", "x<p> </p>",
  "<div>a</div> <div>b</div>", "a <b> b </b> c", "a<b> </b>c", "<p>a</p> text <p>b</p>", "<div><p>a</p></div><div><p>b</p></div>",
  "<article>ar</article><aside>as</aside><footer>f</footer><form>fo</form><header>h</header><main>m</main><nav>n</nav><section>s</section>",
  "<center>c</center><font>f</font>", "<address>ad</address><figure>fi</figure>", "<details><summary>s</summary>d</details>",
);

// a small seeded prng keeps the fixture stable.
let seed = 0x2f6b1a3;
const rnd = () => {
  seed ^= seed << 13; seed >>>= 0;
  seed ^= seed >>> 17;
  seed ^= seed << 5; seed >>>= 0;
  return seed / 0x100000000;
};
const pick = (xs) => xs[Math.floor(rnd() * xs.length)];

const tags = ["p", "div", "span", "b", "i", "a", "ul", "ol", "li", "table", "tr", "td", "th", "thead", "tbody", "h1", "h2", "h4", "pre",
  "blockquote", "br", "hr", "wbr", "img", "section", "header", "footer", "article", "center", "script", "style", "title", "textarea",
  "svg", "dd", "dt", "dl", "option", "select", "em", "strong", "code", "body", "html", "head", "font", "button", "input", "caption"];
const words = ["hello", "world", "a", "Émile", "中文", "😀", "x-y", "https://e.x/p?q=1", "foo.bar", "UPPER", "straße", "ǆ", "123"];
const spaces = [" ", "  ", "\n", "\t", "\r\n", "\f", "​", " ", "&nbsp;", "", "", "", " \n "];
const entities = ["&amp;", "&lt;", "&gt;", "&amp", "&copy", "&notit;", "&#65;", "&#x263a;", "&#x263a", "&#0;", "&bogus;", "&", "&#150;", "&quot;"];
const hrefs = ["https://example.com", "mailto:me@x.y", "#frag", "", "/path", "rel", "https://example.com/?a=1&amp;b=2", "hello", "a&b"];
const attrs = () => {
  const out = [];
  const n = Math.floor(rnd() * 3);
  for (let i = 0; i < n; i++) {
    const kind = rnd();
    if (kind < 0.2) out.push(`href="${pick(hrefs)}"`);
    else if (kind < 0.3) out.push(`data-skip-in-text="${pick(["true", "false"])}"`);
    else if (kind < 0.4) out.push(`data-text-format="dataTable"`);
    else if (kind < 0.5) out.push(`start="${pick(["1", "3", "-1", "x", "12"])}"`);
    else if (kind < 0.6) out.push(`type="${pick(["a", "A", "i", "I", "1"])}"`);
    else if (kind < 0.7) out.push(`colspan="${pick(["1", "2", "3"])}"`);
    else if (kind < 0.8) out.push(`rowspan="${pick(["1", "2", "3"])}"`);
    else if (kind < 0.9) out.push(`style="color: red"`);
    else out.push(`class=${pick(["x", "'y z'", "\"w\""])}`);
  }
  return out.length ? " " + out.join(" ") : "";
};
const text = () => {
  let s = "";
  const n = 1 + Math.floor(rnd() * 3);
  for (let i = 0; i < n; i++) {
    s += pick(spaces);
    s += rnd() < 0.15 ? pick(entities) : pick(words);
  }
  return s + pick(spaces);
};
const fragment = (depth) => {
  let s = "";
  const n = 1 + Math.floor(rnd() * 4);
  for (let i = 0; i < n; i++) {
    const r = rnd();
    if (r < 0.3 || depth > 4) s += text();
    else if (r < 0.33) s += "<!-- c -->";
    else if (r < 0.36) s += `</${pick(tags)}>`;
    else {
      const tag = pick(tags);
      const close = rnd() < 0.85;
      s += `<${rnd() < 0.1 ? tag.toUpperCase() : tag}${attrs()}>${fragment(depth + 1)}${close ? `</${tag}>` : ""}`;
    }
  }
  return s;
};
for (let i = 0; i < 400; i++) add(fragment(0));

// structured random lists and tables.
for (let i = 0; i < 40; i++) {
  const ordered = rnd() < 0.5;
  const tag = ordered ? "ol" : "ul";
  let s = `<${tag}${ordered ? attrs() : ""}>`;
  const n = 1 + Math.floor(rnd() * 5);
  for (let j = 0; j < n; j++) s += `${pick(["", "\n  ", " "])}<li>${fragment(2)}${rnd() < 0.8 ? "</li>" : ""}`;
  add(s + `</${tag}>`);
}
for (let i = 0; i < 40; i++) {
  let s = `<table data-text-format="dataTable">`;
  const rows = 1 + Math.floor(rnd() * 4);
  for (let r = 0; r < rows; r++) {
    s += "<tr>";
    const cols = Math.floor(rnd() * 4);
    for (let c = 0; c < cols; c++) {
      const cell = rnd() < 0.2 ? "th" : "td";
      const span = rnd() < 0.2 ? ` colspan="${1 + Math.floor(rnd() * 3)}"` : rnd() < 0.2 ? ` rowspan="${1 + Math.floor(rnd() * 3)}"` : "";
      s += `<${cell}${span}>${fragment(3)}</${cell}>`;
    }
    s += "</tr>";
  }
  add(s + "</table>");
}

// custom email style templates.
add(
  "<p>Hi {displayName},</p><p>Welcome to <b>Noodle</b>! Your username is <code>{username}</code>.</p><p><a href=\"{baseUrl}\">{baseUrl}</a></p>",
  "<h1>Album {albumName}</h1><p>{senderName} shared an album with you.</p><ul><li>Open the app</li><li>Enjoy</li></ul>",
  "Plain text only\nwith newlines\n\nand paragraphs",
  "<div style=\"padding: 10px\"><table width=\"100%\"><tr><td><p>Row 1</p></td></tr><tr><td><p>Row 2</p></td></tr></table></div>",
);

writeFileSync(new URL("./cases.json", import.meta.url), JSON.stringify(cases));
console.log(cases.length);
