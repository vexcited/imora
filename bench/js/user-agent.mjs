// gallery's `getUserAgentDetails` (src/utils/request.ts) over ua-parser-js 2.0.10.
import { readFileSync } from 'node:fs';
import { gunzipSync } from 'node:zlib';
import { UAParser } from 'ua-parser-js';
import { bench } from './harness.mjs';

const getAppVersionFromUA = (ua) =>
  ua.match(/^immich-(?:android|ios|unknown)\/(?<appVersion>.+)$/)?.groups?.appVersion ??
  ua.match(/^Immich_(?:Android|iOS|Unknown)_(?<appVersion>.+)$/)?.groups?.appVersion ??
  null;

const getUserAgentDetails = (headers) => {
  const userAgent = UAParser(headers['user-agent']);
  const appVersion = getAppVersionFromUA(headers['user-agent'] ?? '');
  return {
    deviceType: userAgent.browser.name || userAgent.device.type || headers['devicemodel'] || '',
    deviceOS: userAgent.os.name || headers['devicetype'] || '',
    appVersion,
  };
};

const gz = readFileSync(new URL('../../crates/imora-user-agent/src/cases.json.gz', import.meta.url));
// the agents a header can carry (every utf-8 byte a tab, printable ascii or above 0x7f), as node
// reads them, latin1.
const agents = JSON.parse(gunzipSync(gz))
  .map((c) => c[0])
  .filter((a) => typeof a === 'string')
  .map((a) => Buffer.from(a, 'utf8'))
  .filter((b) => b.every((x) => x === 9 || (x >= 32 && x !== 127)))
  .map((b) => b.toString('latin1'));
const headers = agents.map((a) => ({ 'user-agent': a }));
const chrome = headers.find((h) => h['user-agent'].includes('Chrome/') && h['user-agent'].includes('Mac OS X'));
bench('imora-user-agent', 'one chrome agent', () => getUserAgentDetails(chrome));
bench('imora-user-agent', `${headers.length} corpus agents`, () => {
  let n = 0;
  for (const h of headers) n += getUserAgentDetails(h).deviceType.length;
  return n;
});
