// renders gallery's email templates with marker values, the goldens imora fills in.
// usage (on the gallery container): node gallery-emails.mjs > emails.json
const { EmailRepository } = await import("/opt/immich/app/dist/repositories/email.repository.js");
const stub = new Proxy(function () {}, { get: () => stub, apply: () => stub });
const repository = new EmailRepository(stub);

// markers are plain letters, so react escapes them to themselves.
const m = (name) => `IMORAMARK${name}END`;
const CUSTOM = m("custom");
const cases = {
  "test": ["test", { baseUrl: m("baseUrl"), displayName: m("displayName") }, ""],
  "test.custom": ["test", { baseUrl: m("baseUrl"), displayName: m("displayName") }, CUSTOM],
  "welcome": ["welcome", { baseUrl: m("baseUrl"), displayName: m("displayName"), username: m("username"), password: m("password") }, ""],
  "welcome.nopassword": ["welcome", { baseUrl: m("baseUrl"), displayName: m("displayName"), username: m("username") }, ""],
  "welcome.custom": ["welcome", { baseUrl: m("baseUrl"), displayName: m("displayName"), username: m("username"), password: m("password") }, CUSTOM],
};
for (const name of ["album-invite", "album-update"]) {
  const data = { baseUrl: m("baseUrl"), albumId: m("albumId"), albumName: m("albumName"), recipientName: m("recipientName") };
  if (name === "album-invite") data.senderName = m("senderName");
  cases[`${name}.cid`] = [name, { ...data, cid: m("cid") }, ""];
  cases[name] = [name, data, ""];
  cases[`${name}.custom.cid`] = [name, { ...data, cid: m("cid") }, CUSTOM];
  cases[`${name}.custom`] = [name, data, CUSTOM];
}
const out = {};
for (const [key, [template, data, customTemplate]] of Object.entries(cases)) {
  // imora converts its own html to text, only the html is a golden.
  const { html } = await repository.renderEmail({ template, data, customTemplate });
  out[key] = { html };
}
console.log(JSON.stringify(out));
