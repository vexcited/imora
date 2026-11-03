// the system settings sections for machine learning, classification, images, video, the map,
// metadata, nightly tasks, logging, integrity checks, storage usage, the theme and the version
// check, with gallery's keys, choices and ranges. database backups and external libraries are not
// planned, so their sections are left out.

import { createSignal, For, Show } from "solid-js";

import { ApiError } from "../api";
import Toggle from "../components/Toggle";
import { toast } from "../components/Toast";
import { type SystemConfig, classification } from "./api";
import { Checks, Group, NumberField, type Section, Select, Text, TextArea, TextList } from "./fields";
import MlServers from "./MlServers";

// eslint-disable-next-line @typescript-eslint/no-explicit-any
type Set = (path: string, value: any) => void;

const pair = <T extends string>(values: T[]) => values.map((v) => [v, v] as [T, string]);

const FACE_MODELS = pair(["antelopev2", "buffalo_l", "buffalo_m", "buffalo_s"]);
const OCR_MODELS: [string, string][] = [
  ["PP-OCRv6_medium", "PP-OCRv6_medium (Chinese, Japanese, English and other Latin script languages)"],
  ["PP-OCRv6_small", "PP-OCRv6_small (Chinese, Japanese, English and other Latin script languages)"],
  ["PP-OCRv6_tiny", "PP-OCRv6_tiny (Chinese, English and other Latin script languages)"],
  ["PP-OCRv5_server", "PP-OCRv5_server (Chinese, Japanese and English)"],
  ["PP-OCRv5_mobile", "PP-OCRv5_mobile (Chinese, Japanese and English)"],
  ["EN__PP-OCRv5_mobile", "PP-OCRv5_mobile (English-only)"],
  ["EL__PP-OCRv5_mobile", "PP-OCRv5_mobile (Greek and English)"],
  ["KOREAN__PP-OCRv5_mobile", "PP-OCRv5_mobile (Korean and English)"],
  ["LATIN__PP-OCRv5_mobile", "PP-OCRv5_mobile (Latin script languages)"],
  ["ESLAV__PP-OCRv5_mobile", "PP-OCRv5_mobile (Russian, Belarusian, Ukrainian and English)"],
  ["TH__PP-OCRv5_mobile", "PP-OCRv5_mobile (Thai and English)"],
];
const PET_DETECTION_MODELS: [string, string][] = [
  ["rfdetr-nano", "rfdetr-nano (fast, recommended)"],
  ["rfdetr-small", "rfdetr-small (slower, better with small pets)"],
];
const PET_RECOGNITION_MODELS: [string, string][] = [
  ["pet-recognition-small", "pet-recognition-small (fast)"],
  ["pet-recognition-base", "pet-recognition-base (balanced, recommended)"],
  ["pet-recognition-large", "pet-recognition-large (slow, most accurate)"],
];
const SPATIAL_SCENE_MODELS: [string, string][] = [
  ["depth-anything-v2-small", "depth-anything-v2-small (any CPU, recommended)"],
  ["distill-any-depth-small", "distill-any-depth-small (any CPU)"],
  ["distill-any-depth-large", "distill-any-depth-large (GPU, sharpest)"],
];
const SPATIAL_SCENE_OFFERS: [string, string][] = [
  ["suitable", "Suitable photos"],
  ["all", "All photos"],
];

const SPATIAL_SCENE_CANVASES: [string, string][] = [
  ["all", "All 7 shapes"],
  ["compact", "3 shapes, less memory"],
];

