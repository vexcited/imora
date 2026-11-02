CREATE TABLE "asset_spatial_scene" (
  "assetId" uuid NOT NULL,
  "path" text NOT NULL,
  "width" integer NOT NULL,
  "height" integer NOT NULL,
  "boundarySharpness" real NOT NULL,
  "edgeDensity" real NOT NULL,
  "foregroundRatio" real NOT NULL,
  "focus" real NOT NULL,
  "modelName" text NOT NULL,
  "createdAt" timestamp with time zone NOT NULL DEFAULT now(),
  CONSTRAINT "asset_spatial_scene_assetId_fkey" FOREIGN KEY ("assetId") REFERENCES "asset" ("id") ON UPDATE CASCADE ON DELETE CASCADE,
  CONSTRAINT "asset_spatial_scene_pkey" PRIMARY KEY ("assetId")
);
