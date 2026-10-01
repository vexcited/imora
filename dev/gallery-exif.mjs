// prints what gallery's MetadataRepository.readTags returns for each file, one json line per
// file, through exiftool-vendored's toJSON. the reference for imora's exif reader.
// usage, the files under dev/ to be seen: dev/gallery-node.sh gallery-exif.mjs <file>...

import { createRequire } from "node:module";

const require = createRequire("/usr/src/app/server/package.json");
const { ExifTool, DefaultReadTaskOptions } = require("exiftool-vendored");
const geotz = require("geo-tz");

// src/repositories/metadata.repository.ts
const exiftool = new ExifTool({
  defaultVideosToUTC: true,
  backfillTimezones: true,
  inferTimezoneFromDatestamps: true,
  inferTimezoneFromTimeStamp: true,
  useMWG: true,
  numericTags: [...DefaultReadTaskOptions.numericTags, "FocalLength", "FileSize", "Rotation"],
  geoTz: (lat, lon) => geotz.find(lat, lon)[0],
  geolocation: true,
  readArgs: [
    "-api", "largefilesupport=1",
    "--ICC_Profile:DeviceManufacturer", "--ICC_Profile:DeviceModelName",
    "--IFD1:Orientation", "--MWG:Orientation", "--IFD1:ImageWidth", "--IFD1:ImageHeight",
  ],
  writeArgs: ["-api", "largefilesupport=1", "-overwrite_original"],
  taskTimeoutMillis: 2 * 60 * 1000,
});

const { mimeTypes } = await import("/usr/src/app/server/dist/utils/mime-types.js");

for (const file of process.argv.slice(2)) {
  const tags = await exiftool.read(file, mimeTypes.isVideo(file) ? { readArgs: ["-ee"] } : undefined).catch((error) => ({ error: String(error) }));
  console.log(JSON.stringify({ file, tags }));
}
await exiftool.end();