function MachineLearning(props: { c: SystemConfig; set: Set }) {
  const ml = () => props.c.machineLearning;
  const off = () => !ml().enabled;
  return (
    <>
      <Group
        title="Machine learning"
        description="Smart search, faces, text and pets are read by the machine learning service."
      >
        <Toggle
          label="Enabled"
          hint="Turns every machine learning feature off when disabled."
          checked={ml().enabled}
          onChange={(v) => props.set("machineLearning.enabled", v)}
        />
      </Group>

      <Group
        title="Machine learning servers"
        description="In priority order: each request goes to the first server that answers and has room, the next one takes what it cannot. Servers can run on other machines and come and go."
      >
        <MlServers c={props.c} set={props.set} />
        <TextList
          label="URLs"
          hint="Used when no server is listed above, tried in order until one answers. `imora machine-learning` serves the same api."
          value={ml().urls}
          onChange={(v) => props.set("machineLearning.urls", v)}
        />
        <Toggle
          label="Availability checks"
          hint="Checks each URL now and then, and skips the ones that are down."
          checked={ml().availabilityChecks.enabled}
          onChange={(v) => props.set("machineLearning.availabilityChecks.enabled", v)}
        />
        <NumberField
          label="Check interval (ms)"
          min={1}
          value={ml().availabilityChecks.interval}
          disabled={!ml().availabilityChecks.enabled}
          onChange={(v) => props.set("machineLearning.availabilityChecks.interval", v)}
        />
        <NumberField
          label="Check timeout (ms)"
          min={1}
          value={ml().availabilityChecks.timeout}
          disabled={!ml().availabilityChecks.enabled}
          onChange={(v) => props.set("machineLearning.availabilityChecks.timeout", v)}
        />
      </Group>

      <Group title="Smart search" description="Finds photos by what they show, with CLIP embeddings.">
        <Toggle
          label="Enabled"
          checked={ml().clip.enabled}
          disabled={off()}
          onChange={(v) => props.set("machineLearning.clip.enabled", v)}
        />
        <Text
          label="CLIP model"
          hint="A model name from Immich's Hugging Face collection, like ViT-B-32__openai. Changing it re-runs smart search on every photo."
          value={ml().clip.modelName}
          onChange={(v) => props.set("machineLearning.clip.modelName", v)}
        />
        <NumberField
          label="Maximum search distance"
          hint="0 keeps every result."
          step={0.01}
          min={0}
          max={2}
          value={ml().clip.maxDistance}
          onChange={(v) => props.set("machineLearning.clip.maxDistance", v)}
        />
      </Group>

      <Group title="Duplicate detection" description="Finds near identical photos with the smart search embeddings.">
        <Toggle
          label="Enabled"
          checked={ml().duplicateDetection.enabled}
          disabled={off()}
          onChange={(v) => props.set("machineLearning.duplicateDetection.enabled", v)}
        />
        <NumberField
          label="Maximum distance"
          hint="Lower only groups photos that are almost the same."
          step={0.0005}
          min={0.001}
          max={0.1}
          value={ml().duplicateDetection.maxDistance}
          onChange={(v) => props.set("machineLearning.duplicateDetection.maxDistance", v)}
        />
      </Group>

      <Group title="Facial recognition" description="Detects faces, then groups them into people.">
        <Toggle
          label="Enabled"
          checked={ml().facialRecognition.enabled}
          disabled={off()}
          onChange={(v) => props.set("machineLearning.facialRecognition.enabled", v)}
        />
        <Select
          label="Model"
          value={ml().facialRecognition.modelName}
          options={FACE_MODELS}
          onChange={(v) => props.set("machineLearning.facialRecognition.modelName", v)}
        />
        <NumberField
          label="Minimum detection score"
          step={0.01}
          min={0.1}
          max={1}
          value={ml().facialRecognition.minScore}
          onChange={(v) => props.set("machineLearning.facialRecognition.minScore", v)}
        />
        <NumberField
          label="Maximum recognition distance"
          hint="Faces closer than this are the same person."
          step={0.01}
          min={0.1}
          max={2}
          value={ml().facialRecognition.maxDistance}
          onChange={(v) => props.set("machineLearning.facialRecognition.maxDistance", v)}
        />
        <Toggle
          label="Face suggestions"
          hint="Suggests people for faces that were not recognized. Turning it on scans the library, even with machine learning off."
          checked={ml().facialRecognition.suggestions.enabled}
          onChange={(v) => props.set("machineLearning.facialRecognition.suggestions.enabled", v)}
        />
        <NumberField
          label="Suggestion distance"
          hint="Kept above the recognition distance."
          step={0.01}
          min={0.1}
          max={2}
          value={ml().facialRecognition.suggestions.maxDistance}
          disabled={!ml().facialRecognition.suggestions.enabled}
          onChange={(v) => props.set("machineLearning.facialRecognition.suggestions.maxDistance", v)}
        />
        <NumberField
          label="Minimum recognized faces"
          hint="A person appears once this many faces match."
          step={1}
          min={1}
          value={ml().facialRecognition.minFaces}
          onChange={(v) => props.set("machineLearning.facialRecognition.minFaces", v)}
        />
      </Group>

      <Group title="Text recognition" description="Reads the text in photos so it can be searched.">
        <Toggle
          label="Enabled"
          checked={ml().ocr.enabled}
          disabled={off()}
          onChange={(v) => props.set("machineLearning.ocr.enabled", v)}
        />
        <Select
          label="Model"
          value={ml().ocr.modelName}
          options={OCR_MODELS}
          onChange={(v) => props.set("machineLearning.ocr.modelName", v)}
        />
        <NumberField
          label="Minimum detection score"
          step={0.1}
          min={0.1}
          max={1}
          value={ml().ocr.minDetectionScore}
          onChange={(v) => props.set("machineLearning.ocr.minDetectionScore", v)}
        />
        <NumberField
          label="Minimum recognition score"
          step={0.1}
          min={0.1}
          max={1}
          value={ml().ocr.minRecognitionScore}
          onChange={(v) => props.set("machineLearning.ocr.minRecognitionScore", v)}
        />
        <NumberField
          label="Maximum resolution"
          hint="Photos are read at this size or less."
          min={1}
          value={ml().ocr.maxResolution}
          onChange={(v) => props.set("machineLearning.ocr.maxResolution", v)}
        />
      </Group>

      <Group title="Pet detection" description="Finds cats and dogs in photos.">
        <Toggle
          label="Enabled"
          checked={ml().petDetection.enabled}
          disabled={off()}
          onChange={(v) => props.set("machineLearning.petDetection.enabled", v)}
        />
        <Select
          label="Model"
          value={ml().petDetection.modelName}
          options={PET_DETECTION_MODELS}
          onChange={(v) => props.set("machineLearning.petDetection.modelName", v)}
        />
        <NumberField
          label="Minimum score"
          step={0.01}
          min={0.1}
          max={1}
          value={ml().petDetection.minScore}
          onChange={(v) => props.set("machineLearning.petDetection.minScore", v)}
        />
      </Group>

      <Group title="Pet recognition" description="Groups detected pets into individual animals.">
        <Toggle
          label="Enabled"
          hint={ml().petDetection.enabled ? undefined : "Needs pet detection."}
          checked={ml().petRecognition.enabled}
          disabled={off()}
          onChange={(v) => props.set("machineLearning.petRecognition.enabled", v)}
        />
        <Select
          label="Model"
          value={ml().petRecognition.modelName}
          options={PET_RECOGNITION_MODELS}
          onChange={(v) => props.set("machineLearning.petRecognition.modelName", v)}
        />
        <NumberField
          label="Maximum distance"
          step={0.01}
          min={0.1}
          max={2}
          value={ml().petRecognition.maxDistance}
          onChange={(v) => props.set("machineLearning.petRecognition.maxDistance", v)}
        />
        <NumberField
          label="Minimum recognized pets"
          step={1}
          min={1}
          max={1000}
          value={ml().petRecognition.minFaces}
          onChange={(v) => props.set("machineLearning.petRecognition.minFaces", v)}
        />
      </Group>

      <Group
        title="Spatial Scene"
        description="Make photos look three-dimensional, using a depth map computed for each photo."
      >
        <Toggle
          label="Enabled"
          hint="Compute a depth map for each newly uploaded photo. This is the most demanding machine learning task. Run the Spatial Scene job to process existing photos."
          checked={ml().spatialScene.enabled}
          disabled={off()}
          onChange={(v) => props.set("machineLearning.spatialScene.enabled", v)}
        />
        <Select
          label="Depth model"
          value={ml().spatialScene.modelName}
          options={SPATIAL_SCENE_MODELS}
          onChange={(v) => props.set("machineLearning.spatialScene.modelName", v)}
        />
        <Toggle
          label="Run on the CPU"
          hint="Run the small depth models on the CPU instead of OpenVINO or CoreML. Uses far less memory but is slower, especially on CPUs without int8 instructions. GPUs are not affected."
          checked={ml().spatialScene.cpu}
          onChange={(v) => props.set("machineLearning.spatialScene.cpu", v)}
        />
        <Select
          label="Canvas shapes"
          hint="The image shapes OpenVINO and CoreML compile the depth model for, each one taking its own memory, over a gigabyte on an integrated GPU. With 3 shapes, photos that are not square or 4:3 are resized a little more. Has no effect on the CPU."
          value={ml().spatialScene.canvases}
          options={SPATIAL_SCENE_CANVASES}
          onChange={(v) => props.set("machineLearning.spatialScene.canvases", v)}
        />
        <Select
          label="Offer it on"
          value={ml().spatialScene.offer}
          options={SPATIAL_SCENE_OFFERS}
          onChange={(v) => props.set("machineLearning.spatialScene.offer", v)}
        />
      </Group>
    </>
  );
}

