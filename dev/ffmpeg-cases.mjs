// prints ffmpeg transcode commands from gallery's compiled `utils/media.js` for a spread of configs,
// the expected output of the rust port's `matches_gallery_commands` test.
// run: dev/gallery-node.sh ffmpeg-cases.mjs | gzip > crates/imora-media/src/ffmpeg-cases.json.gz
// `MEDIA_JS` points at another compiled `utils/media.js`.
const media = await import(process.env.MEDIA_JS ?? "/usr/src/app/server/dist/utils/media.js");
const { BaseConfig } = media;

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

let seed = 42;
const random = () => ((seed = (seed * 1103515245 + 12345) % 2147483648) / 2147483648);
const pick = (list) => list[Math.floor(random() * list.length)];

const cases = [];
for (let i = 0; i < 3000; i++) {
  const config = {
    crf: pick([23, 30, 51]),
    threads: pick([0, 1, 4]),
    preset: pick(["ultrafast", "medium", "veryslow", "bogus"]),
    targetVideoCodec: pick(["h264", "hevc", "vp9", "av1"]),
    acceptedVideoCodecs: ["h264"],
    targetAudioCodec: pick(["aac", "mp3", "opus", "pcm_s16le"]),
    acceptedAudioCodecs: ["aac"],
    acceptedContainers: ["mov"],
    targetResolution: pick(["720", "1080", "original", "479"]),
    maxBitrate: pick(["0", "4500", "4500k", "6M", " 2000m", "abc"]),
    bframes: pick([-1, 0, 2, 5]),
    refs: pick([0, 2, 4]),
    gopSize: pick([0, 30]),
    temporalAQ: pick([true, false]),
    cqMode: pick(["auto", "cqp", "icq"]),
    twoPass: pick([true, false]),
    preferredHwDevice: pick(["auto", "auto", "renderD128", "/dev/dri/card1", "renderD129"]),
    transcode: "required",
    accel: pick(["disabled", "nvenc", "qsv", "vaapi", "rkmpp"]),
    accelDecode: pick([true, false]),
    tonemap: pick(["hable", "disabled"]),
  };
  const [width, height] = pick([[1920, 1080], [1080, 1920], [1921, 1081], [640, 480]]);
  const video = {
    index: pick([0, 1]),
    width,
    height,
    codecName: pick(["h264", "hevc", "vp9"]),
    frameCount: 100,
    rotation: pick([0, 90, -90, 180]),
    bitrate: 0,
    pixelFormat: pick(["yuv420p", "yuv420p10le", "yuv422p"]),
    colorPrimaries: 1,
    colorMatrix: 1,
    colorTransfer: pick([1, 16, 18]),
  };
  const audio = pick([undefined, { index: 1, codecName: "aac" }]);
  const target = pick(["ALL", "VIDEO", "AUDIO"]);
  const interfaces = { dri: pick([["card1", "renderD128"], ["renderD128"], [], ["other"]]), mali: pick([true, false]) };
  const entry = { config, video, audioIndex: audio?.index ?? null, target, interfaces };
  try {
    const command = BaseConfig.create(config, interfaces).getCommand(target, video, audio);
    entry.result = { inputOptions: command.inputOptions, outputOptions: command.outputOptions, twoPass: command.twoPass };
  } catch (error) {
    entry.error = error.message;
  }
  cases.push(entry);
}
console.log(JSON.stringify(cases));
