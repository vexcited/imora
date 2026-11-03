// the job queues of the admin pages: gallery's names and wording for them, the queues it shows,
// and a poller keeping the last snapshots for the graphs.

import { createSignal } from "solid-js";

import { type Queue, type QueueName, queues as api } from "./api";

export type QueueInfo = { title: string; description?: string };

export const QUEUE_INFO: Partial<Record<QueueName, QueueInfo>> = {
  thumbnailGeneration: {
    title: "Generate thumbnails",
    description: "Generate large, small and blurred thumbnails for each asset, as well as thumbnails for each person.",
  },
  metadataExtraction: {
    title: "Extract metadata",
    description: "Extract metadata information from each asset, such as GPS, faces and resolution.",
  },
  sidecar: { title: "Sidecar metadata", description: "Discover or synchronize sidecar metadata from the filesystem." },
  smartSearch: { title: "Smart search", description: "Run machine learning on assets to support smart search." },
  duplicateDetection: {
    title: "Duplicate detection",
    description: "Run machine learning on assets to detect similar images. Relies on smart search.",
  },
  faceDetection: {
    title: "Face detection",
    description:
      "Detect the faces in assets using machine learning. For videos, only the thumbnail is considered. Refresh processes every asset again, Reset also clears all current face data, Missing only queues the assets not processed yet. Detected faces are then grouped into people by facial recognition.",
  },
  facialRecognition: {
    title: "Facial recognition",
    description:
      "Group detected faces into people, after face detection. Reset clusters every face again, Missing only queues the faces without a person.",
  },
  peopleBackfill: {
    title: "People identity maintenance",
    description:
      "Repair and recalculate identity-backed people links and related people metadata. This is normally automatic and safe to rerun.",
  },
  ocr: { title: "OCR", description: "Use machine learning to recognize text in images." },
  petDetection: { title: "Pet detection", description: "Detect cats and dogs in photos." },
  petRecognition: { title: "Pet recognition", description: "Recognize and group individual pets across photos." },
  classification: { title: "Auto-classification", description: "Automatically classify and tag photos." },
  qualityAnalysis: {
    title: "Quality analysis",
    description: "Score photos for sharpness and exposure, and detect screenshots, for Library Cleanup",
  },
  spatialScene: { title: "Spatial Scene", description: "Compute a depth map for each photo, used by Spatial Scene." },
  videoConversion: {
    title: "Transcode videos",
    description: "Transcode videos for wider compatibility with browsers and devices.",
  },
  storageTemplateMigration: {
    title: "Storage template migration",
    description: "Apply the current storage template to previously uploaded assets.",
  },
  migration: {
    title: "Migration",
    description: "Migrate thumbnails for assets and faces to the latest folder structure.",
  },
  backgroundTask: { title: "Background tasks" },
  storageBackendMigration: { title: "Storage backend migration" },
};

export const queueTitle = (name: QueueName) => QUEUE_INFO[name]?.title ?? name;

/** the machine learning jobs, as the servers report them, and the queue each one works for. */
export const ML_TASKS: Record<string, { label: string; queue?: QueueName }> = {
  "clip-visual": { label: "Smart search", queue: "smartSearch" },
  "clip-textual": { label: "Search queries" },
  "facial-recognition": { label: "Faces", queue: "faceDetection" },
  ocr: { label: "OCR", queue: "ocr" },
  "pet-detection": { label: "Pets", queue: "petDetection" },
  "depth-estimation": { label: "Spatial Scene", queue: "spatialScene" },
};

export const mlTaskLabel = (task: string) => ML_TASKS[task]?.label ?? task;

