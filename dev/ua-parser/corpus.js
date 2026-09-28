// builds the user agent corpus: ua-parser-js 2.0.10 test data, common and app agents, edge cases and seeded mutations.
const fs = require('fs'), path = require('path');
const seen = new Set(), out = [];
const add = ua => { if (typeof ua === 'string' && !seen.has(ua)) { seen.add(ua); out.push(ua); } };

function walk(d) {
  for (const f of fs.readdirSync(d).sort()) {
    const p = path.join(d, f);
    if (fs.statSync(p).isDirectory()) walk(p);
    else if (p.endsWith('.json')) for (const t of JSON.parse(fs.readFileSync(p))) add(t.ua);
  }
}
walk('uap-repo/test/data/ua');
for (const l of fs.readFileSync('uap-repo/test/unit/cli/input.txt', 'utf8').split('\n')) if (l) add(l);
const repo = out.length;

const common = [
  'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36',
  'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36',
  'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36 Edg/140.0.0.0',
  'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36 OPR/122.0.0.0',
  'Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:143.0) Gecko/20100101 Firefox/143.0',
  'Mozilla/5.0 (X11; Linux x86_64; rv:143.0) Gecko/20100101 Firefox/143.0',
  'Mozilla/5.0 (X11; Ubuntu; Linux x86_64; rv:143.0) Gecko/20100101 Firefox/143.0',
  'Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36',
  'Mozilla/5.0 (X11; CrOS x86_64 14541.0.0) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36',
  'Mozilla/5.0 (Macintosh; Intel Mac OS X 10.15; rv:143.0) Gecko/20100101 Firefox/143.0',
  'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15',
  'Mozilla/5.0 (iPhone; CPU iPhone OS 18_6 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.6 Mobile/15E148 Safari/604.1',
  'Mozilla/5.0 (iPhone; CPU iPhone OS 18_6 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Mobile/15E148 Safari/604.1',
  'Mozilla/5.0 (iPad; CPU OS 18_6 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.6 Mobile/15E148 Safari/604.1',
  'Mozilla/5.0 (iPhone; CPU iPhone OS 18_6 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) CriOS/140.0.7339.101 Mobile/15E148 Safari/604.1',
  'Mozilla/5.0 (iPhone; CPU iPhone OS 18_6 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) FxiOS/143.0 Mobile/15E148 Safari/605.1.15',
  'Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Mobile Safari/537.36',
  'Mozilla/5.0 (Linux; Android 14; SM-S918B) AppleWebKit/537.36 (KHTML, like Gecko) SamsungBrowser/28.0 Chrome/130.0.0.0 Mobile Safari/537.36',
  'Mozilla/5.0 (Android 14; Mobile; rv:143.0) Gecko/143.0 Firefox/143.0',
  'Mozilla/5.0 (Linux; Android 14; Pixel 8 Build/AP2A.240805.005; wv) AppleWebKit/537.36 (KHTML, like Gecko) Version/4.0 Chrome/140.0.0.0 Mobile Safari/537.36',
  'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) HeadlessChrome/140.0.0.0 Safari/537.36',
  'Mozilla/5.0 (compatible; Googlebot/2.1; +http://www.google.com/bot.html)',
  'Mozilla/5.0 AppleWebKit/537.36 (KHTML, like Gecko; compatible; bingbot/2.0; +http://www.bing.com/bingbot.htm) Chrome/116.0.1938.76 Safari/537.36',
  'Mozilla/5.0 (compatible; GPTBot/1.2; +https://openai.com/gptbot)',
  'Mozilla/5.0 AppleWebKit/537.36 (KHTML, like Gecko; compatible; ClaudeBot/1.0; +claudebot@anthropic.com)',
  'facebookexternalhit/1.1 (+http://www.facebook.com/externalhit_uatext.php)',
  'Twitterbot/1.0', 'Slackbot-LinkExpanding 1.0 (+https://api.slack.com/robots)', 'Discordbot/2.0',
  'WhatsApp/2.23.20.0', 'TelegramBot (like TwitterBot)',
  'curl/8.7.1', 'Wget/1.21.4', 'PostmanRuntime/7.39.0', 'python-requests/2.32.3', 'axios/1.7.7', 'node-fetch/1.0',
  'Go-http-client/1.1', 'okhttp/4.12.0', 'Java/17.0.2', 'insomnia/2023.5.8', 'HTTPie/3.2.2', 'undici', 'node',
  'Dart/3.5 (dart:io)', 'Dart/2.19 (dart:io)', 'Dart/3.9 (dart:io)',
  'immich-ios/1.2.3', 'immich-android/1.2.3', 'immich-unknown/1.2.3', 'immich-ios/', 'immich-android/2.0.1 build 3',
  'Immich_Android_1.2.3', 'Immich_iOS_1.2.3', 'Immich_Unknown_1.2.3', 'Immich_iOS_', 'immich-IOS/1.0', 'Immich_ios_1.0',
  ' immich-ios/1.0', 'immich-ios/1.0 ', 'immich-ios/1 x', 'immich-ios/1\u0085x', 'immich-ios/1\rx', 'immich-ios/1\nx',
  'immich-web', 'Immich', 'immich-cli/2.2.3', 'Noodle Gallery', 'Immich/1.0 CFNetwork/1498.700.2 Darwin/23.6.0',
  'Mozilla/5.0 (Linux; Android 14; 2201116SG) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Mobile Safari/537.36',
  'Mozilla/5.0 (Linux; Android 13; SM-X700) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36',
  'Mozilla/5.0 (SMART-TV; Linux; Tizen 8.0) AppleWebKit/537.36 (KHTML, like Gecko) 120.0.6099.5/8.0 TV Safari/537.36',
  'Mozilla/5.0 (PlayStation; PlayStation 5/2.26) AppleWebKit/605.1.15 (KHTML, like Gecko)',
  'Mozilla/5.0 (Nintendo Switch; WifiWebAuthApplet) AppleWebKit/606.4 (KHTML, like Gecko) NF/6.0.1.15.4 NintendoBrowser/5.1.0.20393',
  'Mozilla/5.0 (X11; Linux x86_64; Quest 3) AppleWebKit/537.36 (KHTML, like Gecko) OculusBrowser/35.0 Chrome/128.0.0.0 VR Safari/537.36',
  'Mozilla/5.0 (Windows NT 6.1; Trident/7.0; rv:11.0) like Gecko', 'Mozilla/4.0 (compatible; MSIE 6.0; Windows NT 5.1)',
  '', ' ', '   ', '\t', '\n', ' ', '﻿', ' ', '\u0085', '?', 'undefined', 'null', 'Mozilla', 'Mozilla/5.0',
  'Mozilla/5.0 (Linux; Android 14; mobile) AppleWebKit', 'Mozilla/5.0 (Linux; Android 14; tablet) AppleWebKit',
  'Mozilla/5.0 (Linux; Android 14; MOBILE Build/1)', 'Mozilla/5.0 (Linux; U; Android 4.0; en-us; Mobile Build/1)',
  'Mozilla/5.0 (Linux; Android 9; KFTRWI) AppleWebKit/537.36 (KHTML, like Gecko) Silk/131.3.5 like Chrome/131.0.6778.260 Safari/537.36',
  'Mozilla/5.0 (Linux; Android 10; T-Mobile REVVL 5G) AppleWebKit/537.36', 'Mozilla/5.0 (Linux; Android 10; T-Mobile REVVL tab) AppleWebKit/537.36',
  'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36 Avast/140.0.0.0',
  'Mozilla/5.0 (Windows NT 10.0) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140 Safari/537.36 AVG/1.0 NNNN',
  'Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 Zalo iOS/1.0', 'Mozilla/5.0 (Windows Phone 10.0; Android 6.0.1) Edge/15',
  'Opera/9.80 (Windows NT 6.1) Presto/2.12 Version/12.16', 'Mozilla/5.0 (Symbian/3; Series60/5.2 NokiaN8-00/012.002)',
  'Mozilla/5.0 (Linux; Android 14; Pixel 8) éèê AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Mobile Safari/537.36',
  'Mozilla/5.0 (Kindle; ſafari) Firefox/1', 'MOZILLA/5.0 (WINDOWS NT 10.0; WIN64; X64) CHROME/140.0 SAFARI/537.36',
  'mozilla/5.0 (iphone; cpu iphone os 18_6 like mac os x) applewebkit/605.1.15 version/18.6 mobile/15e148 safari/604.1',
  'Mozilla/5.0 (Linux; Android 14; Ｐｉｘｅｌ) Chrome/140 😀 Mobile',
  'itel mobile', 'Mozilla/5.0 (Linux; Android 10; itel MOBILE Build/1)', 'itel P10001L', 'itel w7001', 'itel x5', 'itel ?',
  'Mozilla/5.0 (Linux; Android 10; REVVL tab) Chrome', 'Mozilla/5.0 (Linux; Android 10; TMRVtb4g) Chrome',
  'Mozilla/5.0 (Linux; Android 10; Foo Build/1) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/99 VR Safari/537.36',
  'Mozilla/5.0 (Linux; Android 10; Foo Build/1) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/99 5 Safari/537.36',
  'Mozilla/5.0 (Linux; Android 10; Foo Build/1) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/99 Mobile Safari/537.36',
];
common.forEach(add);
add(' '.repeat(10) + common[0]);
add('\t\n ﻿　' + common[1]);
add('x'.repeat(480) + ' Chrome/140.0 Safari/537.36');
add('x'.repeat(495) + ' Firefox/143.0');
add('Mozilla/5.0 (Windows NT 10.0) ' + 'a'.repeat(460) + ' Edg/140.0');
add('Mozilla/5.0 (Windows NT 10.0) ' + 'a'.repeat(600) + ' Edg/140.0');
add(' '.repeat(600) + common[0]);
add('a'.repeat(499) + '😀 iPhone');
add('Mozilla/5.0 (Linux; Android 14) ' + 'Mobile '.repeat(80));
const curated = out.length - repo;

