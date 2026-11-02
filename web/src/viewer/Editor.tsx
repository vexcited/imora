import { createEffect, createMemo, createSignal, For, onCleanup, onSettled, Show, untrack } from "solid-js";
import IconX from "~icons/tabler/x";
import IconRotate from "~icons/tabler/rotate";
import IconRotateClockwise from "~icons/tabler/rotate-clockwise";
import IconFlipVertical from "~icons/tabler/flip-vertical";
import IconFlipHorizontal from "~icons/tabler/flip-horizontal";
import IconRestore from "~icons/tabler/restore";
import IconPlayerPlay from "~icons/tabler/player-play";
import IconPlayerPause from "~icons/tabler/player-pause";
import IconAdjustments from "~icons/tabler/adjustments-horizontal";
import IconCrop from "~icons/tabler/crop";
import { on } from "../realtime";
import { toast } from "../components/Toast";
import { type Adjust, adjusts, type Asset, type Edit, edits, originalPreviewUrl, type Trim, trims } from "./api";

type Rect = { x: number; y: number; w: number; h: number };
type Handle = "move" | "n" | "s" | "e" | "w" | "ne" | "nw" | "se" | "sw";

const FULL: Rect = { x: 0, y: 0, w: 1, h: 1 };
const RATIOS = [
  { label: "Free", value: "free" },
  { label: "Original", value: "original" },
  { label: "Square", value: "1:1" },
  { label: "4:3", value: "4:3" },
  { label: "3:2", value: "3:2" },
  { label: "16:9", value: "16:9" },
];

/** the photo's size as uploaded, sideways orientations swapped like gallery's `getDimensions`. */
function originalSize(asset: Asset) {
  const exif = asset.exifInfo;
  let width = exif?.exifImageWidth ?? asset.width ?? 1;
  let height = exif?.exifImageHeight ?? asset.height ?? 1;
  if (["5", "6", "7", "8"].includes(String(exif?.orientation ?? ""))) [width, height] = [height, width];
  return { width, height };
}

/**
 * a point of the edited picture back in the photo: the server mirrors the photo, then turns it
 * clockwise, so this undoes the turn, then the mirror. coordinates are fractions of each side.
 */
function toOriginal(u: number, v: number, rotation: number, flipH: boolean, flipV: boolean) {
  let [p, q] = [u, v];
  if (rotation === 90) [p, q] = [v, 1 - u];
  else if (rotation === 180) [p, q] = [1 - u, 1 - v];
  else if (rotation === 270) [p, q] = [1 - v, u];
  return [flipH ? 1 - p : p, flipV ? 1 - q : q];
}

function toDisplay(p: number, q: number, rotation: number, flipH: boolean, flipV: boolean) {
  const [a, b] = [flipH ? 1 - p : p, flipV ? 1 - q : q];
  if (rotation === 90) return [1 - b, a];
  if (rotation === 180) return [1 - a, 1 - b];
  if (rotation === 270) return [b, 1 - a];
  return [a, b];
}

function mapRect(rect: Rect, map: (x: number, y: number) => number[]): Rect {
  const [x1, y1] = map(rect.x, rect.y);
  const [x2, y2] = map(rect.x + rect.w, rect.y + rect.h);
  return { x: Math.min(x1, x2), y: Math.min(y1, y2), w: Math.abs(x2 - x1), h: Math.abs(y2 - y1) };
}

const clamp = (value: number, min: number, max: number) => Math.min(Math.max(value, min), max);

const NEUTRAL: Adjust = { exposure: 0, contrast: 0, saturation: 0, invert: false };
const SLIDERS = [
  { key: "exposure", label: "Exposure" },
  { key: "contrast", label: "Contrast" },
  { key: "saturation", label: "Saturation" },
] as const;

const sameAdjust = (a: Adjust, b: Adjust) =>
  a.exposure === b.exposure && a.contrast === b.contrast && a.saturation === b.saturation && a.invert === b.invert;

/** gallery's `imageAdjustFilter`: the server renders the saved files with the same functions in this order. */
const adjustFilter = ({ exposure, contrast, saturation, invert }: Adjust) =>
  [
    saturation === 0 ? "" : `saturate(${1 + saturation / 100})`,
    invert ? "invert(1)" : "",
    exposure === 0 ? "" : `brightness(${1 + exposure / 100})`,
    contrast === 0 ? "" : `contrast(${1 + contrast / 100})`,
  ]
    .filter(Boolean)
    .join(" ");

