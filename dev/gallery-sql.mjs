// prints the sql gallery's kysely repositories build, without a database.
// usage (on the gallery container): node gallery-sql.mjs <repository file> <class> <method> '<json args>'
import { DummyDriver, Kysely, PostgresAdapter, PostgresIntrospector, PostgresQueryCompiler } from "/opt/immich/app/node_modules/kysely/dist/index.js";

const [file, name, method, args = "[]"] = process.argv.slice(2);
const queries = [];
const db = new Kysely({
  dialect: {
    createAdapter: () => new PostgresAdapter(),
    createDriver: () => new DummyDriver(),
    createIntrospector: (db) => new PostgresIntrospector(db),
    createQueryCompiler: () => new PostgresQueryCompiler(),
  },
  log: (event) => queries.push(event.query),
});

const module = await import(`/opt/immich/app/dist/repositories/${file}.repository.js`);
// constructor arguments after the database, like a logger, get an object that ignores every call.
const stub = new Proxy(function () {}, { get: () => stub, apply: () => stub });
const repository = new module[name](db, stub, stub, stub);
try {
  const result = repository[method](...JSON.parse(args));
  if (result && typeof result.then === "function") await result;
  else if (result && typeof result[Symbol.asyncIterator] === "function") for await (const _ of result);
} catch (error) {
  console.error(`# ${error.message}`);
}
for (const query of queries) {
  console.log(`${query.sql};`);
  console.log(`-- params: ${JSON.stringify(query.parameters)}`);
}