// seeded mutations of what we have so far.
let seed = 12345;
const rand = n => { seed = (seed + 0x6d2b79f5) | 0; let t = Math.imul(seed ^ (seed >>> 15), 1 | seed); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return (((t ^ (t >>> 14)) >>> 0) % n); };
const base = out.slice(), pick = () => base[rand(base.length)];
const spaces = [' ', '\t', '\n', ' ', '﻿', ' ', '\u0085', '　', '\u000b', ' '];
const extra = ['é', 'ß', 'µ', 'ÿ', '\u0085', ' ', 'İ', 'ı', 'K', 'ſ', 'Σ', 'ς', '_', '-', '/', ';', ')', '(', ' ', '.', '1', 'x'];
const tokens = []; for (const ua of base) for (const t of ua.split(/(?=[ ;()\/])/)) if (t.length < 40) tokens.push(t);
const mutations = [
  ua => ua.toUpperCase(), ua => ua.toLowerCase(),
  ua => [...ua].map(c => rand(3) ? c : (c === c.toLowerCase() ? c.toUpperCase() : c.toLowerCase())).join(''),
  ua => ua.slice(0, rand(ua.length + 1)), ua => ua.slice(rand(ua.length + 1)),
  ua => spaces[rand(spaces.length)].repeat(1 + rand(3)) + ua,
  ua => 'z'.repeat(Math.max(0, 500 - rand(ua.length + 1))) + ua,
  ua => { const b = pick(); return ua.slice(0, rand(ua.length + 1)) + b.slice(rand(b.length + 1)); },
  ua => { const i = rand(ua.length + 1); return ua.slice(0, i) + extra[rand(extra.length)] + ua.slice(i); },
  ua => { const i = rand(ua.length + 1); return ua.slice(0, i) + ua.slice(i + 1 + rand(4)); },
  ua => ua.replace(/ /g, [' ', '_', '-', ';', ' ', '  '][rand(6)]),
  ua => { const n = 3 + rand(8); let s = ''; for (let i = 0; i < n; i++) s += tokens[rand(tokens.length)]; return s; },
  ua => ua.replace(/\d+/g, m => String(rand(10 ** Math.min(m.length + 1, 6)))),
];
for (let i = 0; i < 3500; i++) {
  let ua = pick();
  for (let j = 1 + rand(2); j > 0; j--) ua = mutations[rand(mutations.length)](ua);
  add(ua);
}
const mutated = out.length - repo - curated;

