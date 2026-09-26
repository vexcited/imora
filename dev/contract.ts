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

const stringToBool = z.stringbool({ truthy: ["true"], falsy: ["false"], case: "sensitive" });
const specEnum = (name: string) => z.enum((spec.components.schemas as any)[name].enum as [string, ...string[]]);
const toArray = (v: unknown) => (v === undefined ? undefined : Array.isArray(v) ? v : [v]);
const uuidPattern = "[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}";
const boundedText = () =>
  z.string().refine((value) => [...value].length <= 200, { error: "Filter must be at most 200 characters" });
const bbox = z
  .string()
  .transform((value, ctx) => {
    const parts = value.split(",");
    if (parts.length !== 4) {
      ctx.issues.push({ code: "custom", message: "bbox must have 4 comma-separated numbers: west,south,east,north", input: value });
      return z.NEVER;
    }
    const [west, south, east, north] = parts.map(Number);
    if ([west, south, east, north].some((part) => Number.isNaN(part))) {
      ctx.issues.push({ code: "custom", message: "bbox parts must be valid numbers", input: value });
      return z.NEVER;
    }
    return { west, south, east, north };
  })
  .pipe(
    z
      .object({
        west: z.number().min(-180).max(180),
        south: z.number().min(-90).max(90),
        east: z.number().min(-180).max(180),
        north: z.number().min(-90).max(90),
      })
      .refine(({ north, south }) => north >= south, {
        path: ["north"],
        error: "North latitude must be greater than or equal to south latitude",
      }),
  );

const timeBucketQuery = z.object({
  bucketSize: specEnum("TimeBucketSize").optional().default("month"),
  userId: z.uuidv4().optional(),
  albumId: z.uuidv4().optional(),
  personId: z.uuidv4().optional(),
  tagId: z.uuidv4().optional(),
  isFavorite: stringToBool.optional(),
  isNotInAlbum: stringToBool.optional(),
  isInAlbum: stringToBool.optional(),
  isTrashed: stringToBool.optional(),
  withStacked: stringToBool.optional(),
  withPartners: stringToBool.optional(),
  withSharedSpaces: stringToBool.optional(),
  spaceId: z.uuidv4().optional(),
  spacePersonId: z.uuidv4().optional(),
  personIds: z
    .preprocess(toArray, z.array(z.string().regex(new RegExp(`^(?:${uuidPattern}|person:${uuidPattern}|space-person:${uuidPattern})$`))))
    .optional(),
  spacePersonIds: z.preprocess(toArray, z.array(z.uuidv4())).optional(),
  tagIds: z.preprocess(toArray, z.array(z.uuidv4())).optional(),
  city: z.string().optional(),
  country: z.string().optional(),
  make: z.string().optional(),
  model: z.string().optional(),
  lensModel: z.string().optional(),
  state: z.string().optional(),
  ownerId: z.uuidv4().optional(),
  originalFileName: boundedText().optional(),
  description: boundedText().optional(),
  ocr: boundedText().optional(),
  rating: z.coerce.number().int().min(1).max(5).optional(),
  type: specEnum("AssetTypeEnum").optional(),
  takenAfter: z.string().optional(),
  takenBefore: z.string().optional(),
  order: specEnum("AssetOrder").optional(),
  orderBy: specEnum("AssetOrderBy").optional(),
  visibility: specEnum("AssetVisibility").optional(),
  withCoordinates: stringToBool.optional(),
  key: z.string().optional(),
  slug: z.string().optional(),
  bbox: bbox.optional(),
});

const albumUserRole = specEnum("AlbumUserRole");
const isoDatetime = z.iso.datetime({
  error: (iss) => `Invalid input: expected ISO 8601 datetime string, received ${typeof iss.input}`,
  offset: true,
});
const albumDescription = z
  .string()
  .nullable()
  .transform((value) => (value === "" ? null : value))
  .optional();
const reactionType = specEnum("ReactionType");

const updateAssetBase = z
  .object({
    isFavorite: z.boolean().optional(),
    visibility: specEnum("AssetVisibility").optional(),
    dateTimeOriginal: z.string().optional(),
    latitude: z.number().min(-90).max(90).optional(),
    longitude: z.number().min(-180).max(180).optional(),
    rating: z
      .int()
      .min(-1)
      .max(5)
      .nullish()
      .refine((v) => v !== 0, {
        error: "Rating must be -1 (rejected), 1–5 (starred), or null (unrated); 0 is not valid",
      }),
    description: z.string().optional(),
  })
  .refine(
    (data) =>
      (data.latitude === undefined && data.longitude === undefined) ||
      (data.latitude !== undefined && data.longitude !== undefined),
    { message: "Latitude and longitude must be provided together" },
  );
const assetBulkUpdateBase = updateAssetBase.extend({
  ids: z.array(z.uuidv4()),
  duplicateId: z.string().nullish(),
  dateTimeRelative: z.int().optional(),
  timeZone: z.string().optional(),
});

