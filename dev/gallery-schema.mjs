// dumps a compiled gallery zod dto as json for imora's schema interpreter. run in gallery's image through dev/gallery-node.sh:
// gallery-schema.mjs            the admin config schema and defaults (`crates/imora-core/src/system_config/gallery.json`)
// gallery-schema.mjs <file> <class>   any other dto, like `user-preferences UserPreferencesUpdateDto`
const [file, name] = process.argv.slice(2);

function check(c) {
  const d = c._zod.def;
  const out = { check: d.check };
  for (const key of ["value", "inclusive", "format", "minimum", "maximum", "pattern", "abort"]) {
    if (d[key] !== undefined) out[key] = d[key] instanceof RegExp ? d[key].toString() : d[key];
  }
  if (d.check === "custom") {
    // refinements carry a fixed message, superRefine (the cron check) builds its own.
    out.kind = d.fn ? (String(d.fn).includes("new Set") ? "unique_names" : "empty_or_url") : "cron";
    if (typeof d.error === "function") out.message = d.error({});
  }
  return out;
}

function walk(schema) {
  const d = schema._zod.def;
  const node = { type: d.type };
  if (d.checks?.length) node.checks = d.checks.map(check);
  if (d.coerce) node.coerce = true;
  if (d.error) node.message = d.error({ input: "" }).replace("received string", "received <type>");
  switch (d.type) {
    case "object":
      node.shape = Object.fromEntries(Object.entries(d.shape).map(([k, v]) => [k, walk(v)]));
      if (d.catchall) node.catchall = walk(d.catchall);
      break;
    case "array":
      node.element = walk(d.element);
      break;
    case "record":
      node.key = walk(d.keyType);
      node.value = walk(d.valueType);
      break;
    case "enum": {
      // zod's `getEnumValues`: numeric typescript enums drop their reverse mapped names.
      const numeric = Object.values(d.entries).filter((v) => typeof v === "number");
      node.values = Object.entries(d.entries).filter(([k]) => numeric.indexOf(+k) === -1).map(([, v]) => v);
      break;
    }
    case "literal":
      node.values = d.values;
      break;
    case "optional":
    case "nullable":
    case "nonoptional":
    case "readonly":
    case "catch":
      node.inner = walk(d.innerType);
      break;
    case "default":
    case "prefault":
      node.inner = walk(d.innerType);
      node.default = typeof d.defaultValue === "function" ? d.defaultValue() : d.defaultValue;
      break;
    case "pipe":
      node.in = walk(d.in);
      node.out = walk(d.out);
      break;
    case "transform":
      // both transforms turn the strings "true" and "false" into booleans and pass anything else.
      node.kind = "stringbool";
      break;
    case "union":
      node.options = d.options.map(walk);
      break;
    case "string":
      if (schema._zod.def.format) node.format = schema._zod.def.format;
      if (schema._zod.def.pattern) node.pattern = String(schema._zod.def.pattern);
      break;
    case "number":
      if (schema._zod.def.format) node.format = schema._zod.def.format;
      break;
  }
  return node;
}

if (file) {
  const module = await import(`/usr/src/app/server/dist/dtos/${file}.dto.js`);
  console.log(JSON.stringify(walk(module[name].schema)));
} else {
  const { AdminConfigDto, defaults } = await import("/usr/src/app/server/dist/dtos/config.dto.js");
  console.log(JSON.stringify({ schema: walk(AdminConfigDto.schema), defaults }));
}