// token soup from the literal fragments of the regex tables, to reach the rarer rules.
const d = require('./regexes.json');
const words = new Set();
for (const k in d) for (const g of d[k]) for (const r of g.regexes) for (const w of r.re.replace(/\\[dwsb]/g, ' ').split(/[^a-zA-Z0-9 \-_.]+/)) if (w.trim().length >= 2) words.add(w.trim());
const W = [...words];
const seps = [' ', '/', ';', '; ', '-', '_', '(', ')', ') ', ' (', '.', ':', ',', ' build/', ' Build/', '; wv)', ' bui', '\u00a0', '+'];
const pre = ['', 'Mozilla/5.0 (', 'Mozilla/5.0 (Linux; Android 10; ', 'Mozilla/5.0 (Linux; U; Android 4.4; en-us; ', 'Mozilla/5.0 (Windows NT 10.0; ', 'Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) ', 'Mozilla/5.0 (X11; ', 'Dalvik/2.1.0 (Linux; U; Android 9; '];
const post = ['Chrome/120.0 Mobile Safari/537.36', 'Version/4.0 Safari/534', 'Gecko/20100101 Firefox/120.0', 'like Gecko', 'AppleWebKit/537.36 (KHTML, like Gecko) Chrome/99 Safari/537.36', ') TV', ' Mobile'];
for (let i = 0; i < 2500; i++) {
  let s = pre[rand(pre.length)];
  for (let n = 1 + rand(6); n > 0; n--) {
    let w = W[rand(W.length)];
    if (rand(3) === 0) w = w.toUpperCase(); else if (rand(3) === 0) w = w[0].toUpperCase() + w.slice(1);
    s += w + (rand(2) ? String(rand(10000)) : '') + seps[rand(seps.length)];
  }
  if (rand(2)) s += post[rand(post.length)];
  add(s);
}
fs.writeFileSync(process.argv[2], JSON.stringify(out));
console.error(`repo ${repo}, curated ${curated}, mutated ${mutated}, soup ${out.length - repo - curated - mutated}, total ${out.length}`);