export const schemas = {
  createAlbum: z.object({
    albumName: z.string(),
    description: albumDescription,
    albumUsers: z.array(z.object({ userId: z.uuidv4(), role: albumUserRole })).optional(),
    assetIds: z.array(z.uuidv4()).optional(),
  }),
  updateAlbum: z.object({
    albumName: z.string().optional(),
    description: albumDescription,
    createdAt: isoDatetime.optional(),
    albumThumbnailAssetId: z.uuidv4().optional(),
    isActivityEnabled: z.boolean().optional(),
    order: specEnum("AssetOrder").optional(),
  }),
  getAlbums: z.object({
    id: z.uuidv4().optional(),
    name: z.string().optional(),
    isOwned: stringToBool.optional(),
    isShared: stringToBool.optional(),
    assetId: z.uuidv4().optional(),
  }),
  addUsers: z.object({
    albumUsers: z.array(z.object({ userId: z.uuidv4(), role: albumUserRole.default("editor").optional() })).min(1),
  }),
  albumsAddAssets: z.object({ albumIds: z.array(z.uuidv4()), assetIds: z.array(z.uuidv4()) }),
  bulkIds: z.object({ ids: z.array(z.uuidv4()) }),
  updateAlbumUser: z.object({ role: albumUserRole }),
  albumUserParam: z.object({
    id: z.uuidv4(),
    userId: z.string().refine((value) => value === "me" || z.uuidv4().safeParse(value).success, {
      error: 'Must be a UUID v4 or "me"',
    }),
  }),
  activity: z.object({ albumId: z.uuidv4(), assetId: z.uuidv4().optional() }),
  activitySearch: z.object({
    albumId: z.uuidv4(),
    assetId: z.uuidv4().optional(),
    type: reactionType.optional(),
    level: specEnum("ReactionLevel").optional(),
    userId: z.uuidv4().optional(),
  }),
  activityCreate: z
    .object({
      albumId: z.uuidv4(),
      assetId: z.uuidv4().optional(),
      type: reactionType,
      comment: z.string().optional(),
    })
    .refine((data) => data.type !== "comment" || (data.comment && data.comment.trim() !== ""), {
      error: "Comment is required when type is COMMENT",
      path: ["comment"],
    })
    .refine((data) => data.type === "comment" || !data.comment, {
      error: "Comment must not be provided when type is not COMMENT",
      path: ["comment"],
    }),
  timeBuckets: timeBucketQuery,
  timeBucket: timeBucketQuery.extend({ timeBucket: z.string() }),
  assetMedia: z.object({ size: specEnum("AssetMediaSize").optional(), edited: stringToBool.default(false).optional() }),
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
  sharedLinkSearch: z.object({ albumId: z.uuidv4().optional(), id: z.uuidv4().optional() }),
  sharedLinkCreate: z
    .object({
      type: specEnum("SharedLinkType"),
      assetIds: z.array(z.uuidv4()).optional(),
      albumId: z.uuidv4().optional(),
      description: z.string().nullable().optional(),
      password: z.string().nullable().optional(),
      slug: z.string().nullable().optional(),
      expiresAt: isoDatetime.nullable().default(null).optional(),
      allowUpload: z.boolean().optional(),
      allowDownload: z.boolean().default(true).optional(),
      showMetadata: z.boolean().default(true).optional(),
      spaceId: z.uuidv4().optional(),
    })
    .superRefine(({ type, albumId, assetIds }, ctx) => {
      if (type === "ALBUM") {
        if (!albumId) ctx.addIssue("albumId is required for type ALBUM");
        if (assetIds && assetIds.length > 0) ctx.addIssue("assetIds can only be used with type INDIVIDUAL");
      } else if (type === "INDIVIDUAL") {
        if (!assetIds || assetIds.length === 0) ctx.addIssue("assetIds are required for type INDIVIDUAL");
        if (albumId) ctx.addIssue("albumId can only be used with type ALBUM");
      }
    }),
  sharedLinkEdit: z.object({
    description: z.string().nullable().optional(),
    password: z.string().nullable().optional(),
    slug: z.string().nullable().optional(),
    expiresAt: isoDatetime.nullish(),
    allowUpload: z.boolean().optional(),
    allowDownload: z.boolean().optional(),
    showMetadata: z.boolean().optional(),
  }),
  sharedLinkLogin: z.object({ password: z.string() }),
  assetIds: z.object({ assetIds: z.array(z.uuidv4()) }),
  downloadInfo: z.object({
    assetIds: z.array(z.uuidv4()).optional(),
    albumId: z.uuidv4().optional(),
    userId: z.uuidv4().optional(),
    spaceId: z.uuidv4().optional(),
    archiveSize: z.int().min(1).optional(),
  }),
  downloadArchive: z.object({
    assetIds: z.preprocess((v) => (typeof v === "string" ? v.split(",") : v), z.array(z.uuidv4())).nonoptional(),
    edited: z.preprocess((v) => (v === "true" ? true : v === "false" ? false : v), z.boolean()).optional(),
    archiveName: z.string().optional(),
  }),
  updateAsset: updateAssetBase.extend({ livePhotoVideoId: z.uuidv4().nullish() }),
  assetBulkUpdate: assetBulkUpdateBase.pipe(
    z.custom<z.infer<typeof assetBulkUpdateBase>>().refine(
      (data) => data.dateTimeRelative === undefined || data.dateTimeOriginal === undefined,
      { message: "dateTimeRelative cannot exist alongside dateTimeOriginal" },
    ),
  ),
  assetBulkDelete: z.object({ ids: z.array(z.uuidv4()), force: z.boolean().optional() }),
  assetDownloadOriginal: z.object({
    edited: stringToBool.default(false).optional(),
    download: stringToBool.default(false).optional(),
  }),
};

// the exact body gallery sends when `input` fails `schema`.
export function validationBody(schema: z.ZodType, input: unknown): string {
  const result = schema.safeParse(input);
  if (result.success) throw new Error(`expected ${JSON.stringify(input)} to fail validation`);
  return JSON.stringify({ message: "Validation failed", errors: result.error.issues });
}