/** gallery's editor: crop, turn and mirror a photo, or trim a video, saved as non destructive edits. */
export default function Editor(props: { asset: Asset; onClose: () => void; onSaved: () => void }) {
  // the asset is fixed for the editor's lifetime.
  const video = untrack(() => props.asset.type === "VIDEO");
  const original = untrack(() => originalSize(props.asset));
  const [rotation, setRotation] = createSignal(0);
  const [flipH, setFlipH] = createSignal(false);
  const [flipV, setFlipV] = createSignal(false);
  const [crop, setCrop] = createSignal<Rect>(FULL);
  const [ratio, setRatio] = createSignal("free");
  const [start, setStart] = createSignal(0);
  const [end, setEnd] = createSignal(0);
  const [duration, setDuration] = createSignal(0);
  const [playing, setPlaying] = createSignal(false);
  const [had, setHad] = createSignal(false);
  const [loaded, setLoaded] = createSignal(false);
  const [saving, setSaving] = createSignal(false);
  const [changed, setChanged] = createSignal(false);
  const [mode, setMode] = createSignal<"adjust" | "crop">("adjust");
  const [adjust, setAdjust] = createSignal<Adjust>(NEUTRAL);
  const [savedAdjust, setSavedAdjust] = createSignal<Adjust>(NEUTRAL);
  const adjusted = () => !sameAdjust(adjust(), savedAdjust());
  const [box, setBox] = createSignal({ width: 0, height: 0 });
  let image!: HTMLImageElement;
  let canvas!: HTMLCanvasElement;
  let stage!: HTMLDivElement;
  let player!: HTMLVideoElement;

  // the display size of the turned photo, what the crop box is drawn over.
  const turned = () => (rotation() % 180 === 0 ? original : { width: original.height, height: original.width });

  onSettled(() => {
    if (video) {
      void trims
        .get(props.asset.id)
        .then((trim) => {
          if (!trim) return;
          setHad(true);
          setStart(trim.startTime);
          setEnd(trim.endTime);
        })
        .catch(() => toast("This video's trim could not be loaded"));
    } else {
      void edits
        .get(props.asset.id)
        .then(({ edits: list }) => {
          setHad(list.length > 0);
          let [r, h, v] = [0, false, false];
          let cropped: Rect | undefined;
          for (const edit of list) {
            if (edit.action === "rotate") r = edit.parameters.angle;
            if (edit.action === "mirror" && edit.parameters.axis === "horizontal") h = !h;
            if (edit.action === "mirror" && edit.parameters.axis === "vertical") v = !v;
            if (edit.action === "crop") {
              const { x, y, width, height } = edit.parameters;
              cropped = {
                x: x / original.width,
                y: y / original.height,
                w: width / original.width,
                h: height / original.height,
              };
            }
          }
          setRotation(r);
          setFlipH(h);
          setFlipV(v);
          if (cropped) setCrop(mapRect(cropped, (x, y) => toDisplay(x, y, r, h, v)));
        })
        .catch(() => toast("This photo's edits could not be loaded"));
      void adjusts
        .get(props.asset.id)
        .then((value) => {
          setAdjust(value);
          setSavedAdjust(value);
        })
        .catch(() => toast("This photo's adjustments could not be loaded"));
    }
    const resize = () => setBox({ width: stage.clientWidth, height: stage.clientHeight });
    resize();
    const observer = new ResizeObserver(resize);
    observer.observe(stage);
    const keys = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        props.onClose();
      }
    };
    addEventListener("keydown", keys, true);
    return () => {
      observer.disconnect();
      removeEventListener("keydown", keys, true);
    };
  });

  // the turned photo fitted in the stage, in css pixels.
  const fitted = createMemo(() => {
    const { width, height } = turned();
    const { width: bw, height: bh } = box();
    const scale = Math.min((bw - 48) / width, (bh - 48) / height);
    return { width: Math.max(1, width * scale), height: Math.max(1, height * scale) };
  });

  createEffect(
    () => ({ size: fitted(), r: rotation(), h: flipH(), v: flipV(), ready: loaded() }),
    ({ size, r, h, v, ready }) => {
      if (video || !ready || !canvas) return;
      const ratio = devicePixelRatio || 1;
      canvas.width = Math.round(size.width * ratio);
      canvas.height = Math.round(size.height * ratio);
      const context = canvas.getContext("2d");
      if (!context) return;
      const sideways = r % 180 !== 0;
      const [w, hgt] = sideways ? [canvas.height, canvas.width] : [canvas.width, canvas.height];
      context.setTransform(1, 0, 0, 1, 0, 0);
      context.clearRect(0, 0, canvas.width, canvas.height);
      context.translate(canvas.width / 2, canvas.height / 2);
      context.rotate((r * Math.PI) / 180);
      context.scale(h ? -1 : 1, v ? -1 : 1);
      context.drawImage(image, -w / 2, -hgt / 2, w, hgt);
    },
  );

  const aspect = (value = ratio()) => {
    if (value === "free") return undefined;
    if (value === "original") return turned().width / turned().height;
    const [a, b] = value.split(":").map(Number);
    return a / b;
  };

  // the largest centered box of the chosen shape, in fractions of the turned photo.
  const fit = (shape: number) => {
    const { width, height } = turned();
    let w = 1;
    let h = width / shape / height;
    if (h > 1) {
      h = 1;
      w = (height * shape) / width;
    }
    return { x: (1 - w) / 2, y: (1 - h) / 2, w, h };
  };

  const chooseRatio = (value: string) => {
    setRatio(value);
    setChanged(true);
    // a signal read right after its write still returns the old value in solid 2.
    const shape = aspect(value);
    setCrop(shape ? fit(shape) : FULL);
  };

  const turn = (clockwise: boolean) => {
    setChanged(true);
    setRotation((r) => (r + (clockwise ? 90 : 270)) % 360);
    setCrop((c) =>
      clockwise ? { x: 1 - (c.y + c.h), y: c.x, w: c.h, h: c.w } : { x: c.y, y: 1 - (c.x + c.w), w: c.h, h: c.w },
    );
  };

  // gallery mirrors the photo itself, so a flip across the turned picture swaps axes when sideways.
  const flip = (across: "horizontal" | "vertical") => {
    setChanged(true);
    const sideways = rotation() % 180 !== 0;
    const axis = sideways ? (across === "horizontal" ? "vertical" : "horizontal") : across;
    if (axis === "horizontal") setFlipH((f) => !f);
    else setFlipV((f) => !f);
    setCrop((c) => (across === "horizontal" ? { ...c, x: 1 - (c.x + c.w) } : { ...c, y: 1 - (c.y + c.h) }));
  };

  const reset = () => {
    setChanged(true);
    setRotation(0);
    setFlipH(false);
    setFlipV(false);
    setRatio("free");
    setCrop(FULL);
    setStart(0);
    setEnd(duration());
    setAdjust(NEUTRAL);
  };

  // dragging the crop box or one of its handles.
  const drag = (handle: Handle, event: PointerEvent) => {
    event.preventDefault();
    event.stopPropagation();
    const target = event.currentTarget as HTMLElement;
    target.setPointerCapture(event.pointerId);
    const from = { x: event.clientX, y: event.clientY, rect: crop() };
    const { width, height } = fitted();
    const minimum = 24;
    const move = (e: PointerEvent) => {
      const dx = (e.clientX - from.x) / width;
      const dy = (e.clientY - from.y) / height;
      const r = from.rect;
      if (handle === "move") {
        setCrop({ ...r, x: clamp(r.x + dx, 0, 1 - r.w), y: clamp(r.y + dy, 0, 1 - r.h) });
      } else {
        let [x1, y1, x2, y2] = [r.x, r.y, r.x + r.w, r.y + r.h];
        if (handle.includes("w")) x1 = clamp(x1 + dx, 0, x2 - minimum / width);
        if (handle.includes("e")) x2 = clamp(x2 + dx, x1 + minimum / width, 1);
        if (handle.includes("n")) y1 = clamp(y1 + dy, 0, y2 - minimum / height);
        if (handle.includes("s")) y2 = clamp(y2 + dy, y1 + minimum / height, 1);
        const shape = aspect();
        if (shape) {
          // keep the shape, in pixels of the turned photo, growing from the fixed corner.
          const w = (x2 - x1) * width;
          const h = w / shape;
          const fixedTop = handle.includes("s") || handle === "e" || handle === "w";
          let top = fixedTop ? y1 : y2 - h / height;
          let bottom = fixedTop ? y1 + h / height : y2;
          if (bottom > 1 || top < 0) {
            const room = fixedTop ? 1 - y1 : y2;
            const width2 = room * height * shape;
            if (handle.includes("w")) x1 = x2 - width2 / width;
            else x2 = x1 + width2 / width;
            top = fixedTop ? y1 : 0;
            bottom = fixedTop ? 1 : y2;
          }
          [y1, y2] = [top, bottom];
        }
        setCrop({ x: x1, y: y1, w: x2 - x1, h: y2 - y1 });
      }
      setChanged(true);
    };
    const up = () => {
      target.removeEventListener("pointermove", move);
      target.removeEventListener("pointerup", up);
      target.removeEventListener("pointercancel", up);
    };
    target.addEventListener("pointermove", move);
    target.addEventListener("pointerup", up);
    target.addEventListener("pointercancel", up);
  };

  /** gallery's `getEdits`: crop in the photo's pixels, then the mirrors, then the turn. */
  const build = (): Edit[] => {
    const list: Edit[] = [];
    const c = crop();
    const { width, height } = fitted();
    if (Math.abs(c.w - 1) * width > 2 || Math.abs(c.h - 1) * height > 2) {
      const r = mapRect(c, (x, y) => toOriginal(x, y, rotation(), flipH(), flipV()));
      const x = clamp(Math.round(r.x * original.width), 0, original.width - 1);
      const y = clamp(Math.round(r.y * original.height), 0, original.height - 1);
      list.push({
        action: "crop",
        parameters: {
          x,
          y,
          width: clamp(Math.round(r.w * original.width), 1, original.width - x),
          height: clamp(Math.round(r.h * original.height), 1, original.height - y),
        },
      });
    }
    if (flipH()) list.push({ action: "mirror", parameters: { axis: "horizontal" } });
    if (flipV()) list.push({ action: "mirror", parameters: { axis: "vertical" } });
    if (rotation() !== 0) list.push({ action: "rotate", parameters: { angle: rotation() as 90 | 180 | 270 } });
    return list;
  };

  // gallery waits for the edited files before showing them.
  const ready = (timeout: number) =>
    new Promise<void>((resolve) => {
      const stop = on("AssetEditReadyV2", (event) => {
        if (event.asset.id !== props.asset.id) return;
        clearTimeout(timer);
        stop();
        resolve();
      });
      const timer = setTimeout(() => {
        stop();
        resolve();
      }, timeout);
    });

  /** the kept part of the video, `undefined` for the whole of it. */
  const trimmed = (): Trim | undefined => {
    const whole = start() <= 0.01 && end() >= duration() - 0.01;
    return whole || duration() === 0 ? undefined : { startTime: start(), endTime: end() };
  };

  const save = async () => {
    const range = video ? trimmed() : undefined;
    const list = video ? [] : build();
    const colours = !video && adjusted();
    // like gallery, crop, rotate and mirror save whenever the adjustment did not change.
    const geometry = !colours || changed();
    if (!colours && !range && list.length === 0 && !had()) {
      props.onClose();
      return;
    }
    setSaving(true);
    try {
      const id = props.asset.id;
      if (colours) {
        // one edit job at a time, so the next save waits for this one's files.
        const waiting = ready(10_000);
        const value = adjust();
        await (sameAdjust(value, NEUTRAL) ? adjusts.remove(id) : adjusts.save(id, value));
        setSavedAdjust(value);
        await waiting;
      }
      if (geometry) {
        const waiting = ready(video ? 30_000 : 10_000);
        await (video
          ? range
            ? trims.save(id, range)
            : trims.remove(id)
          : list.length === 0
            ? edits.remove(id)
            : edits.save(id, list));
        await waiting;
      }
      toast("Edits applied");
      props.onSaved();
    } catch (error) {
      toast(error instanceof Error ? error.message : "The edits could not be saved");
    } finally {
      setSaving(false);
    }
  };

  const close = () => {
    if ((changed() || adjusted()) && !confirm("Discard your edits?")) return;
    props.onClose();
  };

  // the trim range loops while previewing.
  const tick = () => {
    if (!player) return;
    if (player.currentTime >= end() || player.currentTime < start()) player.currentTime = start();
  };
  onCleanup(() => player?.pause());

  const tool =
    "grid size-9 place-items-center rounded-lg text-white/85 transition-colors hover:bg-white/12 hover:text-white";
  const handles: Handle[] = ["nw", "n", "ne", "e", "se", "s", "sw", "w"];
  const handlePosition: Record<Handle, string> = {
    nw: "-left-1.5 -top-1.5 cursor-nwse-resize",
    n: "left-1/2 -top-1.5 -translate-x-1/2 cursor-ns-resize",
    ne: "-right-1.5 -top-1.5 cursor-nesw-resize",
    e: "-right-1.5 top-1/2 -translate-y-1/2 cursor-ew-resize",
    se: "-right-1.5 -bottom-1.5 cursor-nwse-resize",
    s: "left-1/2 -bottom-1.5 -translate-x-1/2 cursor-ns-resize",
    sw: "-left-1.5 -bottom-1.5 cursor-nesw-resize",
    w: "-left-1.5 top-1/2 -translate-y-1/2 cursor-ew-resize",
    move: "",
  };
  const time = (seconds: number) => {
    const s = Math.max(0, seconds);
    return `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, "0")}.${Math.floor((s % 1) * 10)}`;
  };

  const cropPanel = () => (
    <>
      <button class={tool} aria-label="Rotate left" title="Rotate left" onClick={() => turn(false)}>
        <IconRotate class="size-5" />
      </button>
      <button class={tool} aria-label="Rotate right" title="Rotate right" onClick={() => turn(true)}>
        <IconRotateClockwise class="size-5" />
      </button>
      <button class={tool} aria-label="Flip horizontally" title="Flip horizontally" onClick={() => flip("horizontal")}>
        <IconFlipVertical class="size-5" />
      </button>
      <button class={tool} aria-label="Flip vertically" title="Flip vertically" onClick={() => flip("vertical")}>
        <IconFlipHorizontal class="size-5" />
      </button>
      <span class="mx-1 h-6 w-px bg-white/20" />
      <For each={RATIOS}>
        {(option) => (
          <button
            class={[
              "rounded-full px-3 py-1 text-xs",
              ratio() === option.value ? "bg-white text-black" : "bg-white/10 text-white/80 hover:bg-white/20",
            ]}
            onClick={() => chooseRatio(option.value)}
          >
            {option.label}
          </button>
        )}
      </For>
    </>
  );

  const adjustPanel = () => (
    <div class="flex w-full max-w-md flex-col gap-1.5">
      <For each={SLIDERS}>
        {(slider) => (
          <label class="flex items-center gap-3 text-xs text-white/60">
            <span class="w-18">{slider.label}</span>
            <input
              class="flex-1 accent-lavender-400"
              type="range"
              min="-100"
              max="100"
              step="1"
              value={adjust()[slider.key]}
              title="Double click to reset"
              onInput={(event) => setAdjust((a) => ({ ...a, [slider.key]: Number(event.currentTarget.value) }))}
              onDblClick={() => setAdjust((a) => ({ ...a, [slider.key]: 0 }))}
            />
            <span class="w-8 text-right tabular-nums text-white/80">{adjust()[slider.key]}</span>
          </label>
        )}
      </For>
      <div class="flex justify-center pt-1">
        <button
          class={[
            "rounded-full px-3 py-1 text-xs",
            adjust().invert ? "bg-white text-black" : "bg-white/10 text-white/80 hover:bg-white/20",
          ]}
          aria-pressed={adjust().invert ? "true" : "false"}
          onClick={() => setAdjust((a) => ({ ...a, invert: !a.invert }))}
        >
          Invert (film negative)
        </button>
      </div>
    </div>
  );

  // the viewer is already a fixed layer over the page, and events do not cross nested portals.
  return (
    <div
      class="fixed inset-0 z-60 flex flex-col bg-black text-white"
      role="dialog"
      aria-label={video ? "Trim video" : "Edit photo"}
    >
      <header class="flex items-center gap-2 px-3 py-2">
        <button class={tool} aria-label="Cancel" onClick={close}>
          <IconX class="size-5" />
        </button>
        <p class="flex-1 text-sm font-semibold">{video ? "Trim video" : "Edit photo"}</p>
        <button
          class="rounded-lg px-3 py-1.5 text-sm text-white/80 hover:bg-white/12"
          onClick={reset}
          disabled={saving()}
        >
          <span class="inline-flex items-center gap-1.5">
            <IconRestore class="size-4" /> Reset
          </span>
        </button>
        <button class="btn-primary" disabled={saving()} onClick={() => void save()}>
          {saving() ? "Saving..." : "Save"}
        </button>
      </header>

      <div ref={stage} class="relative grid min-h-0 flex-1 place-items-center overflow-hidden">
        <Show
          when={!video}
          fallback={
            <video
              ref={player}
              class="max-h-full max-w-full"
              src={`/api/assets/${props.asset.id}/original`}
              playsinline
              onLoadedMetadata={(event) => {
                const total = event.currentTarget.duration;
                setDuration(total);
                if (end() === 0 || end() > total) setEnd(total);
                event.currentTarget.currentTime = start();
              }}
              onTimeUpdate={tick}
              onPlay={() => setPlaying(true)}
              onPause={() => setPlaying(false)}
            />
          }
        >
          <img
            ref={image}
            class="hidden"
            src={originalPreviewUrl(props.asset.id, props.asset.thumbhash)}
            alt=""
            onLoad={() => setLoaded(true)}
          />
          <div class="relative" style={{ width: `${fitted().width}px`, height: `${fitted().height}px` }}>
            <canvas
              ref={canvas}
              class="size-full"
              style={{ width: `${fitted().width}px`, height: `${fitted().height}px`, filter: adjustFilter(adjust()) }}
            />
            <Show when={loaded() && mode() === "crop"}>
              <div
                class="absolute cursor-move border-2 border-white shadow-[0_0_0_9999px_rgba(0,0,0,0.55)]"
                style={{
                  left: `${crop().x * 100}%`,
                  top: `${crop().y * 100}%`,
                  width: `${crop().w * 100}%`,
                  height: `${crop().h * 100}%`,
                }}
                onPointerDown={(event) => drag("move", event)}
              >
                <div class="pointer-events-none absolute inset-0 grid grid-cols-3 grid-rows-3">
                  <For each={Array.from({ length: 9 })}>{() => <div class="border border-white/25" />}</For>
                </div>
                <For each={handles}>
                  {(handle) => (
                    <span
                      class={["absolute size-3 rounded-sm border border-black/40 bg-white", handlePosition[handle]]}
                      onPointerDown={(event) => drag(handle, event)}
                    />
                  )}
                </For>
              </div>
            </Show>
          </div>
        </Show>
      </div>

      <footer class="flex flex-wrap items-center justify-center gap-2 px-3 pb-[max(env(safe-area-inset-bottom),12px)] pt-2">
        <Show
          when={!video}
          fallback={
            <div class="flex w-full max-w-2xl flex-col gap-2">
              <div class="flex items-center gap-3 text-xs tabular-nums text-white/70">
                <button
                  class={tool}
                  aria-label={playing() ? "Pause" : "Play"}
                  onClick={() => (player.paused ? void player.play() : player.pause())}
                >
                  {playing() ? <IconPlayerPause class="size-5" /> : <IconPlayerPlay class="size-5" />}
                </button>
                <span>{time(start())}</span>
                <span class="flex-1 text-center">{time(end() - start())} kept</span>
                <span>{time(end())}</span>
              </div>
              <label class="flex items-center gap-3 text-xs text-white/60">
                <span class="w-10">Start</span>
                <input
                  class="flex-1 accent-lavender-400"
                  type="range"
                  min="0"
                  max={duration()}
                  step="0.05"
                  value={start()}
                  onInput={(event) => {
                    const value = Math.min(Number(event.currentTarget.value), end() - 0.1);
                    setStart(Math.max(0, value));
                    setChanged(true);
                    player.currentTime = start();
                  }}
                />
              </label>
              <label class="flex items-center gap-3 text-xs text-white/60">
                <span class="w-10">End</span>
                <input
                  class="flex-1 accent-lavender-400"
                  type="range"
                  min="0"
                  max={duration()}
                  step="0.05"
                  value={end()}
                  onInput={(event) => {
                    const value = Math.max(Number(event.currentTarget.value), start() + 0.1);
                    setEnd(Math.min(duration(), value));
                    setChanged(true);
                    player.currentTime = Math.max(start(), end() - 1);
                  }}
                />
              </label>
            </div>
          }
        >
          <div class="flex w-full justify-center">
            <div class="flex rounded-full bg-white/10 p-0.5 text-xs" role="tablist">
              <For each={["adjust", "crop"] as const}>
                {(option) => (
                  <button
                    role="tab"
                    aria-selected={mode() === option ? "true" : "false"}
                    class={[
                      "inline-flex items-center gap-1.5 rounded-full px-3 py-1",
                      mode() === option ? "bg-white text-black" : "text-white/80 hover:text-white",
                    ]}
                    onClick={() => setMode(option)}
                  >
                    {option === "adjust" ? <IconAdjustments class="size-4" /> : <IconCrop class="size-4" />}
                    {option === "adjust" ? "Adjust" : "Crop"}
                  </button>
                )}
              </For>
            </div>
          </div>
          <Show when={mode() === "crop"} fallback={adjustPanel()}>
            {cropPanel()}
          </Show>
        </Show>
      </footer>
    </div>
  );
}
