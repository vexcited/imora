import { Title } from "@solidjs/meta";
import { createSignal, For, onSettled, Show } from "solid-js";
import IconArrowLeft from "~icons/tabler/arrow-left";

import { personName } from "../admin/FaceCleanup";
import { type Decline, faceRepair, faceThumbnail, type Resolution } from "../admin/faceRepair";
import { errorMessage } from "../admin/UserDialogs";
import { toast } from "../components/Toast";

const SIZE = 50;

const Thumb = (props: { face: string | null; round?: boolean }) => (
  <span
    class={["size-11 shrink-0 overflow-hidden bg-fill dark:bg-fill-dark", props.round ? "rounded-full" : "rounded-lg"]}
  >
    <Show when={props.face}>
      <img class="size-full object-cover" src={faceThumbnail(props.face!)} alt="" loading="lazy" />
    </Show>
  </span>
);

/** every "not this person" decision, from face cleanup and from people's own reviews, and the muted clusters. */
export default function AdminFaceResolutions() {
  const [items, setItems] = createSignal<Resolution[]>([]);
  const [total, setTotal] = createSignal(0);
  const [page, setPage] = createSignal(1);
  const [source, setSource] = createSignal<"all" | "cleanup" | "user">("all");
  const [declines, setDeclines] = createSignal<Decline[]>([]);
  const [loaded, setLoaded] = createSignal(false);

  const load = async (next: number) => {
    const result = await faceRepair.resolutions(next, SIZE);
    setItems((current) => (next === 1 ? result.resolutions : [...current, ...result.resolutions]));
    setTotal(result.total);
    setPage(next);
  };

  onSettled(() => {
    Promise.all([load(1), faceRepair.declines().then((r) => setDeclines(r.declines))])
      .catch((error) => toast(errorMessage(error)))
      .finally(() => setLoaded(true));
  });

  const shown = () =>
    items().filter(
      (item) => source() === "all" || (source() === "cleanup" ? item.source === "cleanup" : item.source !== "cleanup"),
    );

  const undo = async (item: Resolution) => {
    try {
      await faceRepair.undo([item.id]);
      setItems((list) => list.filter((x) => x.id !== item.id));
      setTotal((n) => n - 1);
      toast("Undone");
    } catch (error) {
      toast(errorMessage(error));
    }
  };

  const unmute = async (decline: Decline) => {
    try {
      await faceRepair.removeDeclines([decline.id]);
      setDeclines((list) => list.filter((x) => x.id !== decline.id));
    } catch (error) {
      toast(errorMessage(error));
    }
  };

  return (
    <>
      <Title>Resolutions · Face cleanup · Imora</Title>
      <div class="flex flex-col gap-6">
        <a class="btn-quiet w-fit gap-1.5 px-2" href="/admin/face-cleanup">
          <IconArrowLeft class="size-4" /> Face cleanup
        </a>
        <div>
          <h1 class="display text-4xl">Resolutions</h1>
          <p class="mt-2 text-[15px] muted">
            Faces someone said are not a given person. Undo one to let the scan and suggestions see it again.
          </p>
        </div>

        <div class="flex gap-2">
          <For
            each={
              [
                ["all", "All sources"],
                ["cleanup", "Admin cleanup"],
                ["user", "User reviews"],
              ] as const
            }
          >
            {([value, label]) => (
              <button
                class={["chip", source() === value ? "bg-ink text-canvas dark:(bg-snow text-canvas-dark)" : ""]}
                onClick={() => setSource(value)}
              >
                {label}
              </button>
            )}
          </For>
        </div>

        <Show when={loaded()} fallback={<p class="muted">Loading...</p>}>
          <div class="list-card">
            <For
              each={shown()}
              fallback={
                <p class="px-5 py-4 text-sm muted">
                  {source() === "all" ? "No resolutions yet." : "None from this source. "}
                  <Show when={source() !== "all"}>
                    <button class="text-lavender" onClick={() => setSource("all")}>
                      Show all sources
                    </button>
                  </Show>
                </p>
              }
            >
              {(item) => (
                <div class="flex items-center gap-3 px-4 py-3">
                  <Thumb face={item.assetFaceId} />
                  <div class="min-w-0 flex-1">
                    <p class="truncate text-sm">
                      Not{" "}
                      <span class="font-medium">{item.personId ? personName(item.personName) : "Deleted target"}</span>
                      {item.spaceName ? <span class="muted"> in {item.spaceName}</span> : null}
                    </p>
                    <p class="text-xs muted">
                      {item.source === "cleanup" ? "Admin cleanup" : "User review"}
                      {item.actorName ? ` · ${item.actorName}` : ""} · {new Date(item.createdAt).toLocaleDateString()}
                    </p>
                  </div>
                  <Thumb face={item.personThumbnailFaceId} round />
                  <button class="btn-quiet text-sm" onClick={() => void undo(item)}>
                    Undo
                  </button>
                </div>
              )}
            </For>
          </div>
          <Show when={items().length < total()}>
            <button class="btn-secondary w-fit" onClick={() => void load(page() + 1)}>
              Load more
            </button>
          </Show>

          <Show when={declines().length}>
            <section>
              <h2 class="section-label">Dismissed from the scan</h2>
              <div class="list-card">
                <For each={declines()}>
                  {(decline) => (
                    <div class="flex items-center gap-3 px-4 py-3">
                      <Thumb face={decline.personThumbnailFaceId} round />
                      <p class="min-w-0 flex-1 truncate text-sm">
                        {personName(decline.personName)}{" "}
                        <span class="muted">· {new Date(decline.createdAt).toLocaleDateString()}</span>
                      </p>
                      <button class="btn-quiet text-sm" onClick={() => void unmute(decline)}>
                        Flag again
                      </button>
                    </div>
                  )}
                </For>
              </div>
            </section>
          </Show>
        </Show>
      </div>
    </>
  );
}