type Category = {
  name: string;
  prompts: string[];
  similarity: number;
  action: "tag" | "tag_and_archive";
  enabled: boolean;
  faceExclusion: "off" | "any_assigned_face" | "named_people" | "named_visible_people";
};

const FACE_EXCLUSIONS: [Category["faceExclusion"], string][] = [
  ["off", "Off"],
  ["any_assigned_face", "Any assigned face"],
  ["named_people", "Named people"],
  ["named_visible_people", "Named visible people"],
];

function Classification(props: { c: SystemConfig; set: Set }) {
  const categories = (): Category[] => props.c.classification.categories;
  const change = (index: number, patch: Partial<Category>) =>
    props.set(
      "classification.categories",
      categories().map((category, i) => (i === index ? { ...category, ...patch } : category)),
    );
  const [scanning, setScanning] = createSignal(false);
  const scan = async () => {
    setScanning(true);
    try {
      await classification.scan();
      toast("Classification scan started");
    } catch (e) {
      toast(e instanceof ApiError ? e.message : "Something went wrong, try again.");
    } finally {
      setScanning(false);
    }
  };
  return (
    <Group
      title="Auto-classification"
      description="Tags photos that match a description, and can archive them, with the smart search embeddings."
    >
      <Toggle
        label="Enabled"
        checked={props.c.classification.enabled}
        onChange={(v) => props.set("classification.enabled", v)}
      />
      <For each={categories()} fallback={<p class="py-3 text-[14px] muted">No categories yet.</p>}>
        {(category, index) => (
          <div class="my-2 rounded-xl border border-hairline p-4 dark:border-hairline-dark">
            <div class="flex items-center justify-between gap-3">
              <span class="text-[15px] font-medium">{category.name || "New category"}</span>
              <button
                class="btn-quiet text-danger"
                onClick={() =>
                  props.set(
                    "classification.categories",
                    categories().filter((_, i) => i !== index()),
                  )
                }
              >
                Delete
              </button>
            </div>
            <Text label="Name" value={category.name} onChange={(v) => change(index(), { name: v })} />
            <TextArea
              label="Prompts"
              hint="One per line, what the photos show."
              value={category.prompts.join("\n")}
              onChange={(v) => change(index(), { prompts: v.split("\n") })}
            />
            <NumberField
              label="Similarity"
              hint="Higher only tags close matches."
              step={0.01}
              min={0.01}
              max={1}
              value={category.similarity}
              onChange={(v) => change(index(), { similarity: v ?? 0 })}
            />
            <Select
              label="Action"
              value={category.action}
              options={[
                ["tag", "Tag only"],
                ["tag_and_archive", "Tag and archive"],
              ]}
              onChange={(v) => change(index(), { action: v as Category["action"] })}
            />
            <Select
              label="Skip photos with faces"
              value={category.faceExclusion}
              options={FACE_EXCLUSIONS}
              onChange={(v) => change(index(), { faceExclusion: v as Category["faceExclusion"] })}
            />
            <Toggle label="Enabled" checked={category.enabled} onChange={(v) => change(index(), { enabled: v })} />
          </div>
        )}
      </For>
      <div class="flex flex-wrap gap-2 py-2">
        <button
          class="btn-secondary"
          onClick={() =>
            props.set("classification.categories", [
              ...categories(),
              { name: "", prompts: [""], similarity: 0.28, action: "tag", enabled: true, faceExclusion: "off" },
            ])
          }
        >
          Add category
        </button>
        <button class="btn-quiet" disabled={scanning()} onClick={scan}>
          Scan all libraries
        </button>
      </div>
    </Group>
  );
}

