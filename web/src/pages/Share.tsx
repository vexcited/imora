import { Title } from "@solidjs/meta";
import { useParams } from "@solidjs/router";
import { createMemo, createSignal, For, onSettled, Show } from "solid-js";
import IconDownload from "~icons/tabler/download";
import IconLinkOff from "~icons/tabler/link-off";
import IconLock from "~icons/tabler/lock";
import IconPlay from "~icons/tabler/player-play-filled";
import IconUpload from "~icons/tabler/upload";

import { albumDates } from "../albums/api";
import { ApiError } from "../api";
import Alert from "../components/Alert";
import Logo from "../components/Logo";
import Spinner from "../components/Spinner";
import { toast } from "../components/Toast";
import {
  downloadArchive,
  formatBytes,
  sharedLinks,
  type ShareAuth,
  type SharedAsset,
  type SharedLink,
} from "../sharing/api";
import { thumbnailUrl } from "../timeline/api";
import Timeline, { placeholder } from "../timeline/Timeline";
import DropZone from "../upload/DropZone";
import UploadPanel from "../upload/UploadPanel";
import { pickFiles, uploadFiles } from "../upload/uploads";
import { createViewerRoute } from "../viewer/route";
import Viewer from "../viewer/Viewer";

type State = { kind: "loading" } | { kind: "invalid" } | { kind: "password" } | { kind: "ready"; link: SharedLink };

function PasswordForm(props: { auth: ShareAuth; onUnlock: (link: SharedLink) => void }) {
  const [password, setPassword] = createSignal("");
  const [error, setError] = createSignal<string>();
  const [busy, setBusy] = createSignal(false);

  const submit = async (event: SubmitEvent) => {
    event.preventDefault();
    setBusy(true);
    setError(undefined);
    try {
      props.onUnlock(await sharedLinks.login(props.auth, password()));
    } catch (error) {
      setError(
        (error as Error).message === "Invalid password" ? "That password is not right." : (error as Error).message,
      );
    } finally {
      setBusy(false);
    }
  };

  return (
    <form class="surface mx-auto flex w-full max-w-sm flex-col gap-4 p-7" onSubmit={submit}>
      <span class="grid size-12 place-items-center rounded-2xl bg-amethyst/12 text-grape dark:(bg-wisteria/15 text-wisteria)">
        <IconLock class="size-6" />
      </span>
      <div>
        <h1 class="display text-2xl">Password protected</h1>
        <p class="pt-1 text-[15px] muted">Enter the password you were given to see what was shared.</p>
      </div>
      <Show when={error()}>{(message) => <Alert message={message()} />}</Show>
      <input
        class="field"
        type="password"
        autocomplete="current-password"
        placeholder="Password"
        value={password()}
        onInput={(e) => setPassword(e.currentTarget.value)}
        required
      />
      <button class="btn-primary" disabled={busy() || !password()}>
        Continue
      </button>
    </form>
  );
}

function duration(value: SharedAsset["duration"]) {
  if (typeof value === "number") return value;
  // older assets store `h:mm:ss.ffffff`.
  const parts = String(value ?? "")
    .split(":")
    .map(Number);
  if (parts.length !== 3 || parts.some(Number.isNaN)) return null;
  return ((parts[0] * 60 + parts[1]) * 60 + parts[2]) * 1000;
}

function formatDuration(ms: number) {
  const seconds = Math.round(ms / 1000);
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
}

/** the assets of an individual link, in rows that keep each photo's shape. */
function AssetGrid(props: { assets: SharedAsset[]; auth: ShareAuth; onOpen: (asset: SharedAsset) => void }) {
  return (
    <div class="flex flex-wrap gap-1 px-1 pb-16 sm:px-6">
      <For each={props.assets} keyed={(asset) => asset.id}>
        {(asset) => {
          const ratio = () => (asset().width && asset().height ? asset().width! / asset().height! : 1);
          const length = () => (asset().type === "VIDEO" ? duration(asset().duration) : null);
          return (
            <button
              class="relative h-44 grow cursor-pointer overflow-hidden bg-well dark:bg-panel-raised sm:h-60"
              aria-label={asset().originalFileName ?? "Open"}
              onClick={() => props.onOpen(asset())}
              style={{
                "flex-basis": `${ratio() * 176}px`,
                "flex-grow": ratio(),
                "background-image": asset().thumbhash ? `url(${placeholder(asset().thumbhash!)})` : undefined,
                "background-size": "cover",
              }}
            >
              <img
                class="size-full object-cover"
                src={thumbnailUrl(asset(), props.auth, "preview")}
                alt=""
                loading="lazy"
                decoding="async"
              />
              <Show when={length()}>
                {(ms) => (
                  <span class="tile-badge right-1.5 top-1.5">
                    {formatDuration(ms())}
                    <IconPlay class="size-3" />
                  </span>
                )}
              </Show>
            </button>
          );
        }}
      </For>
      <div class="grow-[10]" />
    </div>
  );
}

