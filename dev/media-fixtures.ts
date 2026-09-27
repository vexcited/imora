// points seeded assets at real media files, with the exif and video probe rows gallery's
// metadata extraction would have written, so thumbnail and transcode jobs have work to do.
//
//   bun dev/media-fixtures.ts <file>...   (after `bun dev/seed.ts`)

import { SQL } from "bun";
import { spawnSync } from "node:child_process";
import { resolve } from "node:path";

const db = new SQL(process.env.DB_URL ?? "postgresql://postgres@localhost:5433/immich");
const files = process.argv.slice(2).map((f) => resolve(f));
const [admin] = await db`select id from "user" where email = 'admin@imora.local'`;
const assets = await db`select id from asset where "ownerId" = ${admin.id} and "deletedAt" is null order by id limit ${files.length}`;

const run = (command: string, args: string[]) => {
  const result = spawnSync(command, args, { encoding: "utf8" });
  if (result.status !== 0) throw new Error(`${command} failed: ${result.stderr}`);
  return result.stdout;
};

for (const [index, file] of files.entries()) {
  const id = assets[index].id;
  const name = file.split("/").pop()!;
  const probe = JSON.parse(run("ffprobe", ["-v", "error", "-show_streams", "-show_format", "-of", "json", file]));
  const video = probe.streams.find((s: any) => s.codec_type === "video");
  const isVideo = ["mp4", "mov", "mkv", "webm"].some((ext) => name.toLowerCase().endsWith(ext));
  const [exif] = JSON.parse(run("exiftool", ["-json", "-n", "-Orientation", "-ImageWidth", "-ImageHeight", "-ProfileDescription", "-ColorSpace", "-BitsPerSample", file]));

  await db`update asset set "originalPath" = ${file}, "originalFileName" = ${name}, type = ${isVideo ? "VIDEO" : "IMAGE"}, thumbhash = null, visibility = 'timeline' where id = ${id}`;
  await db`delete from asset_file where "assetId" = ${id}`;
  await db`update asset_exif set orientation = ${exif.Orientation ? String(exif.Orientation) : null}, "exifImageWidth" = ${video?.width ?? exif.ImageWidth}, "exifImageHeight" = ${video?.height ?? exif.ImageHeight}, "profileDescription" = ${exif.ProfileDescription ?? null}, colorspace = ${exif.ColorSpace ? String(exif.ColorSpace) : null}, "bitsPerSample" = ${exif.BitsPerSample ?? null}, "projectionType" = null where "assetId" = ${id}`;
  await db`delete from asset_video where "assetId" = ${id}`;
  if (isVideo && video) {
    const [num, den] = String(video.time_base ?? "1/1").split("/").map(Number);
    await db`insert into asset_video ("assetId", bitrate, "frameCount", "timeBase", index, "colorPrimaries", "colorTransfer", "colorMatrix", "codecName", "formatName", "formatLongName", "pixelFormat")
      values (${id}, ${Number(video.bit_rate ?? 0)}, ${Number(video.nb_frames ?? 0)}, ${den / num}, ${video.index}, 1, 1, 1, ${video.codec_name}, ${probe.format.format_name}, ${probe.format.format_long_name}, ${video.pix_fmt})`;
  }
  console.log(id, name);
}
await db.close();