const THUMBNAIL_SIZES: [string, string][] = [
  ["1080", "1080p"],
  ["720", "720p"],
  ["480", "480p"],
  ["250", "250p"],
  ["200", "200p"],
];
const PREVIEW_SIZES: [string, string][] = [
  ["2160", "4k"],
  ["1440", "1440p"],
  ["1080", "1080p"],
  ["720", "720p"],
];
const FORMATS: [string, string][] = [
  ["jpeg", "JPEG"],
  ["jxl", "JPEG XL"],
  ["webp", "WebP"],
];

function ImageKind(props: {
  c: SystemConfig;
  set: Set;
  kind: "thumbnail" | "preview" | "fullsize";
  sizes?: [string, string][];
}) {
  const value = () => props.c.image[props.kind];
  const path = (key: string) => `image.${props.kind}.${key}`;
  return (
    <>
      <Select label="Format" value={value().format} options={FORMATS} onChange={(v) => props.set(path("format"), v)} />
      <Show when={props.sizes}>
        {(sizes) => (
          <Select
            label="Resolution"
            value={String(value().size)}
            options={sizes()}
            onChange={(v) => props.set(path("size"), Number(v))}
          />
        )}
      </Show>
      <NumberField
        label="Quality"
        min={1}
        max={100}
        value={value().quality}
        onChange={(v) => props.set(path("quality"), v)}
      />
      <Toggle
        label="Progressive"
        hint="Only JPEG images can load progressively."
        checked={value().progressive}
        disabled={value().format !== "jpeg"}
        onChange={(v) => props.set(path("progressive"), v)}
      />
    </>
  );
}

