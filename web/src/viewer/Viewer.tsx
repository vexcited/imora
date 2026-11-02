// the full screen asset viewer, laid over whatever page opened it.

import { Portal } from "@solidjs/web";
import { createEffect, createMemo, createSignal, For, onSettled, Show, untrack } from "solid-js";
import IconArchive from "~icons/tabler/archive";
import IconArchiveOff from "~icons/tabler/archive-off";
import IconArrowLeft from "~icons/tabler/arrow-left";
import IconAdjustments from "~icons/tabler/adjustments-horizontal";
import IconChevronLeft from "~icons/tabler/chevron-left";
import IconChevronRight from "~icons/tabler/chevron-right";
import IconDots from "~icons/tabler/dots";
import IconDownload from "~icons/tabler/download";
import IconHeart from "~icons/tabler/heart";
import IconHeartFilled from "~icons/tabler/heart-filled";
import IconInfo from "~icons/tabler/info-circle";
import IconAlbum from "~icons/tabler/library-photo";
import IconLink from "~icons/tabler/link";
import IconLive from "~icons/tabler/live-photo";
import IconLock from "~icons/tabler/lock";
import IconLockOpen from "~icons/tabler/lock-open";
import IconAlbumOff from "~icons/tabler/album-off";
import IconCover from "~icons/tabler/photo-star";
import IconText from "~icons/tabler/text-scan-2";
import IconSpatial from "~icons/tabler/cube";
import IconRestore from "~icons/tabler/restore";
import IconTrash from "~icons/tabler/trash";
import IconSimilar from "~icons/tabler/photo-search";
import IconTag from "~icons/tabler/face-id";
import IconKeep from "~icons/tabler/pin";
import IconPrimary from "~icons/tabler/photo-check";
import IconStackRemove from "~icons/tabler/photo-minus";
import IconUnstack from "~icons/tabler/stack-pop";
import IconStackUpload from "~icons/tabler/stack-push";

import AlbumPicker from "../albums/AlbumPicker";
import { on } from "../realtime";
import { albums, type Album } from "../albums/api";
import type { User } from "../api";
import Spinner from "../components/Spinner";
import { toast } from "../components/Toast";
import { originalUrl, sharedLinks, type ShareAuth } from "../sharing/api";
import LinkDialog from "../sharing/LinkDialog";
import ConfirmDialog from "../components/ConfirmDialog";
import MoveDialog, { type Move } from "../locked/MoveDialog";
import { getFeatures } from "../queries";
import { searchUrl } from "../search/terms";
import { assetCount, deletePrompt } from "../trash";
import { thumbnailUrl } from "../timeline/api";
import { pickFiles, uploadFiles } from "../upload/uploads";
import { type Asset, assets, type AssetChanges, mediaUrl, type OcrBox, playbackUrl, stacks } from "./api";
import VideoPlayer from "./VideoPlayer";
import Editor from "./Editor";
import { displayName, faces as faceApi, people, type AssetFace, type Person } from "../people/api";
import PersonPicker from "../people/PersonPicker";
import DetailPanel from "./DetailPanel";
import { formatShortDay, formatTime, takenAt } from "./format";
import PhotoView, { type DrawnBox } from "./PhotoView";
import SpatialScene from "./spatial/SpatialScene";
import { requestTilt, supportsWebGL2 } from "./spatial/support";
import { flyingIn, zoomIn, zoomOut } from "./zoom";

/** an asset next to the open one, with what its preview url needs. */
export type Neighbor = { id: string; thumbhash: string | null };

export type Change = "trash" | "archive" | "unarchive" | "lock" | "unlock" | "delete" | "restore";

export type ViewerProps = {
  id: string;
  share?: ShareAuth;
  me?: User;
  /** `month` is the asset's timeline bucket, known once the asset loaded. */
  neighbor: (id: string, step: 1 | -1, month?: string) => Promise<Neighbor | undefined>;
  onNavigate: (id: string) => void;
  onClose: (id: string) => void;
  /** whether the open list loses an asset after `change`, trashing from photos does. */
  leaves?: (change: Change) => boolean;
  onRemoved?: (ids: string[]) => void;
  /** a stack or an edit changed, the open list shows other photos or thumbnails for it. */
  onChanged?: () => void;
  /** the open list buckets by date added, like recently added. */
  byAdded?: boolean;
  allowDownload?: boolean;
  album?: {
    id: string;
    name: string;
    /** owners and editors can take assets out. */
    canEdit: boolean;
    isOwner: boolean;
    onCover?: (assetId: string) => void;
  };
};

/** a video duration in milliseconds, from gallery's `H:MM:SS.ffffff` or a number of seconds. */
function durationMs(duration: string | number | null | undefined) {
  if (typeof duration === "number") return duration * 1000;
  if (!duration) return 0;
  const [hours, minutes, seconds] = duration.split(":").map(Number);
  return ((hours || 0) * 3600 + (minutes || 0) * 60 + (seconds || 0)) * 1000;
}

const INFO_KEY = "imora.viewer.info";

function readInfo() {
  try {
    return localStorage.getItem(INFO_KEY) === "1";
  } catch {
    return false;
  }
}

