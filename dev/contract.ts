// the api contract of gallery: response schemas from its openapi document, and its
// request schemas rebuilt with the zod version it ships, to predict validation errors.

import Ajv from "ajv";
import addFormats from "ajv-formats";
import { z } from "zod";

import spec from "./gallery-openapi.json" with { type: "json" };

// openapi 3.0 allows `nullable` next to `allOf`, json schema spells it as a union.
function normalize(node: unknown): unknown {
  if (Array.isArray(node)) return node.map(normalize);
  if (!node || typeof node !== "object") return node;
  const { nullable, ...rest } = node as Record<string, unknown>;
  const schema = Object.fromEntries(Object.entries(rest).map(([key, value]) => [key, normalize(value)]));
  if (nullable === true && !("type" in schema)) return { anyOf: [schema, { type: "null" }] };
  return nullable === undefined ? schema : { ...schema, nullable };
}

const ajv = new Ajv({ strict: false, allErrors: true });
addFormats(ajv);
ajv.addSchema(normalize(spec) as object, "spec");

type Operation = { responses: Record<string, { content?: Record<string, { schema: unknown }> }> };

const routes = Object.entries(spec.paths as Record<string, Record<string, Operation>>).map(([path, methods]) => ({
  pattern: new RegExp(`^${path.replace(/\{[^}]+\}/g, "[^/]+")}$`),
  path,
  methods,
}));

// checks a successful response against the documented status and schema.
export function checkResponse(method: string, path: string, status: number, body: string): string | undefined {
  if (status >= 300) return;
  const pathname = path.split("?")[0];
  const route = routes.find((r) => r.pattern.test(pathname));
  const operation = route?.methods[method.toLowerCase()];
  if (!route || !operation) return `${method} ${pathname} is not in the gallery api`;

  const response = operation.responses[String(status)];
  if (!response) return `${method} ${route.path} documents ${Object.keys(operation.responses)}, got ${status}`;

  if (!response.content) return body ? `${method} ${route.path} ${status} should have no body` : undefined;
  const schema = response.content["application/json"]?.schema;
  if (!schema) return;

  const scoped = JSON.parse(JSON.stringify(normalize(schema)).replaceAll('"#/components/', '"spec#/components/'));
  const validate = ajv.compile(scoped);
  if (!validate(JSON.parse(body))) return `${method} ${route.path} ${status}: ${ajv.errorsText(validate.errors)}`;
}

// request schemas of the implemented routes, as declared by gallery.
const unicodeEmail =
  /^[\p{L}\p{M}\p{N}.!#$%&'*+/=?^_`{|}~-]+@[\p{L}\p{N}](?:[\p{L}\p{M}\p{N}-]{0,61}[\p{L}\p{M}\p{N}])?(?:\.[\p{L}\p{N}](?:[\p{L}\p{M}\p{N}-]{0,61}[\p{L}\p{M}\p{N}])?)*$/u;
const toEmail = z
  .email({ pattern: unicodeEmail, error: (iss) => `Invalid input: expected email, received ${typeof iss.input}` })
  .transform((value) => value.toLowerCase());
const pinCode = z.string().regex(/^\d{6}$/);
const permission = z.enum((spec.components.schemas.Permission as { enum: [string, ...string[]] }).enum);
const pinCodeReset = z.object({ pinCode: pinCode.optional(), password: z.string().optional() });

export const schemas = {
  login: z.object({ email: toEmail, password: z.string() }),
  signUp: z.object({ email: toEmail, password: z.string(), name: z.string() }),
  changePassword: z.object({
    password: z.string(),
    newPassword: z.string().min(8),
    invalidateSessions: z.boolean().default(false).optional(),
  }),
  pinCodeSetup: z.object({ pinCode }),
  pinCodeReset,
  pinCodeChange: pinCodeReset.extend({ newPinCode: pinCode }),
  oauthCallback: z.object({ url: z.string().min(1), state: z.string().optional(), codeVerifier: z.string().optional() }),
  oauthConfig: z.object({ redirectUri: z.string(), state: z.string().optional(), codeChallenge: z.string().optional() }),
  sessionCreate: z.object({
    duration: z.int().min(1).optional(),
    deviceType: z.string().optional(),
    deviceOS: z.string().optional(),
  }),
  sessionUpdate: z.object({ isPendingSyncReset: z.boolean().optional() }),
  apiKeyCreate: z.object({ name: z.string().optional(), permissions: z.array(permission).min(1) }),
  apiKeyUpdate: z.object({ name: z.string().optional(), permissions: z.array(permission).min(1).optional() }),
  uuidParam: z.object({ id: z.uuidv4() }),
};

// the exact body gallery sends when `input` fails `schema`.
export function validationBody(schema: z.ZodType, input: unknown): string {
  const result = schema.safeParse(input);
  if (result.success) throw new Error(`expected ${JSON.stringify(input)} to fail validation`);
  return JSON.stringify({ message: "Validation failed", errors: result.error.issues });
}