const TRANSCODE_POLICIES: [string, string][] = [
  ["all", "All videos"],
  ["optimal", "Videos above the target resolution or not accepted"],
  ["bitrate", "Videos above the maximum bitrate or not accepted"],
  ["required", "Only videos not in an accepted format"],
  ["disabled", "Don't transcode any videos"],
];

function Video(props: { c: SystemConfig; set: Set }) {
  const f = () => props.c.ffmpeg;
  const set = (key: string, value: unknown) => props.set(`ffmpeg.${key}`, value);
  const hardware = () => f().accel !== "disabled";
  return (
    <>
      <Group title="Video transcoding" description="Videos are transcoded so every browser and app can play them.">
        <Select
          label="Transcode policy"
          value={f().transcode}
          options={TRANSCODE_POLICIES}
          onChange={(v) => set("transcode", v)}
        />
        <Select
          label="Target video codec"
          value={f().targetVideoCodec}
          options={pair(["h264", "hevc", "vp9", "av1"])}
          onChange={(v) => {
            set("targetVideoCodec", v);
            set("acceptedVideoCodecs", [v]);
          }}
        />
        <Checks
          label="Accepted video codecs"
          value={f().acceptedVideoCodecs}
          options={pair(["h264", "hevc", "vp9", "av1"])}
          onChange={(v) =>
            set("acceptedVideoCodecs", v.includes(f().targetVideoCodec) ? v : [f().targetVideoCodec, ...v])
          }
        />
        <Select
          label="Target audio codec"
          value={f().targetAudioCodec}
          options={pair(["aac", "mp3", "opus"])}
          onChange={(v) => set("targetAudioCodec", v)}
        />
        <Checks
          label="Accepted audio codecs"
          value={f().acceptedAudioCodecs}
          options={pair(["aac", "mp3", "opus", "pcm_s16le"])}
          onChange={(v) =>
            set("acceptedAudioCodecs", v.includes(f().targetAudioCodec) ? v : [f().targetAudioCodec, ...v])
          }
        />
        <Checks
          label="Accepted containers"
          value={f().acceptedContainers}
          options={pair(["mov", "ogg", "webm"])}
          onChange={(v) => set("acceptedContainers", v)}
        />
        <Select
          label="Target resolution"
          value={f().targetResolution}
          options={[
            ["2160", "4k"],
            ["1440", "1440p"],
            ["1080", "1080p"],
            ["720", "720p"],
            ["480", "480p"],
            ["original", "Original"],
          ]}
          onChange={(v) => set("targetResolution", v)}
        />
        <NumberField
          label="Constant rate factor (CRF)"
          min={0}
          max={51}
          value={f().crf}
          onChange={(v) => set("crf", v)}
        />
        <Select
          label="Preset"
          value={f().preset}
          options={pair([
            "ultrafast",
            "superfast",
            "veryfast",
            "faster",
            "fast",
            "medium",
            "slow",
            "slower",
            "veryslow",
          ])}
          onChange={(v) => set("preset", v)}
        />
        <Text
          label="Maximum bitrate"
          hint="0 for no limit, or a value like 3000k or 5M."
          value={f().maxBitrate}
          onChange={(v) => set("maxBitrate", v)}
        />
        <NumberField
          label="Threads"
          hint="0 uses every core."
          min={0}
          value={f().threads}
          onChange={(v) => set("threads", v)}
        />
        <Select
          label="Tone-mapping"
          value={f().tonemap}
          options={[
            ["hable", "Hable"],
            ["mobius", "Mobius"],
            ["reinhard", "Reinhard"],
            ["disabled", "Disabled"],
          ]}
          onChange={(v) => set("tonemap", v)}
        />
        <Toggle
          label="Two-pass encoding"
          hint="Better quality at a bitrate, slower."
          checked={f().twoPass}
          onChange={(v) => set("twoPass", v)}
        />
      </Group>

      <Group title="Hardware acceleration">
        <Select
          label="Acceleration API"
          value={f().accel}
          options={[
            ["nvenc", "NVENC (NVIDIA)"],
            ["qsv", "Quick Sync (Intel)"],
            ["vaapi", "VAAPI"],
            ["rkmpp", "RKMPP (Rockchip)"],
            ["disabled", "Disabled"],
          ]}
          onChange={(v) => set("accel", v)}
        />
        <Toggle
          label="Hardware decoding"
          checked={f().accelDecode}
          disabled={!hardware()}
          onChange={(v) => set("accelDecode", v)}
        />
        <Select
          label="Constant quality mode"
          value={f().cqMode}
          options={[
            ["auto", "Auto"],
            ["icq", "ICQ"],
            ["cqp", "CQP"],
          ]}
          onChange={(v) => set("cqMode", v)}
        />
        <Toggle
          label="Temporal AQ"
          hint="NVENC only."
          checked={f().temporalAQ}
          onChange={(v) => set("temporalAQ", v)}
        />
        <Text
          label="Preferred hardware device"
          hint="auto, or a render device like renderD128."
          value={f().preferredHwDevice}
          onChange={(v) => set("preferredHwDevice", v)}
        />
      </Group>

      <Group title="Advanced">
        <NumberField
          label="Maximum B-frames"
          hint="-1 picks it from the codec."
          min={-1}
          max={16}
          value={f().bframes}
          onChange={(v) => set("bframes", v)}
        />
        <NumberField
          label="Reference frames"
          hint="0 picks it from the codec."
          min={0}
          max={6}
          value={f().refs}
          onChange={(v) => set("refs", v)}
        />
        <NumberField
          label="Maximum keyframe interval"
          hint="0 picks it from the codec."
          min={0}
          value={f().gopSize}
          onChange={(v) => set("gopSize", v)}
        />
      </Group>

      <Group
        title="Real-time transcoding"
        description="Streams videos transcoded on the fly while they play. Experimental."
      >
        <Toggle label="Enabled" checked={f().realtime.enabled} onChange={(v) => set("realtime.enabled", v)} />
        <Checks
          label="Video codecs"
          value={f().realtime.videoCodecs}
          options={pair(["h264", "hevc", "av1"])}
          onChange={(v) => set("realtime.videoCodecs", v)}
        />
        <Checks
          label="Resolutions"
          value={f().realtime.resolutions}
          options={[480, 720, 1080, 1440, 2160].map((r) => [r, `${r}p`] as [number, string])}
          onChange={(v) => set("realtime.resolutions", v)}
        />
      </Group>
    </>
  );
}