/** gallery's queue pages, `/admin/queues/thumbnail-generation` for `thumbnailGeneration`. */
export const queueHref = (name: QueueName) =>
  `/admin/queues/${name.replaceAll(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`)}`;

/** the queue a page's slug names, `fromQueueSlug`; the camel case name works too. */
export const queueFromSlug = (slug: string) =>
  slug.replaceAll(/-([a-z])/g, (_, letter: string) => letter.toUpperCase()) as QueueName;

/** the buttons of an idle queue: gallery's `QueuePanel`, `all` forces every asset, `missing` only new ones. */
export type QueueButtons = { all?: string; refresh?: string; missing: string; confirmAll?: string };

/** gallery's `ADMIN_VISIBLE_QUEUES`, external libraries left out. */
export const VISIBLE_QUEUES: [QueueName, QueueButtons][] = [
  ["thumbnailGeneration", { all: "All", missing: "Missing" }],
  ["metadataExtraction", { all: "All", missing: "Missing" }],
  ["sidecar", { all: "Sync", missing: "Discover" }],
  ["smartSearch", { all: "All", missing: "Missing" }],
  ["duplicateDetection", { all: "All", missing: "Missing" }],
  [
    "faceDetection",
    {
      all: "Reset",
      refresh: "Refresh",
      missing: "Missing",
      confirmAll: "Reprocess every face? This also clears named people.",
    },
  ],
  [
    "facialRecognition",
    { all: "Reset", missing: "Missing", confirmAll: "Reprocess every face? This also clears named people." },
  ],
  ["peopleBackfill", { missing: "Start" }],
  ["ocr", { all: "All", missing: "Missing" }],
  [
    "petDetection",
    {
      all: "Reset",
      missing: "Missing",
      confirmAll: "Reset pet detection? This deletes every detected pet and their faces before processing again.",
    },
  ],
  [
    "petRecognition",
    {
      all: "Reset",
      missing: "Missing",
      confirmAll:
        "Reprocess pet recognition? This deletes every named pet and their embeddings, and only runs again while pet detection is on.",
    },
  ],
  ["classification", { all: "All", missing: "Missing" }],
  ["qualityAnalysis", { all: "All", missing: "Missing" }],
  ["spatialScene", { all: "All", missing: "Missing" }],
  ["videoConversion", { all: "All", missing: "Missing" }],
  ["storageTemplateMigration", { missing: "Start" }],
  ["migration", { missing: "Start" }],
];

/** the manual jobs imora can run, from gallery's create job list. */
export const MANUAL_JOBS: [string, string][] = [
  ["person-cleanup", "Person cleanup"],
  ["user-cleanup", "User cleanup"],
  ["memory-cleanup", "Memory cleanup"],
  ["memory-create", "Memory generation"],
  ["integrity-missing-files", "Check for missing files"],
  ["integrity-untracked-files", "Check for untracked files"],
  ["integrity-checksum-mismatch", "Check for checksum mismatches"],
  ["integrity-missing-files-refresh", "Refresh missing file reports"],
  ["integrity-untracked-files-refresh", "Refresh untracked file reports"],
  ["integrity-checksum-mismatch-refresh", "Refresh checksum mismatch reports"],
  ["face-identity-backfill", "Face identity backfill"],
  ["face-suggestion-maintenance", "Face suggestion maintenance"],
  ["shared-space-person-metadata-backfill", "Space person metadata backfill"],
];

/** gallery's `getQueueJobTypeLabel`: fork job names get their own wording, others split at capitals. */
export function jobTypeLabel(name: string) {
  const labels: Record<string, string> = {
    FacialRecognition: "Facial recognition",
    FacialRecognitionQueueAll: "Facial recognition",
    FaceIdentityBackfill: "Face identity backfill",
    FaceSuggestionMaintenance: "Face suggestion maintenance",
    PersonSuggestionScan: "Personal face suggestion scan",
    PersonSuggestionScanQueueAll: "Personal face suggestion scan",
    PetRecognition: "Pet recognition",
    PetRecognitionQueueAll: "Pet recognition",
  };
  return labels[name] ?? name.replaceAll(/([a-z])([A-Z])/g, "$1 $2");
}

export type Snapshot = { at: number; queues?: Queue[] };

const [snapshots, setSnapshots] = createSignal<Snapshot[]>([]);
let timer: ReturnType<typeof setInterval> | undefined;
let listeners = 0;

/** gallery's `QueueManager`: one poll every 3 seconds while a page listens, the last 30 kept. */
export async function refreshQueues() {
  const queues = await api.list().catch(() => undefined);
  setSnapshots((list) => [...list, { at: Date.now(), queues }].slice(-30));
}

export function listenQueues() {
  listeners++;
  timer ??= setInterval(() => void refreshQueues(), 3000);
  void refreshQueues();
  return () => {
    listeners--;
    if (listeners === 0 && timer) {
      clearInterval(timer);
      timer = undefined;
    }
  };
}

export const queueSnapshots = snapshots;
export const latestQueues = () => snapshots().findLast((s) => s.queues)?.queues;
