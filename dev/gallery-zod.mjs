// prints what gallery's compiled zod dto answers for an input, the reference for imora's validators.
// usage: dev/gallery-zod.sh <dto file> <class> '<json input>'
const [file, name, input] = process.argv.slice(2);
const module = await import(file.endsWith(".js") ? `/usr/src/app/server/dist/${file}` : `/usr/src/app/server/dist/dtos/${file}.dto.js`);
const result = module[name].schema.safeParse(input === undefined ? undefined : JSON.parse(input));
console.log(
  result.success
    ? `ok ${JSON.stringify(result.data)}`
    : JSON.stringify({ message: "Validation failed", errors: result.error.issues }),
);