export default function Share() {
  const params = useParams<{ key?: string; slug?: string; assetId?: string }>();
  const auth = createMemo<ShareAuth>(() => (params.key ? { key: params.key } : { slug: params.slug ?? "" }));
  const viewer = createViewerRoute(() => (params.key ? `/share/${params.key}` : `/s/${params.slug}`));
  const [state, setState] = createSignal<State>({ kind: "loading" });
  const [downloading, setDownloading] = createSignal(false);
  // bumped after visitors upload, to rebuild the grid with their photos.
  const [version, setVersion] = createSignal(0);

  onSettled(() => {
    sharedLinks
      .me(auth())
      .then((link) => setState({ kind: "ready", link }))
      .catch((error) => {
        const locked = error instanceof ApiError && error.status === 401 && error.message === "Password required";
        setState({ kind: locked ? "password" : "invalid" });
      });
  });

  const link = () => {
    const current = state();
    return current.kind === "ready" ? current.link : undefined;
  };

  const uploaded = async (ids: string[]) => {
    if (!ids.length) return;
    setState({ kind: "ready", link: await sharedLinks.me(auth()) });
    setVersion((v) => v + 1);
  };
  const upload = async () => {
    const files = await pickFiles();
    if (files.length) await uploaded(await uploadFiles(files, { share: auth() }));
  };

  const title = () => {
    const current = link();
    if (!current) return "Shared with you";
    return current.album?.albumName || current.description || "Shared photos";
  };

  const download = async () => {
    const current = link();
    if (!current) return;
    setDownloading(true);
    try {
      const target = current.album ? { albumId: current.album.id } : { assetIds: current.assets.map((a) => a.id) };
      const info = await downloadArchive(title(), target, auth());
      const parts = info.archives.length > 1 ? ` in ${info.archives.length} archives` : "";
      toast(info.archives.length ? `Downloading ${formatBytes(info.totalSize)}${parts}` : "Nothing to download");
    } catch (error) {
      toast((error as Error).message);
    } finally {
      setDownloading(false);
    }
  };

  const header = (current: SharedLink) => (
    <div class="flex max-w-4xl flex-col gap-3 px-3 pb-6 pt-8 sm:px-7">
      <h1 class="display text-4xl sm:text-5xl">{title()}</h1>
      <p class="text-[15px] muted">
        <Show
          when={current.album}
          fallback={`${current.assets.length} ${current.assets.length === 1 ? "item" : "items"}`}
        >
          {(album) => (
            <>
              {albumDates(album()) ? `${albumDates(album())} · ` : ""}
              {album().assetCount} {album().assetCount === 1 ? "item" : "items"}
            </>
          )}
        </Show>
      </p>
      <Show when={current.album?.description || (current.album && current.description)}>
        <p class="whitespace-pre-line text-[15px] leading-relaxed">
          {current.album?.description || current.description}
        </p>
      </Show>
    </div>
  );

  return (
    <div class="page">
      <Title>{`${title()} · Imora`}</Title>
      <header class="sticky top-0 z-10 border-b border-hairline/70 bg-canvas/75 backdrop-blur-xl backdrop-saturate-150 dark:(border-white/10 bg-night/70)">
        <div class="mx-auto flex h-14 max-w-6xl items-center gap-4 px-4 sm:px-6">
          <a class="flex flex-1 items-center gap-2 text-[15px] font-semibold" href="/">
            <Logo size={24} />
            Imora
          </a>
          <Show when={link()?.allowUpload}>
            <button class="btn-quiet" onClick={() => void upload()}>
              <IconUpload class="size-4.5" />
              Upload
            </button>
          </Show>
          <Show when={link()?.allowDownload}>
            <button class="btn-quiet" disabled={downloading()} onClick={download}>
              <IconDownload class="size-4.5" />
              Download all
            </button>
          </Show>
        </div>
      </header>

      <Show when={state().kind === "loading"}>
        <div class="grid h-[60vh] place-items-center">
          <Spinner />
        </div>
      </Show>
      <Show when={state().kind === "invalid"}>
        <div class="flex flex-col items-center gap-3 px-6 py-28 text-center">
          <IconLinkOff class="size-12 muted" />
          <h1 class="display text-2xl">This link does not work</h1>
          <p class="max-w-sm text-[15px] muted">
            It may have expired or been removed. Ask the person who shared it for a new one.
          </p>
        </div>
      </Show>
      <Show when={state().kind === "password"}>
        <div class="px-4 py-20">
          <PasswordForm auth={auth()} onUnlock={(link) => setState({ kind: "ready", link })} />
        </div>
      </Show>
      <Show when={link()}>
        {(current) => (
          <Show
            when={current().album}
            fallback={
              <>
                {header(current())}
                <AssetGrid assets={current().assets} auth={auth()} onOpen={viewer.open} />
              </>
            }
          >
            {(album) => (
              <div class="fixed inset-x-0 bottom-0 top-14">
                <For each={[version()]}>
                  {() => (
                    <Timeline
                      options={{ albumId: album().id, order: album().order, ...auth() }}
                      header={header(current())}
                      onOpen={viewer.open}
                      controller={viewer.bind}
                    />
                  )}
                </For>
              </div>
            )}
          </Show>
        )}
      </Show>
      <DropZone
        target={() => (link()?.allowUpload ? { share: auth(), onUploaded: (ids) => void uploaded(ids) } : undefined)}
      />
      <UploadPanel />
      <Show when={link() && params.assetId}>
        <Viewer
          id={params.assetId!}
          share={auth()}
          allowDownload={link()!.allowDownload}
          {...viewer.props}
          neighbor={async (id, step, month) => {
            const assets = link()?.assets ?? [];
            if (link()?.album || !assets.length) return viewer.props.neighbor(id, step, month);
            const index = assets.findIndex((asset) => asset.id === id);
            return index < 0 ? undefined : assets[index + step];
          }}
        />
      </Show>
    </div>
  );
}
