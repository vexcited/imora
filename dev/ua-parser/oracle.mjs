// reads a json array of user agents on stdin, prints [ua, browser.name, device.type, os.name, appVersion] rows.
// usage: node oracle.mjs <ua-parser.mjs path> <request.js path or empty>
const [parserPath, requestPath] = process.argv.slice(2);
const { UAParser } = await import(parserPath);
const request = requestPath ? await import(requestPath) : null;
const getAppVersionFromUA = request ? request.getAppVersionFromUA : (ua) =>
  ua.match(/^immich-(?:android|ios|unknown)\/(?<appVersion>.+)$/)?.groups?.appVersion ??
  ua.match(/^Immich_(?:Android|iOS|Unknown)_(?<appVersion>.+)$/)?.groups?.appVersion ?? null;
let input = '';
for await (const chunk of process.stdin) input += chunk;
const rows = JSON.parse(input).map((ua) => {
  const r = UAParser(ua);
  const row = [ua, r.browser.name ?? null, r.device.type ?? null, r.os.name ?? null, getAppVersionFromUA(ua)];
  if (request) {
    const d = request.getUserAgentDetails({ 'user-agent': ua });
    if (d.deviceType !== (r.browser.name || r.device.type || '') || d.deviceOS !== (r.os.name || '') || d.appVersion !== row[4])
      throw new Error('getUserAgentDetails disagrees for ' + JSON.stringify(ua));
  }
  return row;
});
process.stdout.write(JSON.stringify(rows));