function IntegrityCheck(props: {
  c: SystemConfig;
  set: Set;
  kind: "missingFiles" | "untrackedFiles" | "checksumFiles";
  title: string;
}) {
  const value = () => props.c.integrityChecks[props.kind];
  return (
    <>
      <Toggle
        label={props.title}
        checked={value().enabled}
        onChange={(v) => props.set(`integrityChecks.${props.kind}.enabled`, v)}
      />
      <Text
        label="Schedule"
        hint="A cron expression."
        value={value().cronExpression}
        onChange={(v) => props.set(`integrityChecks.${props.kind}.cronExpression`, v)}
      />
    </>
  );
}

export const MORE_SECTIONS: Section[] = [
  { key: "machine-learning", paths: ["machineLearning"], render: (c, set) => <MachineLearning c={c} set={set} /> },
  { key: "classification", paths: ["classification"], render: (c, set) => <Classification c={c} set={set} /> },
  {
    key: "image",
    paths: ["image"],
    render: (c, set) => (
      <>
        <Group title="Thumbnails" description="The small images of the timeline.">
          <ImageKind c={c} set={set} kind="thumbnail" sizes={THUMBNAIL_SIZES} />
        </Group>
        <Group title="Previews" description="The images the viewer opens first.">
          <ImageKind c={c} set={set} kind="preview" sizes={PREVIEW_SIZES} />
        </Group>
        <Group
          title="Full-size images"
          description="A full resolution copy of photos browsers cannot open, like RAW files."
        >
          <Toggle
            label="Enabled"
            checked={c.image.fullsize.enabled}
            onChange={(v) => set("image.fullsize.enabled", v)}
          />
          <ImageKind c={c} set={set} kind="fullsize" />
        </Group>
        <Group title="Colors">
          <Toggle
            label="Prefer wide gamut"
            hint="Keeps P3 colors in generated images."
            checked={c.image.colorspace === "p3"}
            onChange={(v) => set("image.colorspace", v ? "p3" : "srgb")}
          />
          <Toggle
            label="Prefer embedded preview"
            hint="Uses the preview a RAW file carries, when it is large enough."
            checked={c.image.extractEmbedded}
            onChange={(v) => set("image.extractEmbedded", v)}
          />
        </Group>
      </>
    ),
  },
  { key: "video-transcoding", paths: ["ffmpeg"], render: (c, set) => <Video c={c} set={set} /> },
  {
    key: "location",
    paths: ["map", "reverseGeocoding"],
    render: (c, set) => (
      <>
        <Group title="Map">
          <Toggle label="Enabled" checked={c.map.enabled} onChange={(v) => set("map.enabled", v)} />
          <Text
            label="Light style"
            hint="A MapLibre style URL."
            value={c.map.lightStyle}
            onChange={(v) => set("map.lightStyle", v)}
          />
          <Text label="Dark style" value={c.map.darkStyle} onChange={(v) => set("map.darkStyle", v)} />
        </Group>
        <Group title="Reverse geocoding">
          <Toggle
            label="Enabled"
            hint="Names the city, state and country of photos with a location."
            checked={c.reverseGeocoding.enabled}
            onChange={(v) => set("reverseGeocoding.enabled", v)}
          />
        </Group>
      </>
    ),
  },
  {
    key: "metadata",
    paths: ["metadata"],
    render: (c, set) => (
      <Group title="Metadata">
        <Toggle
          label="Import faces"
          hint="Reads the face regions of EXIF data and sidecar files."
          checked={c.metadata.faces.import}
          onChange={(v) => set("metadata.faces.import", v)}
        />
      </Group>
    ),
  },
  {
    key: "nightly-tasks",
    paths: ["nightlyTasks"],
    render: (c, set) => (
      <Group title="Nightly tasks" description="Maintenance that runs once a day.">
        <Text
          label="Start time"
          type="time"
          value={c.nightlyTasks.startTime}
          onChange={(v) => set("nightlyTasks.startTime", v)}
        />
        <Toggle
          label="Database cleanup"
          checked={c.nightlyTasks.databaseCleanup}
          onChange={(v) => set("nightlyTasks.databaseCleanup", v)}
        />
        <Toggle
          label="Missing thumbnails"
          checked={c.nightlyTasks.missingThumbnails}
          onChange={(v) => set("nightlyTasks.missingThumbnails", v)}
        />
        <Toggle
          label="Cluster new faces"
          checked={c.nightlyTasks.clusterNewFaces}
          onChange={(v) => set("nightlyTasks.clusterNewFaces", v)}
        />
        <Toggle
          label="Cluster new pets"
          checked={c.nightlyTasks.clusterNewPets}
          onChange={(v) => set("nightlyTasks.clusterNewPets", v)}
        />
        <Toggle
          label="Generate memories"
          checked={c.nightlyTasks.generateMemories}
          onChange={(v) => set("nightlyTasks.generateMemories", v)}
        />
        <Toggle
          label="Sync quota usage"
          checked={c.nightlyTasks.syncQuotaUsage}
          onChange={(v) => set("nightlyTasks.syncQuotaUsage", v)}
        />
      </Group>
    ),
  },
  {
    key: "logging",
    paths: ["logging"],
    render: (c, set) => (
      <Group title="Logging">
        <Toggle label="Enabled" checked={c.logging.enabled} onChange={(v) => set("logging.enabled", v)} />
        <Select
          label="Level"
          value={c.logging.level}
          options={[
            ["fatal", "Fatal"],
            ["error", "Error"],
            ["warn", "Warn"],
            ["log", "Log"],
            ["debug", "Debug"],
            ["verbose", "Verbose"],
          ]}
          onChange={(v) => set("logging.level", v)}
        />
      </Group>
    ),
  },
  {
    key: "integrity-checks",
    paths: ["integrityChecks"],
    render: (c, set) => (
      <Group title="Integrity checks" description="Scheduled scans for missing, untracked and changed files.">
        <IntegrityCheck c={c} set={set} kind="missingFiles" title="Missing files" />
        <IntegrityCheck c={c} set={set} kind="untrackedFiles" title="Untracked files" />
        <IntegrityCheck c={c} set={set} kind="checksumFiles" title="Checksums" />
        <NumberField
          label="Checksum time limit (ms)"
          min={1}
          value={c.integrityChecks.checksumFiles.timeLimit}
          onChange={(v) => set("integrityChecks.checksumFiles.timeLimit", v)}
        />
        <NumberField
          label="Checksum share of the library"
          hint="From 0.01 to 1, how much of the library each run hashes."
          step={0.01}
          min={0.01}
          max={1}
          value={c.integrityChecks.checksumFiles.percentageLimit}
          onChange={(v) => set("integrityChecks.checksumFiles.percentageLimit", v)}
        />
      </Group>
    ),
  },
  {
    key: "storage-usage",
    paths: ["storageUsage"],
    render: (c, set) => (
      <Group title="Storage usage">
        <Toggle
          label="Include generated files"
          hint="Counts thumbnails and encoded videos in usage and quotas. Takes effect on the next quota sync."
          checked={c.storageUsage.includeDerivatives}
          onChange={(v) => set("storageUsage.includeDerivatives", v)}
        />
      </Group>
    ),
  },
  {
    key: "theme",
    paths: ["theme"],
    render: (c, set) => (
      <Group title="Theme">
        <TextArea
          label="Custom CSS"
          hint="Served as /custom.css."
          value={c.theme.customCss}
          onChange={(v) => set("theme.customCss", v)}
        />
      </Group>
    ),
  },
  {
    key: "version-check",
    paths: ["newVersionCheck"],
    render: (c, set) => (
      <Group title="Version check">
        <Toggle
          label="Enabled"
          hint="Checks Imora's repository for new releases every hour."
          checked={c.newVersionCheck.enabled}
          onChange={(v) => set("newVersionCheck.enabled", v)}
        />
      </Group>
    ),
  },
];
