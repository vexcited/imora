// prints gallery's hls ffmpeg commands, codec strings and output sizes from its compiled `utils/media.js`,
// the expected output of the rust port's `matches_gallery_hls` test.
// run: dev/gallery-node.sh hls-cases.mjs | gzip > crates/imora-media/src/hls-cases.json.gz
// `MEDIA_JS` points at another compiled `utils/media.js`.
const media = await import(process.env.MEDIA_JS ?? "/usr/src/app/server/dist/utils/media.js");
const { BaseConfig, getCodecString } = media;

// immich v3.3's scaling of rotated videos, PR 31473, which gallery 5.7 does not have yet: a rotation
// flips the orientation, and hardware decoding with -noautorotate scales the frames as stored.
const isVideoVertical = (videoStream) => videoStream.height > videoStream.width !== (Math.abs(videoStream.rotation) === 90);
const hwDecode = [media.NvencHwDecodeConfig, media.QsvHwDecodeConfig, media.VaapiHwDecodeConfig, media.RkmppHwDecodeConfig];
BaseConfig.prototype.getScaling = function (videoStream, mult = 2) {
  const targetResolution = this.getTargetResolution(videoStream);
  const vertical = hwDecode.some((type) => this instanceof type)
    ? videoStream.height > videoStream.width
    : isVideoVertical(videoStream);
  return vertical ? `${targetResolution}:-${mult}` : `-${mult}:${targetResolution}`;
};
const getOutputSize = (videoStream, targetRes) => {
  const factor = Math.max(videoStream.height, videoStream.width) / Math.min(videoStream.height, videoStream.width);
  let larger = Math.round(targetRes * factor);
  if (larger % 2 !== 0) {
    larger -= 1;
  }
  return isVideoVertical(videoStream) ? { width: targetRes, height: larger } : { width: larger, height: targetRes };
};

let seed = 7;
const random = () => ((seed = (seed * 1103515245 + 12345) % 2147483648) / 2147483648);
const pick = (list) => list[Math.floor(random() * list.length)];

const cases = [];
for (let i = 0; i < 2000; i++) {
  const codec = pick(["h264", "hevc", "av1", "vp9"]);
  const config = {
    crf: pick([23, 28, 35]),
    threads: pick([0, 1, 4]),
    preset: pick(["ultrafast", "medium", "veryslow"]),
    targetVideoCodec: codec,
    acceptedVideoCodecs: ["h264"],
    targetAudioCodec: pick(["aac", "mp3", "opus"]),
    acceptedAudioCodecs: ["aac"],
    acceptedContainers: ["mov"],
    targetResolution: pick(["480", "720", "1080", "2160"]),
    maxBitrate: pick(["1000k", "2500k", "0"]),
    bframes: pick([-1, 0, 2]),
    refs: pick([0, 2]),
    gopSize: pick([0, 48, 60]),
    temporalAQ: pick([true, false]),
    cqMode: pick(["auto", "cqp", "icq"]),
    twoPass: pick([true, false]),
    preferredHwDevice: pick(["auto", "renderD128"]),
    transcode: "required",
    accel: pick(["disabled", "disabled", "nvenc", "qsv", "vaapi", "rkmpp"]),
    accelDecode: pick([true, false]),
    tonemap: pick(["hable", "disabled"]),
  };
  const [width, height] = pick([[1920, 1080], [1080, 1920], [3840, 2160], [640, 480], [1921, 1081]]);
  const video = {
    index: pick([0, 1]),
    width,
    height,
    codecName: pick(["h264", "hevc"]),
    frameCount: 100,
    rotation: pick([0, 90, -90]),
    bitrate: 0,
    pixelFormat: pick(["yuv420p", "yuv420p10le"]),
    colorPrimaries: 1,
    colorMatrix: 1,
    colorTransfer: pick([1, 16]),
  };
  const audio = pick([undefined, { index: 1, codecName: "aac" }]);
  const tune = { strictGop: pick([true, false]), lowLatency: pick([true, false]) };
  const interfaces = { dri: pick([["renderD128"], []]), mali: false };
  const options = {
    initFilename: "init.mp4",
    inputPath: "/in/video.mov",
    packetCount: pick([300, 1799, 7200]),
    playlistFilename: "/out/0/playlist.m3u8",
    seekSeconds: pick([0, 0, 3.9833333333333334, 12.5]),
    segmentDuration: 2,
    segmentFilename: "/out/0/seg_%d.m4s",
    startSegment: pick([0, 2, 7]),
    target: pick(["ALL", "VIDEO"]),
    timeBase: pick([1 / 600, 1 / 30000, 1 / 90000]),
    totalDuration: pick([6000, 5397000, 900000]),
  };
  const entry = { config, video, audioIndex: audio?.index ?? null, tune, interfaces, options };
  try {
    entry.args = BaseConfig.create(config, interfaces, tune).getHlsCommand(options, video, audio);
  } catch (error) {
    entry.error = error.message;
  }
  const resolution = pick([480, 720, 1080, 1440, 2160]);
  const size = getOutputSize(video, resolution);
  const fps = pick([23.976023976023978, 29.97, 30, 59.94, 60, 120]);
  entry.size = { resolution, ...size, fps };
  try {
    entry.size.codec = getCodecString(codec, size.width, size.height, fps);
  } catch (error) {
    entry.size.codecError = error.message;
  }
  cases.push(entry);
}
console.log(JSON.stringify(cases));