function writeInfo(open: boolean) {
  try {
    localStorage.setItem(INFO_KEY, open ? "1" : "0");
  } catch {
    // private windows can refuse storage, the panel then just forgets.
  }
}

const preload = (neighbor: Neighbor | undefined, share?: ShareAuth) => {
  if (neighbor) new Image().src = mediaUrl(neighbor.id, "preview", share, neighbor.thumbhash);
};

export default function Viewer(props: ViewerProps) {
  const [asset, setAsset] = createSignal<Asset>();
  const [failed, setFailed] = createSignal<string>();
  // a stacked asset picked from the strip, shown in place of the one in the url.
  const [stackPick, setStackPick] = createSignal<string>();
  const [stack, setStack] = createSignal<Asset[]>();
  // a strip item under the pointer, shown until the pointer leaves, like gallery's stack preview.
  const [hovered, setHovered] = createSignal<Asset>();
  const displayed = createMemo(() => hovered() ?? asset());
  const [ocr, setOcr] = createSignal<OcrBox[]>();
  const [showOcr, setShowOcr] = createSignal(false);
  // the photo shown as a spatial scene, by id so moving to another one leaves it.
  const [spatial, setSpatial] = createSignal<string>();
  const [inAlbums, setInAlbums] = createSignal<Album[]>();
  const [info, setInfo] = createSignal(readInfo());
  const [previous, setPrevious] = createSignal<Neighbor>();
  const [next, setNext] = createSignal<Neighbor>();
  const [zoomed, setZoomed] = createSignal(false);
  const [live, setLive] = createSignal(false);
  const [picking, setPicking] = createSignal(false);
  const [linking, setLinking] = createSignal(false);
  const [chrome, setChrome] = createSignal(true);
  // the face editor: the faces of the photo and the one being named.
  const [tagging, setTagging] = createSignal(false);
  const [assetFaces, setAssetFaces] = createSignal<AssetFace[]>([]);
  const [naming, setNaming] = createSignal<
    { face: AssetFace } | { box: DrawnBox; natural: { width: number; height: number } }
  >();

  const shownId = () => stackPick() ?? props.id;
  const signedIn = () => !!props.me && !props.share;
  const owns = () => signedIn() && asset()?.ownerId === props.me?.id;
  const canDownload = () => (props.share ? !!props.allowDownload : true);
  const isVideo = () => asset()?.type === "VIDEO";

  // each asset is fetched once it is shown, late answers for assets already left are dropped.
  let token = 0;
  createEffect(
    () => shownId(),
    (id) =>
      untrack(() => {
        const mine = ++token;
        setFailed(undefined);
        setOcr(undefined);
        setLive(false);
        assets
          .get(id, props.share)
          .then((loaded) => {
            if (mine !== token) return;
            setAsset(loaded);
            if (!signedIn()) return;
            if (loaded.type === "IMAGE") {
              assets
                .ocr(id)
                .then((boxes) => mine === token && setOcr(boxes))
                .catch(() => undefined);
            }
            albums
              .list({ assetId: id })
              .then((list) => mine === token && setInAlbums(list))
              .catch(() => undefined);
          })
          .catch((error: Error) => mine === token && setFailed(error.message));
      }),
  );

  // the stack strip belongs to the asset in the url, picks inside it keep it.
  createEffect(
    () => props.id,
    () => {
      setStackPick(undefined);
      setStack(undefined);
      setHovered(undefined);
      setZoomed(false);
    },
  );

  createEffect(
    () => (stackPick() ? undefined : asset()),
    (current) =>
      untrack(() => {
        if (!current?.stack || current.stack.assetCount < 2 || !signedIn()) return;
        const id = current.id;
        assets
          .stack(current.stack.id)
          .then((found) => props.id === id && setStack(ordered(found)))
          .catch(() => undefined);
      }),
  );

  // what the arrows lead to, found once the url settles and warmed in the browser cache.
  // looked up again once the asset loaded, its month lets a deep link find its place.
  let neighborsOf: string | undefined;
  createEffect(
    () => {
      const current = asset();
      const date = props.byAdded ? current?.createdAt : current?.localDateTime;
      const month = current?.id === props.id ? `${date?.slice(0, 7)}-01` : undefined;
      return [props.id, month] as const;
    },
    ([id, month]) =>
      untrack(() => {
        if (neighborsOf !== id) {
          neighborsOf = id;
          setPrevious(undefined);
          setNext(undefined);
        }
        props.neighbor(id, -1, month).then((found) => {
          if (props.id !== id || !found) return;
          setPrevious(found);
          preload(found, props.share);
        });
        props.neighbor(id, 1, month).then((found) => {
          if (props.id !== id || !found) return;
          setNext(found);
          preload(found, props.share);
        });
      }),
  );

  const go = (step: 1 | -1) => {
    const target = step > 0 ? next() : previous();
    if (target) props.onNavigate(target.id);
  };

  let root!: HTMLDivElement;
  const opened = untrack(() => props.id);
  const flying = flyingIn(opened);
  onSettled(() => void zoomIn(root, opened));

  const close = () => {
    zoomOut(root, props.id);
    props.onClose(props.id);
  };

  const loadFaces = async () => {
    const current = asset();
    if (!current) return;
    try {
      setAssetFaces(await faceApi.forAsset(current.id));
    } catch (error) {
      toast((error as Error).message);
    }
  };

  // the editor opens on the photo shown and closes when another one is.
  createEffect(
    () => (tagging() ? asset()?.id : undefined),
    (id) => {
      setAssetFaces([]);
      if (id) void untrack(loadFaces);
    },
  );
  createEffect(
    () => shownId(),
    () => {
      setTagging(false);
      setNaming(undefined);
    },
  );

  const faceOverlays = createMemo(() =>
    tagging()
      ? assetFaces().map((face) => ({
          id: face.id,
          label: face.person ? displayName(face.person) : "Unknown",
          x: face.boundingBoxX1 / face.imageWidth,
          y: face.boundingBoxY1 / face.imageHeight,
          width: (face.boundingBoxX2 - face.boundingBoxX1) / face.imageWidth,
          height: (face.boundingBoxY2 - face.boundingBoxY1) / face.imageHeight,
        }))
      : undefined,
  );

  /** puts the face being named on `person`, drawing it first when it is new. */
  const name = async (person: Person) => {
    const pending = naming();
    const current = asset();
    setNaming(undefined);
    if (!pending || !current) return;
    try {
      if ("face" in pending) {
        await faceApi.reassign(pending.face.id, person.id);
      } else {
        const { box, natural } = pending;
        await faceApi.create({
          personId: person.id,
          assetId: current.id,
          imageWidth: natural.width,
          imageHeight: natural.height,
          x: Math.round(box.x * natural.width),
          y: Math.round(box.y * natural.height),
          width: Math.round(box.width * natural.width),
          height: Math.round(box.height * natural.height),
        });
      }
      toast(`Tagged ${displayName(person)}`);
      await loadFaces();
      const updated = await assets.get(current.id, props.share);
      if (asset()?.id === updated.id) setAsset(updated);
    } catch (error) {
      toast((error as Error).message);
    }
  };

  const removeFace = async () => {
    const pending = naming();
    setNaming(undefined);
    if (!pending || !("face" in pending)) return;
    try {
      await faceApi.remove(pending.face.id);
      await loadFaces();
      const current = asset();
      if (current) setAsset(await assets.get(current.id, props.share));
    } catch (error) {
      toast((error as Error).message);
    }
  };

  const toggleInfo = () => {
    const open = !info();
    setInfo(open);
    writeInfo(open);
  };

  const update = async (changes: AssetChanges) => {
    const current = asset();
    if (!current) return;
    try {
      const updated = await assets.update(current.id, changes);
      if (asset()?.id === updated.id) setAsset(updated);
    } catch (error) {
      toast((error as Error).message);
    }
  };

  /** the next asset to show once the open one leaves the list. */
  const leave = async (change: Change) => {
    const id = props.id;
    if (!props.leaves?.(change)) return;
    const target = next() ?? previous();
    props.onRemoved?.([id]);
    if (target) props.onNavigate(target.id);
    else props.onClose(id);
  };

  // favorites are per user, so any signed in viewer may set their own on any photo they see.
  const toggleFavorite = async () => {
    const current = asset();
    if (!current || !signedIn()) return;
    const isFavorite = !current.isFavorite;
    try {
      await assets.favorite([current.id], isFavorite);
      setAsset((shown) => (shown?.id === current.id ? { ...shown, isFavorite } : shown));
      toast(isFavorite ? "Added to favorites" : "Removed from favorites");
      props.onChanged?.();
    } catch (error) {
      toast((error as Error).message);
    }
  };

  const toggleArchive = async () => {
    const archived = asset()?.visibility === "archive";
    await update({ visibility: archived ? "timeline" : "archive" });
    toast(archived ? "Moved back to photos" : "Archived");
    await leave(archived ? "unarchive" : "archive");
  };

  const locked = () => asset()?.visibility === "locked";
  const trashed = () => asset()?.isTrashed === true;
  const features = createMemo(() => getFeatures());
  // gallery deletes for good what is already trashed or locked, and everything when the trash is off.
  const permanent = () => locked() || trashed() || features()?.trash === false;
  const [moving, setMoving] = createSignal<Move>();
  const [deleting, setDeleting] = createSignal(false);

  const moved = async (move: Move) => {
    const current = asset();
    if (current) setAsset({ ...current, visibility: move.unlock ? "timeline" : "locked" });
    await leave(move.unlock ? "unlock" : "lock");
  };

  // locked photos skip the trash, like gallery's locked folder.
  const remove = async () => {
    const current = asset();
    if (!current) return;
    try {
      await assets.remove([current.id]);
      setDeleting(false);
      toast(`Permanently deleted ${assetCount(1)}`);
      if (stackPick()) {
        setStackPick(undefined);
        setStack((list) => list?.filter((item) => item.id !== current.id));
      } else await leave("delete");
    } catch (error) {
      toast((error as Error).message);
    }
  };

  const trash = async () => {
    const current = asset();
    if (!current) return;
    try {
      await assets.trash([current.id]);
      toast(`Trashed ${assetCount(1)}`, 5000, {
        label: "Undo",
        run: () => void assets.restore([current.id]).catch((error) => toast((error as Error).message)),
      });
      if (stackPick()) {
        setStackPick(undefined);
        setStack((list) => list?.filter((item) => item.id !== current.id));
      } else await leave("trash");
    } catch (error) {
      toast((error as Error).message);
    }
  };

  // the stack of the shown asset: the strip, primary first like `mapStack`.
  const ordered = (found: { primaryAssetId: string; assets: Asset[] }) => [
    ...found.assets.filter((item) => item.id === found.primaryAssetId),
    ...found.assets.filter((item) => item.id !== found.primaryAssetId),
  ];
  const stackOf = () => asset()?.stack ?? undefined;
  const isPrimary = () => !!stackOf() && stackOf()!.primaryAssetId === asset()?.id;
  const [keeping, setKeeping] = createSignal(false);

  // shows a stack after a change, or drops the strip once it holds a single photo.
  const showStack = (found: { id: string; primaryAssetId: string; assets: Asset[] }) => {
    const list = ordered(found);
    setStack(list.length > 1 ? list : undefined);
    setAsset((current) =>
      current
        ? { ...current, stack: { id: found.id, primaryAssetId: found.primaryAssetId, assetCount: list.length } }
        : current,
    );
  };

  // gallery's "add upload to stack": the stack's primary, or this photo, stays first.
  const uploadToStack = async () => {
    const current = asset();
    if (!current) return;
    const files = await pickFiles({ multiple: true });
    if (!files.length) return;
    const uploaded = await uploadFiles(files);
    if (!uploaded.length) return;
    try {
      const primary = stackOf()?.primaryAssetId ?? current.id;
      // duplicates resolve to photos already there, nothing is left to stack then.
      const added = uploaded.filter((id) => id !== primary);
      if (!added.length) return;
      const created = await stacks.create([primary, ...added]);
      showStack(created);
      toast(`Stacked ${assetCount(created.assets.length)}`);
      props.onChanged?.();
    } catch (error) {
      toast(`Failed to stack assets: ${(error as Error).message}`);
    }
  };

  const unstack = async () => {
    const found = stackOf();
    if (!found) return;
    try {
      const count = stack()?.length ?? found.assetCount;
      await stacks.remove([found.id]);
      toast(`Un-stacked ${assetCount(count)}`);
      props.onChanged?.();
      close();
    } catch (error) {
      toast(`Failed to un-stack assets: ${(error as Error).message}`);
    }
  };

  const keepThis = async () => {
    const current = asset();
    const found = stackOf();
    if (!current || !found) return;
    try {
      const others = (stack() ?? []).filter((item) => item.id !== current.id).map((item) => item.id);
      await assets.trash(others);
      await stacks.remove([found.id]);
      setKeeping(false);
      toast(`Kept this asset and deleted ${assetCount(others.length)}`);
      props.onChanged?.();
      props.onClose(current.id);
    } catch (error) {
      toast(`Failed to keep this asset and delete the other assets: ${(error as Error).message}`);
    }
  };

  const setPrimary = async () => {
    const current = asset();
    const found = stackOf();
    if (!current || !found) return;
    try {
      showStack(await stacks.setPrimary(found.id, current.id));
      props.onChanged?.();
    } catch (error) {
      toast((error as Error).message);
    }
  };

  // the primary is shown again afterwards, like gallery.
  const removeFromStack = async () => {
    const current = asset();
    const found = stackOf();
    if (!current || !found) return;
    try {
      await stacks.removeAsset(found.id, current.id);
      const rest = (stack() ?? []).filter((item) => item.id !== current.id);
      setStack(rest.length > 1 ? rest : undefined);
      setStackPick(found.primaryAssetId === props.id ? undefined : found.primaryAssetId);
      props.onChanged?.();
    } catch (error) {
      toast((error as Error).message);
    }
  };

  // arrow up and down walk the stack strip.
  const stackStep = (step: 1 | -1) => {
    const list = stack();
    if (!list) return;
    const index = list.findIndex((item) => item.id === shownId());
    const target = list[index + step];
    if (index < 0 || !target) return;
    setHovered(undefined);
    setStackPick(target.id === props.id ? undefined : target.id);
  };

  const restore = async () => {
    const current = asset();
    if (!current) return;
    try {
      await assets.restore([current.id]);
      setAsset({ ...current, isTrashed: false });
      toast(`Restored ${assetCount(1)}`);
      await leave("restore");
    } catch (error) {
      toast((error as Error).message);
    }
  };

  const removeFromAlbum = async () => {
    const album = props.album;
    const current = asset();
    if (!album || !current) return;
    await albums.removeAssets(album.id, [current.id]);
    toast(`Removed from ${album.name || "the album"}`);
    const target = next() ?? previous();
    props.onRemoved?.([props.id]);
    if (target) props.onNavigate(target.id);
    else props.onClose(props.id);
  };

  const setCover = async () => {
    const album = props.album;
    const current = asset();
    if (!album || !current) return;
    await albums.update(album.id, { albumThumbnailAssetId: current.id });
    album.onCover?.(current.id);
    toast("Album cover updated");
  };

  const closeMenu = () => document.getElementById("viewer-menu")?.hidePopover();

  // gallery's `canEdit`: own photos and videos of two seconds or more, not live photos or panoramas.
  const [editing, setEditing] = createSignal(false);
  const canEdit = () => {
    const current = asset();
    if (!current || props.share || !owns() || trashed() || current.livePhotoVideoId) return false;
    if (current.type === "VIDEO") return durationMs(current.duration) >= 2000;
    const path = (current.originalPath ?? current.originalFileName ?? "").toLowerCase();
    return (
      current.type === "IMAGE" &&
      current.exifInfo?.projectionType !== "EQUIRECTANGULAR" &&
      ![".insp", ".gif", ".svg"].some((extension) => path.endsWith(extension))
    );
  };
  // gallery offers the spatial scene on photos the server marks, where WebGL2 runs, outside the editor.
  const offersSpatial = () => {
    const current = asset();
    return current?.type === "IMAGE" && !!current.spatialScene && supportsWebGL2() && !editing();
  };
  const spatialOn = () => spatial() === asset()?.id;
  const spatialScene = () => {
    const current = displayed();
    const shown = !failed() && !editing() && current && current === asset() && current.type === "IMAGE";
    return shown && spatialOn() ? current : void 0;
  };
  const edited = async () => {
    setEditing(false);
    const current = asset();
    if (current) setAsset(await assets.get(current.id, props.share));
    props.onChanged?.();
  };

  // gallery's `TimelineAssetViewer` follows live changes of the shown asset.
  onSettled(() => {
    const refresh = (changed: Asset) => {
      const id = untrack(shownId);
      if (changed.id !== id || !signedIn()) return;
      assets.get(id, props.share).then(
        (loaded) => untrack(shownId) === id && setAsset(loaded),
        () => {},
      );
    };
    const offs = [on("on_asset_update", refresh), on("on_upload_success", refresh)];
    return () => offs.forEach((off) => off());
  });

  onSettled(() => {
    const onKey = (event: KeyboardEvent) => {
      if (untrack(editing)) return;
      // dialogs and inputs keep their own keys.
      if (event.defaultPrevented || document.querySelector("dialog[open]")) return;
      const target = event.target as HTMLElement;
      if (target.closest("input, textarea, [contenteditable]")) return;
      if (event.metaKey || event.ctrlKey || event.altKey) return;
      // shift+delete skips the trash, like gallery.
      if (event.key === "Delete" && event.shiftKey && owns()) {
        event.preventDefault();
        setDeleting(true);
        return;
      }
      switch (event.key) {
        case "ArrowLeft":
          if (!zoomed()) go(-1);
          break;
        case "ArrowRight":
          if (!zoomed()) go(1);
          break;
        case "ArrowUp":
          event.preventDefault();
          stackStep(-1);
          break;
        case "ArrowDown":
          event.preventDefault();
          stackStep(1);
          break;
        case "Escape":
          if (document.querySelector(":popover-open")) return;
          if (tagging()) setTagging(false);
          else close();
          break;
        case "i":
          toggleInfo();
          break;
        case "f":
          void toggleFavorite();
          break;
        case "Delete":
          if (owns()) {
            if (permanent()) setDeleting(true);
            else trash();
          }
          break;
        default:
          return;
      }
      event.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    // the page under the viewer stops scrolling and leaves the focus and accessibility order while it is open.
    const overflow = document.documentElement.style.overflow;
    document.documentElement.style.overflow = "hidden";
    const app = document.getElementById("app");
    if (app) app.inert = true;
    return () => {
      window.removeEventListener("keydown", onKey);
      document.documentElement.style.overflow = overflow;
      if (app) app.inert = false;
    };
  });

  const dateLine = createMemo(() => {
    const current = asset();
    if (!current) return undefined;
    const date = takenAt(current).wall;
    return `${formatShortDay(date)} · ${formatTime(date)}`;
  });

  const place = () => {
    const exif = asset()?.exifInfo;
    return [exif?.city, exif?.country].filter(Boolean).join(", ");
  };

  const barButton =
    "grid size-10 place-items-center rounded-full text-white transition hover:bg-white/15 cursor-pointer";

  return (
    <Portal>
      <div
        ref={root}
        data-viewer
        data-zooming={flying ? "" : void 0}
        class="fixed inset-0 z-40 flex bg-black text-white"
        role="dialog"
        aria-modal="true"
        aria-label={asset()?.originalFileName ?? "Photo"}
      >
        <div class="relative min-w-0 flex-1" onMouseMove={() => setChrome(true)}>
          <Show when={failed()}>
            <div class="absolute inset-0 grid place-items-center p-8 text-center">
              <div>
                <p class="display text-xl">This item can't be shown</p>
                <p class="pt-1 text-sm text-white/60">{failed()}</p>
              </div>
            </div>
          </Show>

          <Show when={!failed() && asset()?.id !== shownId()}>
            <div class="pointer-events-none absolute inset-0 z-1 grid place-items-center">
              <Spinner />
            </div>
          </Show>

          <Show when={spatialScene()} keyed>
            {(current) => <SpatialScene asset={current} share={props.share} onFail={() => setSpatial(void 0)} />}
          </Show>

          <Show when={!failed() && !spatialScene() && displayed()} keyed>
            {(current) => (
              <Show
                when={current.type === "VIDEO"}
                fallback={
                  <PhotoView
                    asset={current}
                    share={props.share}
                    ocr={showOcr() && current === asset() ? ocr() : undefined}
                    motion={
                      live() && current.livePhotoVideoId
                        ? playbackUrl(current.livePhotoVideoId, props.share)
                        : undefined
                    }
                    onMotionEnd={() => setLive(false)}
                    onSwipe={go}
                    onDismiss={close}
                    onZoom={setZoomed}
                    onTap={() => setChrome((v) => !v)}
                    faces={current === asset() ? faceOverlays() : undefined}
                    onFace={(id) => {
                      const face = assetFaces().find((f) => f.id === id);
                      if (face) setNaming({ face });
                    }}
                    onDraw={tagging() ? (box, natural) => setNaming({ box, natural }) : undefined}
                  />
                }
              >
                <div class={["absolute inset-x-0 top-16", stack()?.length ? "bottom-24" : "bottom-4"]}>
                  <VideoPlayer
                    class="size-full object-contain"
                    assetId={current.id}
                    share={props.share}
                    poster={mediaUrl(current.id, "preview", props.share, current.thumbhash)}
                    controls={current === asset()}
                    autoplay
                    playsinline
                    loop={current !== asset()}
                    muted={current !== asset()}
                  />
                </div>
              </Show>
            )}
          </Show>

          <header
            class={[
              "viewer-bar absolute inset-x-0 top-0 z-2 flex items-center gap-1 bg-gradient-to-b from-black/70 to-transparent px-2 pb-8 pt-2 transition-opacity sm:px-4",
              chrome() || isVideo() ? "opacity-100" : "pointer-events-none opacity-0",
            ]}
          >
            <button class={barButton} aria-label="Close" onClick={close}>
              <IconArrowLeft class="size-5.5" />
            </button>
            <div class="min-w-0 flex-1 px-2">
              <p class="truncate text-sm font-semibold">{dateLine()}</p>
              <Show when={place()}>
                <p class="truncate text-xs text-white/70">{place()}</p>
              </Show>
            </div>

            <Show when={asset()?.livePhotoVideoId}>
              <button
                class={[barButton, { "bg-white/20": live() }]}
                aria-label="Play live photo"
                aria-pressed={live() ? "true" : "false"}
                onClick={() => setLive(true)}
                onMouseEnter={() => setLive(true)}
                onMouseLeave={() => setLive(false)}
              >
                <IconLive class="size-5.5" />
              </button>
            </Show>
            <Show when={ocr()?.length}>
              <button
                class={[barButton, { "bg-white/20": showOcr() }]}
                aria-label="Show text in photo"
                aria-pressed={showOcr() ? "true" : "false"}
                onClick={() => setShowOcr((v) => !v)}
              >
                <IconText class="size-5.5" />
              </button>
            </Show>
            <Show when={offersSpatial()}>
              <button
                class={[barButton, { "bg-white/20": spatialOn() }]}
                aria-label={spatialOn() ? "Hide Spatial Scene" : "Show Spatial Scene"}
                aria-pressed={spatialOn() ? "true" : "false"}
                onClick={() => {
                  if (spatialOn()) return setSpatial(void 0);
                  requestTilt();
                  setZoomed(false);
                  setSpatial(asset()?.id);
                }}
              >
                <IconSpatial class="size-5.5" />
              </button>
            </Show>
            <Show when={owns() && !isVideo()}>
              <button
                class={[barButton, { "bg-white/20": tagging() }]}
                aria-label="Tag people"
                aria-pressed={tagging() ? "true" : "false"}
                onClick={() => setTagging((v) => !v)}
              >
                <IconTag class="size-5.5" />
              </button>
            </Show>
            <Show when={canEdit()}>
              <button class={barButton} aria-label="Edit" title="Edit" onClick={() => setEditing(true)}>
                <IconAdjustments class="size-5.5" />
              </button>
            </Show>
            <Show when={signedIn()}>
              <button
                class={barButton}
                aria-label={asset()?.isFavorite ? "Remove from favorites" : "Add to favorites"}
                aria-pressed={asset()?.isFavorite ? "true" : "false"}
                onClick={toggleFavorite}
              >
                <Show when={asset()?.isFavorite} fallback={<IconHeart class="size-5.5" />}>
                  <IconHeartFilled class="size-5.5 text-lavender" />
                </Show>
              </button>
            </Show>
            <Show when={canDownload() && asset()}>
              <a
                class={barButton}
                aria-label="Download"
                href={originalUrl(asset()!.id, props.share)}
                download={asset()!.originalFileName}
              >
                <IconDownload class="size-5.5" />
              </a>
            </Show>
            <button
              class={[barButton, { "bg-white/20": info() }]}
              aria-label="Details"
              aria-pressed={info() ? "true" : "false"}
              onClick={toggleInfo}
            >
              <IconInfo class="size-5.5" />
            </button>
            <Show when={signedIn()}>
              <button class={barButton} popovertarget="viewer-menu" aria-label="More">
                <IconDots class="size-5.5" />
              </button>
              <div
                id="viewer-menu"
                popover="auto"
                class="surface w-64 border border-hairline p-2 text-ink shadow-xl shadow-black/30 dark:(border-hairline-dark text-snow)"
              >
                <Show when={!locked() && !trashed()}>
                  <button class="menu-item" onClick={() => (closeMenu(), setPicking(true))}>
                    <IconAlbum class="size-4.5 muted" />
                    Add to album
                  </button>
                </Show>
                <Show when={!locked() && !trashed()}>
                  <a class="menu-item" href={searchUrl({ queryAssetId: props.id })} onClick={() => closeMenu()}>
                    <IconSimilar class="size-4.5 muted" />
                    Show similar photos
                  </a>
                </Show>
                <Show when={owns() && !locked() && !trashed()}>
                  <button class="menu-item" onClick={() => (closeMenu(), setLinking(true))}>
                    <IconLink class="size-4.5 muted" />
                    Share link
                  </button>
                </Show>
                <Show when={props.album?.isOwner}>
                  <button class="menu-item" onClick={() => (closeMenu(), setCover())}>
                    <IconCover class="size-4.5 muted" />
                    Set as album cover
                  </button>
                </Show>
                <Show when={props.album?.canEdit && !stackPick()}>
                  <button class="menu-item" onClick={() => (closeMenu(), removeFromAlbum())}>
                    <IconAlbumOff class="size-4.5 muted" />
                    Remove from album
                  </button>
                </Show>
                <Show when={owns() && !trashed() && !locked()}>
                  <button class="menu-item" onClick={() => (closeMenu(), void uploadToStack())}>
                    <IconStackUpload class="size-4.5 muted" />
                    Add upload to stack
                  </button>
                  <Show when={stackOf()}>
                    <button class="menu-item" onClick={() => (closeMenu(), void unstack())}>
                      <IconUnstack class="size-4.5 muted" />
                      Un-stack
                    </button>
                    <button class="menu-item" onClick={() => (closeMenu(), setKeeping(true))}>
                      <IconKeep class="size-4.5 muted" />
                      Keep this, delete others
                    </button>
                    <Show when={!isPrimary()}>
                      <button class="menu-item" onClick={() => (closeMenu(), void setPrimary())}>
                        <IconPrimary class="size-4.5 muted" />
                        Set as primary asset
                      </button>
                      <Show when={(stack()?.length ?? 0) > 2}>
                        <button class="menu-item" onClick={() => (closeMenu(), void removeFromStack())}>
                          <IconStackRemove class="size-4.5 muted" />
                          Remove from stack
                        </button>
                      </Show>
                    </Show>
                  </Show>
                </Show>
                <Show when={owns()}>
                  <Show when={trashed()}>
                    <button class="menu-item" onClick={() => (closeMenu(), restore())}>
                      <IconRestore class="size-4.5 muted" />
                      Restore
                    </button>
                  </Show>
                  <Show when={!locked() && !trashed()}>
                    <button class="menu-item" onClick={() => (closeMenu(), toggleArchive())}>
                      <Show when={asset()?.visibility === "archive"} fallback={<IconArchive class="size-4.5 muted" />}>
                        <IconArchiveOff class="size-4.5 muted" />
                      </Show>
                      {asset()?.visibility === "archive" ? "Unarchive" : "Archive"}
                    </button>
                  </Show>
                  <Show when={!stackPick() && !trashed()}>
                    <button
                      class="menu-item"
                      onClick={() => (closeMenu(), setMoving({ ids: [props.id], unlock: locked() }))}
                    >
                      <Show when={locked()} fallback={<IconLock class="size-4.5 muted" />}>
                        <IconLockOpen class="size-4.5 muted" />
                      </Show>
                      {locked() ? "Move out of locked folder" : "Move to locked folder"}
                    </button>
                  </Show>
                  <Show
                    when={permanent()}
                    fallback={
                      <button
                        class="menu-item text-danger dark:text-danger-dark"
                        onClick={() => (closeMenu(), trash())}
                      >
                        <IconTrash class="size-4.5" />
                        Move to trash
                      </button>
                    }
                  >
                    <button
                      class="menu-item text-danger dark:text-danger-dark"
                      onClick={() => (closeMenu(), setDeleting(true))}
                    >
                      <IconTrash class="size-4.5" />
                      Delete permanently
                    </button>
                  </Show>
                </Show>
              </div>
            </Show>
          </header>

          <Show when={previous() && !zoomed()}>
            <button
              class={[
                "absolute left-3 top-1/2 z-2 hidden size-12 -translate-y-1/2 place-items-center rounded-full bg-black/35 text-white backdrop-blur transition hover:bg-black/55 sm:grid",
                { "opacity-0": !chrome() },
              ]}
              aria-label="Previous"
              onClick={() => go(-1)}
            >
              <IconChevronLeft class="size-6" />
            </button>
          </Show>
          <Show when={next() && !zoomed()}>
            <button
              class={[
                "absolute right-3 top-1/2 z-2 hidden size-12 -translate-y-1/2 place-items-center rounded-full bg-black/35 text-white backdrop-blur transition hover:bg-black/55 sm:grid",
                { "opacity-0": !chrome() },
              ]}
              aria-label="Next"
              onClick={() => go(1)}
            >
              <IconChevronRight class="size-6" />
            </button>
          </Show>

          <Show when={stack()?.length}>
            <div
              class={[
                "absolute inset-x-0 bottom-0 z-2 flex justify-center gap-1.5 overflow-x-auto bg-gradient-to-t from-black/70 to-transparent px-4 pb-4 pt-10 transition-opacity",
                { "pointer-events-none opacity-0": !chrome() },
              ]}
            >
              <For each={stack()!} keyed={(item) => item.id}>
                {(item) => (
                  <div class="flex shrink-0 flex-col items-center gap-1.5">
                    <button
                      class={[
                        "size-14 overflow-hidden rounded-lg ring-2 transition cursor-pointer",
                        shownId() === item().id ? "ring-lavender" : "ring-transparent opacity-70 hover:opacity-100",
                      ]}
                      aria-label={item().originalFileName ?? "Stacked photo"}
                      aria-current={shownId() === item().id ? "true" : undefined}
                      onMouseEnter={() => shownId() !== item().id && setHovered(item())}
                      onMouseLeave={() => setHovered(undefined)}
                      onClick={() => {
                        setHovered(undefined);
                        setStackPick(item().id === props.id ? undefined : item().id);
                      }}
                    >
                      <img class="size-full object-cover" src={thumbnailUrl(item(), props.share)} alt="" />
                    </button>
                    <span
                      class={["size-1.5 rounded-full bg-white", { invisible: shownId() !== item().id }]}
                      aria-hidden="true"
                    />
                  </div>
                )}
              </For>
            </div>
          </Show>
        </div>

        <Show when={tagging()}>
          <div class="absolute left-1/2 top-16 z-3 flex w-[calc(100%-2rem)] max-w-md -translate-x-1/2 items-center gap-3 rounded-2xl bg-black/75 px-4 py-3 text-sm text-white backdrop-blur">
            <IconTag class="size-5 shrink-0 text-lavender" />
            <span class="flex-1">Tap a face to change who it is, or drag across someone to tag them.</span>
            <button
              class="rounded-full bg-white/15 px-3 py-1 font-semibold transition hover:bg-white/25"
              onClick={() => setTagging(false)}
            >
              Done
            </button>
          </div>
        </Show>

        <Show when={info() && asset()}>
          <div class="absolute inset-0 z-3 sm:(static w-90 shrink-0 border-l border-hairline-dark)">
            <DetailPanel
              asset={asset()!}
              editable={owns()}
              meId={props.me?.id}
              albums={inAlbums()}
              onClose={toggleInfo}
              onSave={update}
            />
          </div>
        </Show>
      </div>

      <Show when={signedIn() && props.me}>
        <AlbumPicker
          userId={props.me!.id}
          open={picking()}
          onClose={() => setPicking(false)}
          onPick={async (album) => {
            setPicking(false);
            const [result] = await albums.addAssets(album.id, [shownId()]);
            toast(
              result?.success
                ? `Added to ${album.albumName || "the album"}`
                : `Already in ${album.albumName || "the album"}`,
            );
            albums.list({ assetId: shownId() }).then(setInAlbums);
          }}
          onCreate={async (name) => {
            setPicking(false);
            await albums.create(name, [shownId()]);
            toast(`Added to ${name || "a new album"}`);
            albums.list({ assetId: shownId() }).then(setInAlbums);
          }}
        />
        <PersonPicker
          open={!!naming()}
          title="Who is this?"
          closestFaceId={(() => {
            const pending = naming();
            return pending && "face" in pending ? pending.face.id : undefined;
          })()}
          onClose={() => setNaming(undefined)}
          onPick={([person]) => name(person)}
          onCreate={async (text) => name(await people.create(text ? { name: text } : {}))}
          onRemove={(() => {
            const pending = naming();
            return pending && "face" in pending ? removeFace : undefined;
          })()}
        />
        <MoveDialog move={moving()} onClose={() => setMoving(undefined)} onMoved={moved} />
        <ConfirmDialog
          open={deleting()}
          title="Permanently delete"
          confirm="Delete"
          danger
          onConfirm={remove}
          onClose={() => setDeleting(false)}
        >
          {deletePrompt(1)}
        </ConfirmDialog>
        <ConfirmDialog
          open={keeping()}
          title="Keep this, delete others"
          confirm="Delete others"
          danger
          onConfirm={keepThis}
          onClose={() => setKeeping(false)}
        >
          All other assets in the stack will be deleted except for this asset. Are you sure you want to continue?
        </ConfirmDialog>
        <LinkDialog
          open={linking()}
          title="Share this photo"
          onClose={() => setLinking(false)}
          onSave={(options) => sharedLinks.createForAssets([shownId()], options)}
        />
      </Show>
      <Show when={editing() && asset()}>
        {(current) => <Editor asset={current()} onClose={() => setEditing(false)} onSaved={() => void edited()} />}
      </Show>
    </Portal>
  );
}
